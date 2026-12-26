//! A persistent task waits for something to show and acts on it the moment it does. A model that
//! acts takes seconds to answer, so what shows for a few of them is gone when it has. It writes
//! beforehand what it waits for and what is to be done then, `watch SECONDS [X Y W H] for WHAT`
//! with the commands on the lines after it, and the judge (`judge.rs`) says whether it shows.
//!
//! The judge is asked about the newest frame, when the watched place has changed since the one it
//! was asked about last (the first time: since the one the watch was written on), one question at
//! a time and one in [`crate::Config::persistent_watch_s`] at most. It is shown the watched place
//! and nothing else, or the whole frame when none is given. A yes runs the commands as the
//! lines of a reply made on the frame the judge saw: their targets are found anew, and the gate,
//! the user's confirmations and the records are those of any reply. The model that wrote them is
//! asked once their results show. An unsure answer or none wakes it at once.
//!
//! A yes is about a screen that may be gone by then. A control's name or number is looked up on
//! the newest frame, and the gate compares the picture around a point with the one the judge saw.
//! Nothing compares anything for a key or for text, which go to whatever has the keyboard: they
//! are sent only while the watched place is as the judge saw it ([`Session::gone`]).
//!
//! In a reply `wait MS still` and `wait MS for TEXT` (`wait.rs`) are the last line; the model looks
//! at the screen after them. Among the commands prepared nobody would, so those after such a wait
//! go on once it came true ([`Session::go_on`]). Until then they are held back
//! ([`Session::holds_back`]), and the run they are of is not over: what ends a run ends them. A
//! wait that did not come true ends it too, and the model is told what was left.
//!
//! What is prepared runs once at most: nothing that becomes of it begins it anew, only a new watch
//! does. While the user speaks none of it begins, whoever has the right to act, as their words may
//! be about it. When they were not, the judge looks once more. A yes that could not be acted on
//! and that this look does not bear out is something missed: the model is told, and nothing is
//! done late.
//!
//! Several things can be waited for at once, up to [`crate::Config::persistent_watches`], each with
//! its place, its commands and its time ([`Watches`]); what is said above holds for each. The judge
//! is asked about all whose place changed in one question, and that often for all together. Of
//! those that show at once the commands of the first run first, in the order the model gave them,
//! and the next is looked at again after them ([`Session::next_in_turn`]). One is over when it
//! came, when its time is, when the model is asked because of it, or when the item of the list it
//! is for came or is closed. The others stay: through the model's replies and a pause, until the
//! user says something new. They are looked at only while the task waits.
//!
//! Without a judge none of this is told to the model, and `watch` is that of `persistent.rs`.

use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Command, Family, Line, Space, Where, parse, what_is};
use ra_model::Verdict;
use ra_protocol::{Action, Geometry, Rect};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use super::of_task::When;
use crate::goals::{plain, short};
use crate::locate::{How, Want, point};
use crate::progress::{Step, WatchEvent};
use crate::session::action::locate::{self, Locate};
use crate::session::checks::asks::Work;
use crate::session::checks::judge::{Ask, Judgment, Look, Purpose, Shown};
use crate::session::live::Basis;
use crate::session::request::tell::Whom;
use crate::session::{Call, Cmd, Cut, Flow, Run, Session, Task, TaskState, Timer, Track, What};
use crate::sheet::Picture;

/// Told after `watch` to a model whose session has a judge.
pub(in crate::session) const ACTOR: &str = "
What shows only for a few seconds is gone before you have answered. Prepare what to do then: say
after the watch what you wait for, and write the commands for it on the next lines, for example
watch 600 600 40 360 120 for an incoming call
(Answer button) click 780 100
Whenever that region changes (without one: the screen), a small model looks at a new picture of it.
When it finds that what you wait for has come, the commands are carried out at once, without you,
and you check them on the next screenshot. When it cannot tell, you are asked. It knows nothing of
the task and is not shown the rest of the screen: say what is to be seen in the region. You have not
seen the screen that the commands will meet: name the target of each click as it will be called
there, and rather click than press keys, which are not pressed on a region that is still changing.
Only actions, `wait`, `confirm` and `say` can be prepared; `confirm` goes before what it would go
before in any reply. The lines after a `wait MS still` or `wait MS for TEXT` are carried out once it
has come true; when it has not after MS, you are asked. With no commands you are asked when it has
come.
";

/// Told after [`ACTOR`] where up to `most` things can be waited for at once.
pub(in crate::session) fn several(most: usize) -> String {
    format!(
        "\
You can wait for up to {most} things at once: write a `watch ... for` for each, all in one reply, the
most important first, each with its own seconds, region and commands:
watch 600 600 40 360 120 for item 2: an incoming call
(Answer button) click 780 100
watch 1800 0 700 300 80 for a message from Ana
(Message from Ana) click 150 740
`item 2:` says that item 2 of the list waits for it. When two come at once, the commands of the second
are carried out after those of the first, if it still shows then.
What has not come stays when you are asked about something else, and every request shows it. It is
looked at only while you wait: write `watch SECONDS` alone to go on waiting for it. A `watch ... for`
with the same words or the same item changes it, and `watch 0 for a message from Ana` drops it. All
are dropped when the user says something new, and one when its item came or is closed.
"
    )
}

/// The judge is shown this many pixels around the watched place: what shows there may reach a
/// little over it.
const AROUND: f64 = 16.0;
/// And no picture with a shorter side than this, the least that some decision models take
/// (`docs/extend/decisions.md`): more of the screen around the place then, not the place made larger.
const LEAST_SIDE: f64 = 280.0;

/// A command prepared, with the whole line it is of ([`Run::backlog`]).
type Prepared = (String, Option<String>);

/// A line that is no command to prepare, and why.
type Refused = (String, String);

/// What a reply has to do with a `watch ... for`.
pub(in crate::session) enum Awaited {
    /// It wrote one or more: the lines after each are the commands prepared for it.
    Prepares(Vec<Written>),
    /// Its lines are the commands prepared for what showed; what the first of them to touch the
    /// screen is held to, until it has.
    Runs(Option<Showed>),
}

/// What showed in this place, and is to be acted on before this time, the seconds given for it,
/// is over.
pub(in crate::session) struct Showed {
    place: Option<Rect>,
    until: Instant,
    seconds: u64,
}

/// A `watch ... for` of a reply that is still being read, and the lines after it.
pub(in crate::session) struct Written {
    line: String,
    /// Or why it is none, in words for the model.
    awaits: Result<Awaits, String>,
    lines: Vec<Prepared>,
}

/// What a task waits for, in the order its model gave.
#[derive(Default)]
pub(in crate::session) struct Watches {
    all: Vec<Awaits>,
    /// How many there have been.
    count: u64,
    /// When the judge was asked last, about any of them.
    asked: Option<Instant>,
}

/// One thing a task waits for.
pub(in crate::session) struct Awaits {
    /// Its number in the task, from 1.
    number: u64,
    /// The reply that wrote it.
    reply_id: String,
    line: String,
    what: String,
    /// The item of the task's list that waits for it, when the model said so.
    item: Option<usize>,
    /// The time it may take, when that is over, and where it is to show: anywhere without a place.
    wait: Duration,
    until: Instant,
    place: Option<Rect>,
    /// The commands to run then, and how their points are written, on what image.
    commands: Vec<Prepared>,
    space: Space,
    geometry: Geometry,
    /// The time of the controls' numbers when it was written ([`crate::Numbers::now`]): what the
    /// commands call by number is what had it then.
    numbers: u64,
    /// When the frame came that the judge was asked about last; at first, the one the watch was
    /// written on. Without one it is looked at in any case.
    seen: Option<Instant>,
    /// Its last answer was a yes that was not acted on: why, in words.
    held: Option<String>,
}

/// What follows from the judge's answers.
#[derive(Default)]
pub(in crate::session) struct Next {
    /// The number of the one whose commands run.
    run: Option<u64>,
    /// Those the model is asked about, and why, in words.
    over: Vec<u64>,
    why: Vec<String>,
}

/// Told once the commands prepared have run.
const TAKEN_UP: &str = "The commands above are the ones you had prepared. They were taken up by \
                        themselves, before you saw this screen: check on the screenshot what came \
                        of them, and go on from there.";

const QUOTES: &str = "\"“”";

/// `text` without the spaces and the quotes around it.
fn bare(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || QUOTES.contains(c))
}

/// `watch ... for WHAT` as the watch and what it waits for, which is none in a plain one.
pub(super) fn split(line: &str) -> (&str, Option<&str>) {
    match line.split_once(" for ") {
        Some((watch, what)) => (watch, Some(bare(what))),
        None => (line, None),
    }
}

/// The number of the list's item that `what`, `item N: WHAT` or `item N` alone, says it is for, and
/// the words.
fn tied(what: &str) -> (Option<usize>, &str) {
    let tied = || {
        let (item, rest) = what.split_at_checked(5)?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (number, words) = rest.split_at(digits);
        let words = match words.trim_start() {
            "" => "",
            words => words.strip_prefix(':')?,
        };
        let number = number.parse().ok()?;
        (item.eq_ignore_ascii_case("item ")).then_some((Some(number), bare(words)))
    };
    tied().unwrap_or((None, what))
}

/// The words of all of them, for the model.
fn named<'a>(all: impl IntoIterator<Item = &'a str>) -> String {
    let all: Vec<_> = all.into_iter().map(|what| format!("“{what}”")).collect();
    all.join(", ")
}

/// The commands among the lines after a `watch ... for`, up to the first line that is no command
/// to prepare, and that line with why. The commands before it are prepared without it, as in any
/// reply they are carried out before a line that is none: the model goes on from what they did.
/// The line alone, as an error, when they do nothing, or when one holds a key or a button down,
/// which it may take the rest to let go of. `has`: [`Session::knows`].
fn prepared(
    lines: &[Prepared],
    space: &Space,
    has: impl Fn(Family) -> bool,
) -> Result<(Vec<Prepared>, Option<Refused>), Refused> {
    let mut commands = Vec::new();
    let (mut acts, mut holds) = (false, false);
    for (line, whole) in lines {
        let action = match what_is(line, Where::Prepared, &has) {
            // Prose, as in any reply.
            Line::Nothing | Line::Prose => continue,
            Line::Command(Family::Common) => match parse(line, space) {
                Ok(Some(Command::Act(action))) => Ok(Some(action)),
                Ok(Some(Command::Numbered { act, .. })) => Ok(Some(act.at([0.0, 0.0]))),
                // A `wait` for something, `confirm` and `say`.
                Ok(_) => Ok(None),
                Err(error) => Err(error.0),
            },
            Line::Command(
                Family::List
                | Family::Jobs
                | Family::Memory
                | Family::Page
                | Family::Watch
                | Family::Consult,
            ) => unreachable!("none of them goes here"),
            // What is wrong with the line itself is said first.
            Line::NotHere(Family::Common, why) => {
                Err(parse(line, space).map_or_else(|error| error.0, |_| why))
            }
            Line::NotHere(_, why) => Err(why),
        };
        match action {
            Ok(action) => {
                acts |= (action.as_ref()).is_some_and(|act| !matches!(act, Action::Wait { .. }));
                holds |= matches!(
                    action,
                    Some(Action::KeyDown { .. } | Action::MouseDown { .. })
                );
                commands.push((line.clone(), whole.clone()));
            }
            Err(why) if acts && !holds => return Ok((commands, Some((line.clone(), why)))),
            Err(why) => return Err((line.clone(), why)),
        }
    }
    Ok((commands, None))
}

/// The part of the picture `whole` where `place` is, with a little around it and at the size it has
/// there, and which part that is; `None` when that is all of it. A small model takes several times
/// as long for a whole screen.
fn cut_out(whole: &Picture, place: Rect) -> Option<(Bytes, Rect)> {
    let span = |at: f64, size: f64, whole: u32| {
        let whole = f64::from(whole);
        let long = (size + 2.0 * AROUND).max(LEAST_SIDE).min(whole);
        let start = (at + size / 2.0 - long / 2.0).clamp(0.0, whole - long);
        (start as u32, (start + long).ceil() as u32)
    };
    let (left, right) = span(place.x, place.w, whole.width);
    let (top, bottom) = span(place.y, place.h, whole.height);
    let (width, height) = (right - left, bottom - top);
    if (width, height) == (whole.width, whole.height) {
        return None;
    }
    let part = whole.part([left, top], [width, height]).encode()?;
    let [x, y, w, h] = [left, top, width, height].map(f64::from);
    Some((part, Rect { x, y, w, h }))
}

/// Whether the action goes to whatever has the keyboard, or lies under the pointer, by then.
fn blind(action: &Action) -> bool {
    point(action).is_none()
        && !matches!(
            action,
            Action::Wait { .. } | Action::Open { .. } | Action::ReleaseAll {}
        )
}

impl Watches {
    pub(in crate::session) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// When the first of them is over by its time.
    pub(in crate::session) fn first_over(&self) -> Option<Instant> {
        self.all.iter().map(|awaits| awaits.until).min()
    }

    /// The items of the task's list that wait for one.
    pub(in crate::session) fn items(&self) -> Vec<usize> {
        self.all.iter().filter_map(|awaits| awaits.item).collect()
    }

    /// The task stood still for so long: that is no time of theirs. A question about them may have
    /// been broken off, so all are looked at again.
    pub(in crate::session) fn stood_still(&mut self, paused: Duration) {
        for awaits in &mut self.all {
            awaits.until += paused;
            awaits.seen = None;
        }
    }

    fn named(&self) -> String {
        named(self.all.iter().map(|awaits| awaits.what.as_str()))
    }

    /// Their lines, how long each may still take and what is done then, as the requests of the
    /// agent that acts have them. Empty when nothing is waited for.
    pub(in crate::session) fn text(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut text = String::from("Still waited for, looked at while you `watch`:\n");
        for awaits in &self.all {
            let left = short(awaits.until.saturating_duration_since(Instant::now()));
            let lines: Vec<_> = awaits
                .commands
                .iter()
                .map(|(line, _)| line.trim())
                .collect();
            let then = match lines.is_empty() {
                true => "you are asked".to_string(),
                false => lines.join("; "),
            };
            text.push_str(&format!("{} ({left} left) -> {then}\n", awaits.line));
        }
        text
    }
}

impl Awaits {
    /// Whether its time is over at `now`.
    pub(super) fn is_late(&self, now: Instant) -> bool {
        self.until <= now
    }

    /// Whether it is what a line for `item` with the words `what` is about.
    fn is_for(&self, item: Option<usize>, what: &str) -> bool {
        item.is_some() && self.item == item || plain(&self.what) == plain(what)
    }

    /// The step that says what became of the wait: with an answer of the judge's, the reply
    /// `answer` it came in; and in words, `detail`.
    fn step(&self, event: WatchEvent, answer: Option<&str>, detail: &Wording) -> Step {
        Step::Watch {
            event,
            number: self.number,
            text: self.what.clone(),
            reply_id: answer.map(Into::into),
            detail: detail.clone(),
            timeout_ms: (event == WatchEvent::Waiting).then_some(self.wait.as_millis() as u64),
        }
    }
}

impl Run {
    /// Whether `line` comes after a `watch ... for` of this reply: it is kept, not carried out.
    /// Where `several` things can be waited for, another such watch begins the next one.
    pub(in crate::session) fn prepares(
        &mut self,
        line: &str,
        whole: Option<&str>,
        several: bool,
    ) -> bool {
        let Some(Awaited::Prepares(written)) = &mut self.awaited else {
            return false;
        };
        let watch = || what_is(line, Where::Reply, |_| true) == Line::Command(Family::Watch);
        if several && split(line).1.is_some() && watch() {
            return false;
        }
        let last = written.last_mut().expect("it wrote one");
        (last.lines).push((line.to_string(), whole.map(str::to_string)));
        self.read.push(line.to_string());
        true
    }

    /// Whether the line read last is one of those: a watch, or a command prepared for it.
    pub(in crate::session) fn is_preparing(&self) -> bool {
        matches!(self.awaited, Some(Awaited::Prepares(_)))
    }

    /// Whether its lines are commands prepared for what showed.
    pub(in crate::session) fn was_prepared(&self) -> bool {
        matches!(self.awaited, Some(Awaited::Runs(_)))
    }
}

impl Session {
    // ---- what is waited for ----

    /// The acting agent's reply `run` wrote `line`, a watch for `what` to show, with its time and
    /// place or what is wrong with them: the lines after it are read as the commands prepared.
    pub(in crate::session) fn prepare(
        &mut self,
        run: &mut Run,
        line: &str,
        condition: Result<(Duration, Option<Rect>), String>,
        what: &str,
    ) -> Flow {
        let awaits = condition.and_then(|condition| self.awaits_of(run, line, condition, what));
        let written = Written {
            line: line.to_string(),
            awaits,
            lines: Vec::new(),
        };
        match (&mut run.awaited, written) {
            (Some(Awaited::Prepares(all)), written) => all.push(written),
            (
                _,
                Written {
                    awaits: Err(why), ..
                },
            ) => {
                return self.done(run, line, What::Bad(why), Flow::Stop(Cut::Parse));
            }
            (awaited, written) => *awaited = Some(Awaited::Prepares(vec![written])),
        }
        run.read.push(line.to_string());
        Flow::Continue
    }

    fn awaits_of(
        &self,
        run: &Run,
        line: &str,
        (wait, place): (Duration, Option<Rect>),
        what: &str,
    ) -> Result<Awaits, String> {
        let (item, mut what) = tied(what);
        if let Some(number) = item {
            let task = self.task.as_ref().expect("a reply is read for a task");
            let own = task.goals.words(number)?;
            what = if what.is_empty() { own } else { what };
        }
        if what.is_empty() {
            return Err("say after `for` what the screen is to show".into());
        }
        Ok(Awaits {
            number: 0,
            reply_id: run.call.reply_id.clone(),
            line: line.to_string(),
            what: what.to_string(),
            item,
            wait,
            until: Instant::now() + wait,
            place,
            commands: Vec::new(),
            space: run.call.space,
            geometry: run.geometry,
            numbers: run.numbers,
            seen: Some(run.frame_received),
            held: None,
        })
    }

    /// The reply `run` has ended: the watches it prepared commands for begin. When one of them
    /// cannot, the model is asked again at once, and the others stay.
    pub(in crate::session) fn await_it(&mut self, run: &mut Run) {
        let Some(Awaited::Prepares(written)) = run
            .awaited
            .take_if(|awaited| matches!(awaited, Awaited::Prepares(_)))
        else {
            return;
        };
        // What it did not get to write may be what matters most.
        let broken = run.error.is_some() || run.truncated;
        let mut told = |line: String, what| run.cmds.push(Cmd { line, what });
        let mut wrong = false;
        for Written {
            line,
            awaits,
            lines,
        } in written
        {
            if broken {
                let why = "your reply broke off before its end, so nothing is waited for";
                told(line, What::Bad(why.into()));
                continue;
            }
            let space = run.call.space;
            let begun = awaits.map_err(|why| (why, None)).and_then(|awaits| {
                let (commands, refused) = prepared(&lines, &space, |family| self.knows(family))
                    .map_err(|(line, why)| {
                        let what = "it is not waited for: a line after it";
                        (what.to_string(), Some((line, why)))
                    })?;
                let awaits = Awaits {
                    commands,
                    // Counted from the end of the reply.
                    until: Instant::now() + awaits.wait,
                    ..awaits
                };
                self.add_watch(awaits).map_err(|why| (why, None))?;
                Ok(refused)
            });
            match begun {
                Ok(refused) => {
                    told(line, What::Fine);
                    // Told with the next request, which comes once these have run or when nothing
                    // showed.
                    if let Some((line, why)) = refused {
                        let note =
                            format!("`{line}` was not prepared, nor what came after it: {why}.");
                        self.tell(Whom::Acts, note);
                    }
                }
                Err((why, after)) => {
                    told(line, What::Bad(why));
                    if let Some((line, why)) = after {
                        told(line, What::Bad(why));
                    }
                    wrong = true;
                }
            }
        }
        if wrong {
            run.stopped = Some(Cut::Parse);
        } else if !broken {
            run.stopped = Some(Cut::Ended);
            self.arm(run, None);
        }
    }

    /// `awaits` is waited for from now on. It takes the place of one that is for the same item or
    /// has the same words, and of the only one there may be. The error says, in words for the
    /// model, why it is not.
    fn add_watch(&mut self, mut awaits: Awaits) -> Result<(), String> {
        let most = self.config.persistent_watches;
        let task = self.task.as_mut().expect("a reply is read for a task");
        let (id, watches) = (task.id, &mut task.awaits);
        let same =
            (watches.all.iter()).position(|old| most == 1 || old.is_for(awaits.item, &awaits.what));
        if same.is_none() && watches.all.len() >= most {
            return Err(format!(
                "you wait for {most} things already, as many as may be: {}. Drop one before it, \
                 `watch 0 for` and its words",
                watches.named()
            ));
        }
        watches.count += 1;
        awaits.number = watches.count;
        let waiting = awaits.step(WatchEvent::Waiting, None, &Wording::default());
        let lines = awaits.commands.iter().map(|(line, _)| line);
        let record = json!({
            "kind": "watch",
            "event": "armed",
            "task": id,
            "watch": awaits.number,
            "seconds": awaits.wait.as_secs(),
            "region": awaits.place,
            "reply_id": awaits.reply_id,
            "for": awaits.what,
            "item": awaits.item,
            "prepared": lines.collect::<Vec<_>>(),
        });
        let place = same.unwrap_or(watches.all.len());
        watches.all.insert(place, awaits);
        if let Some(at) = same {
            let old = watches.all[at + 1].number;
            self.drop_watches(&say!("why.new_watch"), |awaits| awaits.number == old);
        }
        self.record(record);
        self.step(id, waiting);
        Ok(())
    }

    /// `watch 0 for WHAT`: `what` is waited for no longer.
    pub(super) fn unwatch(&mut self, run: &mut Run, line: &str, what: &str) -> Flow {
        let (item, words) = tied(what);
        let dropped = self.drop_watches(&say!("why.dropped"), |awaits| awaits.is_for(item, words));
        let task = self.task.as_ref().expect("a reply is read for a task");
        let done = if !dropped.is_empty() {
            run.listed = true;
            What::Fine
        } else if task.awaits.is_empty() {
            What::Bad("you wait for nothing".into())
        } else {
            let others = task.awaits.named();
            What::Bad(format!("you do not wait for that, but for {others}"))
        };
        self.done(run, line, done, Flow::Continue)
    }

    /// Those of what the task waits for that `which` names are over, for `reason`: returns them.
    pub(super) fn watches_over(
        &mut self,
        reason: &Wording,
        which: impl Fn(&Awaits) -> bool,
    ) -> Vec<Awaits> {
        let Some(task) = self.task.as_mut() else {
            return Vec::new();
        };
        let id = task.id;
        let over: Vec<_> = (task.awaits.all)
            .extract_if(.., |awaits| which(awaits))
            .collect();
        for awaits in &over {
            self.step(id, awaits.step(WatchEvent::Over, None, reason));
        }
        over
    }

    /// The same where the model is not asked because of it.
    pub(in crate::session) fn drop_watches(
        &mut self,
        reason: &Wording,
        which: impl Fn(&Awaits) -> bool,
    ) -> Vec<Awaits> {
        let over = self.watches_over(reason, which);
        for awaits in &over {
            self.record(json!({
                "kind": "watch",
                "event": "dropped",
                "task": self.task.as_ref().map(|task| task.id),
                "watch": awaits.number,
                "reason": reason,
            }));
        }
        over
    }

    /// Item `number` of the list came or is closed: it waits for nothing any more.
    pub(super) fn item_waits_no_more(&mut self, number: usize) {
        let why = say!("why.item_over", number = number);
        self.drop_watches(&why, |awaits| awaits.item == Some(number));
    }

    /// The user said something new: whatever was prepared before is void, and the model is told.
    pub(in crate::session) fn words_end_watches(&mut self) {
        let over = self.drop_watches(&say!("why.user_said"), |_| true);
        if !over.is_empty() {
            let all = named(over.iter().map(|awaits| awaits.what.as_str()));
            let note = format!(
                "You wait no longer for {all}, as the user said something new: write a `watch` \
                 again for what still holds."
            );
            self.tell(Whom::Acts, note);
        }
    }

    /// The words for what was over by its time at `now`.
    pub(super) fn time_is_over(&self, now: Instant) -> Wording {
        let watches = &self.task.as_ref().expect("the caller has one").awaits;
        let over = watches.all.iter().filter(|awaits| awaits.is_late(now));
        let over: Vec<_> = over.map(|awaits| awaits.what.as_str()).collect();
        match over.is_empty() || watches.all.len() == 1 {
            true => say!("why.time_over"),
            false => say!("why.time_over_for", what = named(over)),
        }
    }

    /// What is over by its time while the model works is told with its next request. One whose
    /// time is over while the task waits wakes it (`persistent.rs`).
    fn watches_lapse(&mut self) {
        let now = Instant::now();
        let Some(task) = (self.task.as_ref()).filter(|task| task.state == TaskState::Running)
        else {
            return;
        };
        if !self.rules().waits_long {
            self.drop_watches(&say!("why.persistent_off"), |_| true);
        } else if task.awaits.first_over().is_some_and(|first| first <= now) {
            let why = self.time_is_over(now);
            self.drop_watches(&why, |awaits| awaits.is_late(now));
            self.tell(Whom::Acts, format!("While you worked, {why}."));
        }
    }

    /// What the task waits for now, with a judge that says when it shows: nothing once the time
    /// is over.
    pub(in crate::session) fn awaits(&self) -> &[Awaits] {
        match &self.task {
            Some(Task {
                state: TaskState::Watching { until, .. },
                awaits,
                ..
            }) if Instant::now() < *until => &awaits.all,
            _ => &[],
        }
    }

    fn awaited(&self, number: u64) -> Option<&Awaits> {
        self.awaits().iter().find(|awaits| awaits.number == number)
    }

    // ---- when it is looked at, and what is done then ----

    /// Whether the user is saying something that may be about what the task is to do next.
    fn user_speaks(&self) -> bool {
        self.user_talks || self.live_heeds()
    }

    /// Whether the next line of agent's reply `run`, one of the commands prepared, is not to be
    /// read yet: the `wait` before it is not over, or the user is saying something and none of the
    /// commands has touched the screen yet. From the first that did the gate holds them back while
    /// the user speaks, as those of any reply.
    pub(in crate::session) fn holds_back(&self, i: usize, run: &Run) -> bool {
        match &run.awaited {
            Some(Awaited::Runs(showed)) => {
                self.agents[i].mind.waiting.is_some() || showed.is_some() && self.user_speaks()
            }
            _ => false,
        }
    }

    /// The `wait` that the agent's prepared commands stood at came true: those after it go on. Once
    /// one has touched the screen the next meets it as it is now, and is checked against that. Not
    /// with another app in front than the agent works in: against the frame from before it, the
    /// gate refuses the text and the keys that would go there.
    pub(in crate::session) fn go_on(&mut self, i: usize) {
        let away = self.away().is_some();
        let agent = &mut self.agents[i];
        if let (Some(run), Some(frame)) = (&mut agent.mind.run, &self.world.frame)
            && matches!(run.awaited, Some(Awaited::Runs(None)))
            && run.geometry == frame.meta.geometry
            && !away
        {
            run.refresh(frame);
        }
        self.drain(i);
    }

    /// Whether anything in `place`, or without one on the screen, changed after a frame that came
    /// at `since`.
    fn changed_there(&self, place: Option<Rect>, since: Instant) -> bool {
        let changes = &self.world.changes;
        match place {
            Some(place) => changes.changed_after(place, since),
            None => changes.last_change().is_some_and(|at| at > since),
        }
    }

    /// Commands prepared for one thing have run, and the judge had seen another beside it: that one
    /// is looked at again now, before the model is asked. The commands that ran may have been cut
    /// short, but not by the user or with the right to act: then the model looks first.
    fn next_in_turn(&mut self) {
        let (Some(task), Some(frame)) = (&self.task, &self.world.frame) else {
            return;
        };
        let agent = &self.agents[self.actor];
        let ran = agent.mind.last.as_ref().is_some_and(|last| {
            last.prepared
                && !last.reported
                && !matches!(last.cut, Some(Cut::Lost | Cut::Steered))
                && (agent.mind.next == When::Now || self.at_rest(last, frame))
        });
        if !ran
            || task.state != TaskState::Running
            || agent.mind.run.is_some()
            || agent.mind.waiting.is_some()
            || task.awaits.all.iter().all(|awaits| awaits.held.is_none())
            || self.world.actions.values().any(Track::open)
        {
            return;
        }
        let until = task.awaits.first_over().expect("one is held");
        let task = self.task.as_mut().expect("seen above");
        task.state = TaskState::Watching {
            until,
            region: None,
        };
    }

    /// Asks the judge whether what the task waits for shows, when it may be asked: about all whose
    /// place has changed since it was asked about them last.
    pub(in crate::session) fn mind_the_awaited(&mut self) {
        self.watches_lapse();
        self.next_in_turn();
        let awaits = self.awaits();
        if awaits.is_empty() {
            return;
        }
        let frame = self.world.frame.as_ref().expect("it was written on one");
        let geometry = frame.meta.geometry;
        if awaits.iter().any(|awaits| awaits.geometry != geometry) {
            return self.wake_watch(&say!("why.other_layout"), |awaits| {
                awaits.geometry != geometry
            });
        }
        let every = Duration::from_secs_f64(self.config.persistent_watch_s);
        let now = Instant::now();
        let asked = self.task.as_ref().expect("it waits").awaits.asked;
        if self.judge_looks() || asked.is_some_and(|at| now < at + every) {
            return;
        }
        let due = |awaits: &&Awaits| match awaits.held {
            // It showed: whether it still does matters once the user is done speaking.
            Some(_) => !self.user_speaks(),
            None => (awaits.seen).is_none_or(|seen| self.changed_there(awaits.place, seen)),
        };
        let due: Vec<_> = awaits.iter().filter(due).collect();
        let Some(first) = due.first() else {
            return;
        };
        let reply_id = first.reply_id.clone();
        let whole = (due.iter().any(|awaits| awaits.place.is_some()))
            .then(|| Picture::decode(&frame.jpeg))
            .flatten();
        // Two in one place are asked about on one picture.
        let mut pictures: Vec<(Option<Rect>, Bytes)> = Vec::new();
        let (mut looks, mut shown) = (Vec::new(), Vec::new());
        for awaits in due {
            let part = whole.as_ref().zip(awaits.place);
            let part = part.and_then(|(whole, place)| cut_out(whole, place));
            let (jpeg, crop) = match part {
                Some((part, crop)) => (part, Some(crop)),
                None => (frame.jpeg.clone(), None),
            };
            let seen = pictures.iter().position(|(of, _)| *of == crop);
            shown.push(Shown {
                what: awaits.what.clone(),
                picture: seen.unwrap_or(pictures.len()),
                part: crop.is_some(),
            });
            looks.push(Look {
                watch: awaits.number,
                crop,
            });
            if seen.is_none() {
                pictures.push((crop, jpeg));
            }
        }
        let pictures = pictures.into_iter().map(|(_, jpeg)| jpeg).collect();
        let basis = Basis::of(frame);
        let (id, seen) = (basis.id, basis.received);
        let about: Vec<u64> = looks.iter().map(|look| look.watch).collect();
        let purpose = Purpose::Awaited {
            reply_id,
            basis,
            looks,
        };
        if !self.ask_judge(self.actor, Ask::shows(&shown), id, pictures, purpose) {
            return;
        }
        let watches = &mut self.task.as_mut().expect("it waits").awaits;
        watches.asked = Some(now);
        for awaits in &mut watches.all {
            if about.contains(&awaits.number) {
                awaits.seen = Some(seen);
            }
        }
        // A change meanwhile is asked about as soon as this may be asked again.
        self.after(every, Timer::Tick);
    }

    /// What the judge's answer `asked`, about the frame `basis`, comes to for each of the watches
    /// `looks` of the piece of work `work`: in words for its record, and what is to be done once it
    /// is recorded. No judgments are a question that failed, for `error`.
    pub(in crate::session) fn awaited_judged(
        &mut self,
        asked: &str,
        work: Work,
        (looks, basis): (&[Look], &Basis),
        judgments: Option<&[Judgment]>,
        error: Option<&str>,
    ) -> (Vec<&'static str>, Next) {
        let mut next = Next::default();
        let (mut outcomes, mut failed) = (Vec::new(), Vec::new());
        let mut first: Option<String> = None;
        let because = |reason: &str| match reason {
            "" => String::new(),
            reason => format!(" ({})", reason.trim_end_matches('.')),
        };
        for (k, look) in looks.iter().enumerate() {
            let same = (self.task.as_ref()).is_some_and(|task| task.id == work.task);
            let Some(awaits) = self.awaited(look.watch).filter(|_| same) else {
                // One that still stands was not told what it said, so it is looked at again.
                let task = self.task.as_mut().filter(|_| same);
                let mut all = task.into_iter().flat_map(|task| &mut task.awaits.all);
                if let Some(awaits) = all.find(|awaits| awaits.number == look.watch) {
                    awaits.seen = None;
                }
                outcomes.push("too late");
                continue;
            };
            let what = awaits.what.clone();
            let (prepared, was_held) = (!awaits.commands.is_empty(), awaits.held.clone());
            let judgment = judgments.map(|judgments| &judgments[k]);
            let reason = match judgment {
                Some(judgment) => judgment.reason.trim(),
                None => error.unwrap_or_default(),
            };
            let mut held = None;
            let mut why = None;
            let (event, outcome) = match judgment.map(|judgment| judgment.verdict) {
                None => {
                    failed.push(what.clone());
                    next.over.push(look.watch);
                    (WatchEvent::Failed, "failed, the model looks")
                }
                Some(Verdict::Unsure) => {
                    why = Some(format!(
                        "the check whether “{what}” shows was unsure{}, so nothing that was \
                         prepared was carried out",
                        because(reason)
                    ));
                    (WatchEvent::Unsure, "unsure, the model looks")
                }
                Some(Verdict::No) => match was_held {
                    Some(held) => {
                        why = Some(format!(
                            "“{what}” showed{held}, and now it is gone{}, so nothing that was \
                             prepared was carried out",
                            because(reason)
                        ));
                        (WatchEvent::Missed, "missed, the model looks")
                    }
                    None => (WatchEvent::No, "not yet"),
                },
                Some(Verdict::Yes) if !prepared => {
                    why = Some(format!("“{what}” shows"));
                    (WatchEvent::Yes, "it shows")
                }
                Some(Verdict::Yes) if self.user_speaks() => {
                    held = Some(" while the user was speaking".into());
                    (WatchEvent::Yes, "it shows, the user speaks")
                }
                // They run in the order the model gave.
                Some(Verdict::Yes) => match &first {
                    Some(first) => {
                        held = Some(format!(" together with “{first}”, which came first"));
                        (WatchEvent::Yes, "it shows, after another")
                    }
                    // It may only have begun to show, or be gone: one more look settles it.
                    None if was_held.is_none() && !self.stands(look.watch, basis) => {
                        first = Some(what);
                        held = Some(", but the screen had changed since the look at it".into());
                        (WatchEvent::Yes, "it shows, changed since")
                    }
                    None => {
                        first = Some(what);
                        next.run = Some(look.watch);
                        (WatchEvent::Yes, "it shows")
                    }
                },
            };
            if let Some(why) = why {
                next.over.push(look.watch);
                next.why.push(why);
            }
            outcomes.push(outcome);
            let task = self.task.as_mut().expect("seen above");
            let mut all = task.awaits.all.iter_mut();
            let awaits = all.find(|awaits| awaits.number == look.watch);
            let awaits = awaits.expect("seen above");
            awaits.held = held;
            let step = awaits.step(event, Some(asked), &reason.into());
            let id = task.id;
            self.step(id, step);
        }
        if !failed.is_empty() {
            next.why.push(format!(
                "the check whether {} shows failed{}, so nothing that was prepared was carried out",
                named(failed.iter().map(String::as_str)),
                because(error.unwrap_or_default())
            ));
        }
        (outcomes, next)
    }

    /// Whether the first command of watch `number` to touch the screen holds for the screen as it
    /// is now, the judge having seen it in the frame `basis`: the place has not changed since, or
    /// its target is a control the newest frame shows.
    fn stands(&mut self, number: u64, basis: &Basis) -> bool {
        let awaits = self.awaited(number).expect("the caller saw it");
        if !self.changed_there(awaits.place, basis.received) {
            return true;
        }
        let first = awaits.commands.iter().find_map(|(line, _)| {
            let (action, numbered) = match parse(line, &awaits.space) {
                Ok(Some(Command::Act(action))) => (action, None),
                Ok(Some(Command::Numbered { target, act })) => {
                    let control = self.world.numbers.meant(target.number, awaits.numbers);
                    let want = Want::numbered(target.number, target.name.as_deref(), control);
                    (act.at(want.at), Some(want))
                }
                _ => return None,
            };
            let touches = !matches!(action, Action::Wait { .. });
            touches.then(|| (line.clone(), action, numbered))
        });
        let Some((line, action, numbered)) = first else {
            return true;
        };
        let own = &self.config.control_words;
        let Some(want) = numbered.or_else(|| Want::of(&line, &action, own)) else {
            return !blind(&action);
        };
        let on = locate::Basis {
            frame: basis.id,
            geometry: basis.geometry,
            screen: &basis.screen,
        };
        matches!(
            self.locate(self.actor, &line, want, on, false),
            Locate::Now(Ok(found))
                if matches!(found.how, How::Number | How::Name | How::PointChecked)
        )
    }

    /// Does what follows from the judge's answers in the piece of work `work`, unless the task waits
    /// no more by now: they may have used up the budget. `call` is the question, about the frame
    /// `basis`.
    pub(in crate::session) fn awaited_next(
        &mut self,
        next: Next,
        work: Work,
        basis: Basis,
        call: &Call,
        first_byte: Option<Instant>,
    ) {
        if self.awaits().is_empty() || self.work().task != work.task {
            return;
        }
        let why = Wording::from(next.why.join("; "));
        let over = |awaits: &Awaits| next.over.contains(&awaits.number);
        match next.run {
            Some(number) => {
                if !next.over.is_empty() {
                    self.watches_over(&why, over);
                    let note = format!("Beside what you had prepared for: {why}.");
                    self.tell(Whom::Acts, note);
                }
                self.run_prepared(number, basis, call, first_byte);
            }
            None if next.over.is_empty() => {}
            None => self.wake_watch(&why, over),
        }
    }

    /// What the task waited for as watch `number` shows in the frame `basis`: the commands prepared
    /// for it run, as the acting agent's reply to a request made on that frame.
    fn run_prepared(
        &mut self,
        number: u64,
        basis: Basis,
        asked: &Call,
        first_byte: Option<Instant>,
    ) {
        let i = self.actor;
        let awaits = self.watches_over(&say!("why.shows"), |awaits| awaits.number == number);
        let awaits = awaits.into_iter().next().expect("the caller saw it");
        let seconds = self.watch_over();
        // What became of the commands before it, in the same turn.
        let before = match self.agents[i]
            .mind
            .last
            .as_ref()
            .is_some_and(|last| last.prepared)
        {
            true => self.last_commands(i, "What became of the commands before:"),
            false => String::new(),
        };
        let before = match before.trim_start() {
            "" => String::new(),
            before => format!("{before}\n"),
        };
        self.next_run += 1;
        let call = Call {
            space: awaits.space,
            sent: asked.sent,
            ..self.call(i, self.next_run)
        };
        self.record(json!({
            "kind": "watch",
            "event": "came",
            "task": call.task,
            "watch": awaits.number,
            "reply_id": call.reply_id,
            "of": awaits.reply_id,
            "frame_id": basis.id,
            "elapsed_s": seconds,
        }));
        let text = format!(
            "{before}After {seconds}s on this task, what you waited for showed: “{}”. The commands you \
             had prepared for it were taken up at once.\n",
            awaits.what
        );
        let now = Instant::now();
        let run = Run {
            basis: basis.id,
            proposed_on: basis.id,
            geometry: basis.geometry,
            numbers: awaits.numbers,
            screen: basis.screen,
            frame_captured_us: basis.captured_us,
            frame_sent_us: basis.sent_us,
            frame_received: basis.received,
            lines: None,
            backlog: awaits
                .commands
                .into_iter()
                .map(|(line, whole)| (line, now, whole))
                .collect(),
            first_byte,
            ended: true,
            progress: true,
            awaited: Some(Awaited::Runs(Some(Showed {
                place: awaits.place,
                until: awaits.until,
                seconds: awaits.wait.as_secs(),
            }))),
            ..self.new_run(call, None, text, true)
        };
        let agent = &mut self.agents[i];
        // It is asked once their results show.
        agent.mind.next = When::Rest;
        agent.mind.run = Some(run);
        agent.mind.mail.drops(TAKEN_UP);
        self.tell(Whom::Agent(i), TAKEN_UP);
    }

    /// Why `action`, the next one of the reply `run`, is not sent: it was prepared for something
    /// whose time was over before the right to act came, or for a screen that has changed after
    /// the frame the judge saw it on, and nothing else would tell. Only the first of the commands
    /// to touch the screen is held to that; what follows it meets the screen as that one changed
    /// it.
    pub(in crate::session) fn gone(&self, run: &mut Run, action: &Action) -> Option<String> {
        if matches!(action, Action::Wait { .. }) {
            return None;
        }
        let Some(Awaited::Runs(showed)) = &mut run.awaited else {
            return None;
        };
        let showed = showed.take()?;
        if Instant::now() >= showed.until {
            return Some(format!(
                "what you waited for showed, but the {} s you gave it were over before this \
                 could be done",
                showed.seconds
            ));
        }
        (blind(action) && self.changed_there(showed.place, run.frame_received)).then(|| {
            "what you waited for showed, but the screen has changed since, and this would have \
             gone to whatever is there now"
                .into()
        })
    }
}
