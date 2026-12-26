//! The facts a round that thinks is given ([`Info`]), and those it asks for meanwhile
//! (`cx/info.rs`). Whatever picks among them or judges them is the team's.
//!
//! What a team did and was told in a task is kept here ([`Thought`]), not as the texts of an agent
//! with a model: each model it asks reads it in its own way of writing points
//! ([`Session::asked_as`]). None of it is kept for an agent with a model.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Command, Points, Space, parse, respaced, types_into};
use ra_model::{Observation, Part, Role, Turn};
use ra_protocol::{Action, Elements, FrameId, Point, ReceiptStatus, Rect};
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::cx::info::Fact;
use crate::cx::{NoAnswer, Refused};
use crate::locate::{self, Can, Locating, Next, Want};
use crate::numbers::{Meant, Numbered};
use crate::prompt::{self, Controls, ResultLine, Sticky};
use crate::round::{AskedAs, Began, Changed, Info, Line, Means, Past, Round, Screen, Stepped};
use crate::session::action::find;
use crate::session::live::Basis;
use crate::session::request::pieces::{Beside, On};
use crate::session::request::tell::Token;
use crate::session::request::{replies, shown};
use crate::session::screen::app_before::Before;
use crate::session::screen::looks::Showed;
use crate::session::screen::{recent, zoom};
use crate::session::task::began;
use crate::session::{Cmd, Session, TaskState, Track, What, points};

/// The most screens a round looked at whose steps may still come.
const LOOKS: usize = 16;

/// What a team that thinks has of the task under way.
#[derive(Default)]
pub(in crate::session) struct Thought {
    /// Its rounds, oldest first; the last is the one under way.
    rounds: Vec<One>,
    /// The screen its steps are meant for.
    on: Option<Seen>,
    /// Those it looked at in this round, the newest last.
    looks: VecDeque<Basis>,
    /// What it was told of a wait of its own, which stands on that step.
    waited: Vec<String>,
    /// The screen when the user began their last words, and how many they had said then.
    began: Option<(usize, Began)>,
    beside: With,
}

/// One round.
struct One {
    /// What others told it, which it was told with this round.
    notes: Vec<String>,
    inbox: Vec<(String, String)>,
    /// How much the user had said when it began.
    heard: usize,
    steps: Vec<Kept>,
    /// Why the rest of it was not read.
    cut: Option<String>,
}

/// One step.
struct Kept {
    /// In pixels.
    line: String,
    /// As a model wrote it, and how that one writes points.
    by: Option<(String, Points)>,
    /// No command.
    prose: bool,
    /// Kept for what a long wait is for, and not carried out yet.
    prepared: bool,
    at: Duration,
    came: Came,
    /// How a wait of its ended: a model reads that in the notes that come with its next request.
    outcome: Option<String>,
}

impl Kept {
    /// As the session reads it.
    fn written(&self) -> &str {
        self.by.as_ref().map_or(&self.line, |(line, _)| line)
    }
}

/// What came of a step.
enum Came {
    /// As far as the session knows it now.
    Open(What),
    Known(Known),
}

#[derive(Clone)]
pub(in crate::session) struct Known {
    ran: bool,
    /// It was an action, and was carried out: no wait.
    pub(in crate::session) acted: bool,
    pub(in crate::session) changed: Option<bool>,
    pub(in crate::session) text: String,
    /// The controls it found, whose places each model is told in its own points.
    found: Vec<Numbered>,
}

/// What goes with one round alone.
#[derive(Default)]
struct With {
    sheet: Option<recent::Sheet>,
    began: Option<began::Began>,
    showed: Showed,
}

/// A screen, with what is asked of it later.
struct Seen {
    screen: Screen,
    /// The frame that brought its picture.
    picture: FrameId,
    truncated: bool,
    near: Option<Point>,
    basis: Basis,
    before: Option<Before>,
}

impl Seen {
    fn controls(&self) -> Controls<'_> {
        Controls {
            numbered: &self.screen.controls,
            truncated: self.truncated,
            near: self.near,
        }
    }
}

impl Thought {
    /// The size of the screen its steps are meant for.
    fn image(&self) -> [u32; 2] {
        (self.on.as_ref()).map_or([1, 1], |on| on.screen.size)
    }

    /// A step as a model that writes points this `way` would have written it.
    fn written(&self, step: &Kept, way: Points) -> String {
        let image = self.image();
        match &step.by {
            Some((as_written, by)) if *by == way => as_written.clone(),
            _ => respaced(&step.line, &all(Points::Pixels, image), &all(way, image)),
        }
    }

    /// The actions it does not know the end of yet, by their ids.
    pub(in crate::session) fn open_actions(&self) -> impl Iterator<Item = &String> {
        self.open().filter_map(|what| match what {
            What::Action(id) => Some(id),
            _ => None,
        })
    }

    fn open(&self) -> impl Iterator<Item = &What> {
        let steps = self.rounds.iter().flat_map(|one| &one.steps);
        steps.filter_map(|step| match &step.came {
            Came::Open(what) => Some(what),
            Came::Known(_) => None,
        })
    }

    /// Its wait `line` is over, as `note` tells a model.
    pub(in crate::session) fn has_waited(&mut self, line: &str, outcome: &str, note: &str) {
        let steps = self.rounds.iter_mut().rev().flat_map(|one| &mut one.steps);
        if let Some(step) = { steps }.find(|step| step.written() == line) {
            step.outcome = Some(outcome.into());
            self.waited.push(note.into());
        }
    }

    /// What it was told by others and the session.
    pub(in crate::session) fn heard(&self) -> Vec<String> {
        let told = self.rounds.iter().flat_map(|one| {
            let notes = one.notes.iter().filter(|note| !self.waited.contains(note));
            let inbox = one.inbox.iter();
            (notes.cloned()).chain(inbox.map(|(from, text)| format!("`{from}` says: {text}")))
        });
        told.collect()
    }

    /// Its replies before the round under way, by their rounds: one that had no command is none.
    fn replies(&self) -> impl Iterator<Item = usize> {
        let before = self.rounds.len().saturating_sub(1);
        let replied = |one: &One| one.steps.iter().any(|step| !step.prose);
        (0..before).filter(move |k| replied(&self.rounds[*k]))
    }
}

/// What the session keeps for its teams beside what is of one round.
#[derive(Default)]
pub(in crate::session) struct Facts {
    waits: Vec<(usize, Wait)>,
    /// How many close-ups were asked for.
    zooms: u64,
}

impl Facts {
    /// The task is over: nobody is told anything of the next one.
    pub(super) fn no_task(&mut self) {
        self.waits.clear();
    }
}

/// A question whose answer is not known yet.
enum Wait {
    Fact(Fact),
    Zoom(u64, oneshot::Sender<Result<Bytes, Refused>>),
}

impl Wait {
    fn is_wanted(&self) -> bool {
        !match self {
            Wait::Fact(Fact::Look(to) | Fact::Newest(to) | Fact::Changed(to)) => to.is_closed(),
            Wait::Fact(Fact::Steps(to) | Fact::Settled(to)) => to.is_closed(),
            Wait::Fact(Fact::Zoom(_, to)) | Wait::Zoom(_, to) => to.is_closed(),
            Wait::Fact(Fact::Means(_, to)) => to.is_closed(),
            Wait::Fact(Fact::AskedAs(_, _, to)) => to.is_closed(),
            Wait::Fact(Fact::PolicySaid(to) | Fact::PolicyDue(to)) => to.is_closed(),
            Wait::Fact(Fact::PolicyRecorded(to)) => to.is_closed(),
            Wait::Fact(Fact::PolicyWriting(to)) => to.is_closed(),
            Wait::Fact(Fact::Tools(to)) => to.is_closed(),
            Wait::Fact(Fact::Tool(_, to)) => to.is_closed(),
            Wait::Fact(Fact::KeptPolicies(to)) => to.is_closed(),
        }
    }
}

// ---- older key screens ----

/// The key screens of the task under way, as `recent` picks them, for the rounds that say how many
/// they need ([`Round::keeps`]). Without one nothing is kept.
#[derive(Debug)]
pub(crate) struct Older {
    /// Of each agent: how many it needs, and the picture it looks at: older is what came before.
    of: Vec<(usize, FrameId)>,
    kept: VecDeque<Past>,
    /// The most they may take together.
    most_bytes: usize,
}

/// As a [`crate::cx::Cx`] has them.
pub(crate) type Shared = Arc<Mutex<Older>>;

impl Older {
    /// None when none of the rounds of these agents needs any, nor a look, which needs so many.
    pub(crate) fn new<'a>(
        rounds: impl Iterator<Item = Option<&'a Arc<dyn Round>>>,
        looks: usize,
        most_mb: u32,
    ) -> Option<Shared> {
        let of: Vec<_> = rounds
            .map(|round| (round.map_or(0, |round| round.keeps()).max(looks), 0))
            .collect();
        of.iter().any(|(keeps, _)| *keeps > 0).then(|| {
            Arc::new(Mutex::new(Self {
                of,
                kept: VecDeque::new(),
                most_bytes: most_mb as usize * 1_000_000,
            }))
        })
    }

    fn keep(&mut self, one: Past) {
        self.kept.push_back(one);
        // One more than anybody asks for: the newest may be the one they look at.
        let most = 1 + self.of.iter().map(|(keeps, _)| *keeps).max().unwrap_or(0);
        let mut bytes: usize = self.kept.iter().map(|one| one.picture.len()).sum();
        while self.kept.len() > most || bytes > self.most_bytes {
            let gone = self.kept.pop_front().expect("they are more than nothing");
            bytes -= gone.picture.len();
        }
    }

    /// Those agent `i` is shown, the oldest first.
    pub(crate) fn of(&self, i: usize) -> Vec<Past> {
        let (keeps, on) = self.of[i];
        let older = self.kept.iter().rev().filter(|one| one.frame < on);
        let mut older: Vec<Past> = older.take(keeps).cloned().collect();
        older.reverse();
        older
    }
}

fn lock(older: &Shared) -> std::sync::MutexGuard<'_, Older> {
    older.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Those agent `i` is shown ([`crate::cx::Cx::screens`]).
pub(crate) fn older(shared: Option<&Shared>, i: usize) -> Vec<Past> {
    shared.map_or(Vec::new(), |older| lock(older).of(i))
}

impl Session {
    /// The newest frame is a key frame.
    pub(in crate::session) fn keeps_older(&mut self) {
        let under_way = self.live() || self.live_mode.is_on();
        let (Some(older), true) = (self.replaced.older(), under_way) else {
            return;
        };
        let frame = self.world.frame.as_ref().expect("it has just come");
        lock(older).keep(Past {
            at: self.since_the_task_began(),
            frame: self.world.picture,
            picture: frame.jpeg.clone(),
        });
    }

    /// A task began, or Live has none before it any more: the screens until now are none of its own, but for
    /// the one it begins with.
    pub(in crate::session) fn older_anew(&mut self) {
        let Some(older) = self.replaced.older() else {
            return;
        };
        lock(older).kept.clear();
        if self.world.frame.is_some() && !self.screen_hidden() {
            self.keeps_older();
        }
    }

    // ---- what a round is told ----

    /// What agent `i` is told when its round begins, which is now, with the token of what others
    /// told it.
    pub(in crate::session) fn info(&mut self, i: usize) -> (Info, Token) {
        let heard = self.task.as_ref().map_or(0, |task| task.user.len());
        let fits = self.began_for(i, false).is_some();
        let began = self.user_began.take_if(|_| fits);
        let of = zoom::For::Agent(i);
        let showed = self.showed(&of);
        self.looks_done(&of);
        let last = self.agents[i].mind.last.as_ref();
        let cut = last.and_then(|last| self.cut_in_words(last.cut));
        let seen = self.seen();
        let mind = &mut self.agents[i].mind;
        let (told, token) = mind.mail.take();
        let thought = &mut mind.thought;
        if let Some(before) = thought.rounds.last_mut() {
            before.cut = cut;
        }
        thought.rounds.push(One {
            notes: told.notes,
            inbox: told.inbox,
            heard,
            steps: Vec::new(),
            cut: None,
        });
        match &began {
            Some(began) => thought.began = Some((heard, began.told())),
            // Words since that nobody saw the beginning of.
            None => thought.began = thought.began.take().filter(|(then, _)| *then == heard),
        }
        thought.beside = With {
            sheet: mind.sheet.take(),
            began,
            showed,
        };
        thought.looks.clear();
        let began = thought.began.as_ref().map(|(_, began)| began.clone());
        let screen = self.is_on(i, seen);
        let policy = self.policy_told(i);
        let task = self.task.as_ref().expect("a round is of a task");
        let part = self.part_of(i).and_then(|(part, _)| part);
        let info = Info {
            task: task.id,
            goal: part.unwrap_or(&task.text).to_string(),
            said: task.user.clone(),
            began,
            screen,
            steps: self.steps_of(i),
            notes: task.remembered.clone(),
            heard: self.agents[i].mind.thought.heard(),
            earlier: self.earlier.all(),
            memories: self.memories_known(),
            persistent: self.config.persistent,
            policy,
        };
        (info, token)
    }

    /// The newest screen.
    fn seen(&self) -> Seen {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let controls = self.controls();
        let size = frame.meta.geometry.image;
        let text = prompt::screen(
            frame.meta.frontmost.as_ref(),
            controls,
            size,
            Points::Pixels,
            Observation::default(),
        );
        Seen {
            screen: Screen {
                frame: frame.meta.frame_id,
                picture: frame.jpeg.clone(),
                size,
                controls: controls.numbered.into(),
                window: frame.meta.frontmost.clone(),
                pointer: frame.meta.pointer,
                text: text.into(),
            },
            picture: self.world.picture,
            truncated: controls.truncated,
            near: controls.near,
            basis: Basis {
                numbers: self.world.numbers.now(),
                ..Basis::of(frame)
            },
            before: self.app_before(),
        }
    }

    /// For what agent `i` asks for now, the newest screen is the one it looks at, and the others are older.
    pub(in crate::session) fn older_than_now(&self, i: usize) {
        if let Some(older) = self.replaced.older() {
            lock(older).of[i].1 = self.world.picture;
        }
    }

    /// The steps of agent `i` are meant for this screen from now on, unless it says otherwise.
    fn is_on(&mut self, i: usize, seen: Seen) -> Screen {
        if let Some(older) = self.replaced.older() {
            lock(older).of[i].1 = seen.picture;
        }
        let screen = seen.screen.clone();
        self.agents[i].mind.thought.on = Some(seen);
        screen
    }

    /// The screen that agent `i` looked at in this round, for the steps after its look.
    pub(in crate::session) fn looked_at(&self, i: usize, frame: FrameId) -> Option<Basis> {
        let looks = &self.agents[i].mind.thought.looks;
        looks.iter().rev().find(|look| look.id == frame).cloned()
    }

    /// Where none is under way, since the user turned Live on.
    pub(in crate::session) fn since_the_task_began(&self) -> Duration {
        let task = self.task.as_ref();
        let task = task.filter(|task| task.state != TaskState::Ended || !self.live_mode.is_on());
        let began = task.map(|task| task.began);
        let began = began.or(self.live_mode.began());
        began.map_or(Duration::ZERO, |began| Instant::now() - began)
    }

    // ---- its steps ----

    /// Agent `i` gave `line`, and `cmds` came of it.
    pub(in crate::session) fn has_stepped(&mut self, i: usize, cmds: &[Cmd], line: &Line) {
        let at = self.since_the_task_began();
        let way = (line.by.as_deref()).and_then(|by| self.way_of(by));
        let thought = &mut self.agents[i].mind.thought;
        let on = thought.on.as_ref().expect("its round began with a screen");
        let image = on.screen.size;
        let steps = cmds.iter().map(|cmd| Kept {
            line: match way {
                Some(way) => respaced(&cmd.line, &all(way, image), &all(Points::Pixels, image)),
                None => cmd.line.clone(),
            },
            by: way.map(|way| (cmd.line.clone(), way)),
            prose: matches!(cmd.what, What::Prose),
            prepared: false,
            at,
            came: Came::Open(cmd.what.clone()),
            outcome: None,
        });
        let round = thought.rounds.last_mut().expect("it is in one");
        round.steps.extend(steps);
    }

    /// Agent `i` gave `line`, a long wait or what is to be done when that comes.
    pub(super) fn has_prepared(&mut self, i: usize, line: &Line) {
        let lines = line.text.lines().filter(|line| !line.trim().is_empty());
        let cmds: Vec<_> = lines
            .map(|line| Cmd {
                line: line.into(),
                what: What::Fine,
            })
            .collect();
        self.has_stepped(i, &cmds, line);
        let round = self.agents[i].mind.thought.rounds.last_mut();
        let steps = &mut round.expect("it is in one").steps;
        let first = steps.len() - cmds.len();
        for step in &mut steps[first..] {
            step.prepared = true;
            step.came = Came::Known(Known {
                ran: false,
                acted: false,
                changed: None,
                text: "prepared".into(),
                found: Vec::new(),
            });
        }
    }

    /// `cmds` came of what agent `i` had prepared.
    pub(in crate::session) fn has_come(&mut self, i: usize, cmds: &[Cmd]) {
        let rounds = &mut self.agents[i].mind.thought.rounds;
        for cmd in cmds {
            let steps = rounds.iter_mut().rev().flat_map(|one| &mut one.steps);
            let of = |step: &&mut Kept| step.prepared && step.written() == cmd.line;
            if let Some(step) = { steps }.find(of) {
                step.prepared = false;
                step.came = Came::Open(cmd.what.clone());
            }
        }
    }

    /// How the session's model of this name writes points.
    fn way_of(&self, model: &str) -> Option<Points> {
        Some(points(self.replaced.model(model)?.points()))
    }

    /// Keeps what came of a team's steps as soon as it is known: the session forgets.
    fn mind_the_steps(&mut self) {
        for i in 0..self.agents.len() {
            let open = |step: &Kept| matches!(step.came, Came::Open(_));
            let rounds = &self.agents[i].mind.thought.rounds;
            let known: Vec<(usize, usize, Known)> = (rounds.iter().enumerate())
                .flat_map(|(k, one)| one.steps.iter().enumerate().map(move |(n, s)| (k, n, s)))
                .filter(|(.., step)| open(step))
                .filter_map(|(k, n, step)| match &step.came {
                    Came::Open(what) if self.is_known(what) => Some((k, n, self.came(what))),
                    _ => None,
                })
                .collect();
            for (k, n, known) in known {
                let step = &mut self.agents[i].mind.thought.rounds[k].steps[n];
                step.came = Came::Known(known);
            }
        }
    }

    fn is_known(&self, what: &What) -> bool {
        match what {
            What::Action(id) => self.world.actions.get(id).is_none_or(Track::known),
            What::Look(look) => self.look_is_over(*look),
            What::Fine | What::Listed(_) | What::Bad(_) | What::Prose => true,
        }
    }

    /// What came of a step, as far as it is known.
    pub(in crate::session) fn came(&self, what: &What) -> Known {
        let mut acted = false;
        let (ran, changed) = match what {
            What::Action(id) => match self.world.actions.get(id) {
                Some(track) => {
                    acted = track.has_run() && !matches!(track.action, Action::Wait { .. });
                    (track.has_run(), track.has_changed())
                }
                None => (false, None),
            },
            What::Look(look) => (self.look_showed(*look), None),
            What::Fine | What::Listed(_) => (true, None),
            What::Bad(_) | What::Prose => (false, None),
        };
        Known {
            ran,
            acted,
            changed,
            text: self.config.told(self.came_of_it(what)),
            found: match what {
                What::Look(look) => self.look_found(*look),
                _ => Vec::new(),
            },
        }
    }

    /// Every step of agent `i` in the task under way. A sentence a model wrote is none.
    fn steps_of(&self, i: usize) -> Vec<Stepped> {
        let mind = &self.agents[i].mind;
        let waits = mind.waiting.as_ref().map(|waiting| waiting.line.as_str());
        let rounds = mind.thought.rounds.iter().zip(1..);
        let steps = rounds.flat_map(|(one, n)| one.steps.iter().map(move |step| (n, step)));
        let steps = steps.filter(|(_, step)| !step.prose).map(|(round, step)| {
            let known = match &step.came {
                Came::Open(what) => self.came(what),
                Came::Known(known) => known.clone(),
            };
            let Known {
                ran, changed, text, ..
            } = known;
            let text = match (&step.outcome, waits) {
                (Some(outcome), _) => outcome.clone(),
                (None, Some(line)) if line == step.written() => "no result yet".into(),
                (None, _) => text,
            };
            Stepped {
                round,
                line: step.line.clone(),
                ran,
                changed,
                text,
                at: step.at,
            }
        });
        steps.collect()
    }

    // ---- what it asks for ----

    /// The team of agent `i` asks for a fact: answered with what follows from what has just come in.
    pub(super) fn on_fact(&mut self, i: usize, fact: Fact) {
        self.facts.waits.push((i, Wait::Fact(fact)));
    }

    /// Answers what teams asked for, as far as it is known now.
    pub(in crate::session) fn mind_the_facts(&mut self) {
        if self
            .agents
            .iter()
            .any(|agent| agent.mind.thought.on.is_some())
        {
            self.mind_the_steps();
        }
        for (i, wait) in std::mem::take(&mut self.facts.waits) {
            if wait.is_wanted()
                && let Some(wait) = self.answers(i, wait)
            {
                self.facts.waits.push((i, wait));
            }
        }
    }

    /// Gives back what has to wait.
    fn answers(&mut self, i: usize, wait: Wait) -> Option<Wait> {
        // Nobody is left to answer to when it is dropped meanwhile.
        match wait {
            // A screen that is hidden from the models is shown to no team.
            Wait::Fact(Fact::Look(_) | Fact::Newest(_) | Fact::Changed(_))
                if self.screen_hidden() =>
            {
                return Some(wait);
            }
            Wait::Fact(Fact::Newest(answer)) => {
                let _ = answer.send(self.seen().screen);
            }
            Wait::Fact(Fact::Look(answer)) => {
                let _ = answer.send(self.looks_at(i));
            }
            Wait::Fact(Fact::Changed(answer)) => {
                let on = self.agents[i].mind.thought.on.as_ref();
                if on.is_some_and(|on| on.picture == self.world.picture) {
                    return Some(Wait::Fact(Fact::Changed(answer)));
                }
                let _ = answer.send(self.looks_at(i));
            }
            Wait::Fact(Fact::Steps(answer)) => {
                let _ = answer.send(self.steps_of(i));
            }
            Wait::Fact(Fact::Settled(answer)) => {
                if self.agents[i].mind.thought.open().next().is_some() {
                    return Some(Wait::Fact(Fact::Settled(answer)));
                }
                let _ = answer.send(self.steps_of(i));
            }
            Wait::Fact(Fact::Zoom(part, answer)) => match self.zooms_for_a_team(part) {
                Ok(number) => return Some(Wait::Zoom(number, answer)),
                Err(why) => {
                    let _ = answer.send(Err(Refused(why)));
                }
            },
            Wait::Zoom(number, answer) => {
                let of = zoom::For::Team(number);
                if self.zooms.waiting(&of) {
                    return Some(Wait::Zoom(number, answer));
                }
                // None is left of it once the task is over.
                if let Some(got) = self.zooms.take(&of).pop().and_then(|asked| asked.got) {
                    let _ = answer.send(got.map(|close_up| close_up.jpeg).map_err(Refused));
                }
            }
            Wait::Fact(Fact::Means(line, answer)) => {
                let _ = answer.send(self.means(i, &line));
            }
            Wait::Fact(Fact::AskedAs(model, changed, answer)) => {
                self.memories_still();
                let _ = answer.send(self.asked_as(i, &model, &changed));
            }
            Wait::Fact(Fact::PolicySaid(answer)) => {
                if !self.policy_has_news(i) {
                    return Some(Wait::Fact(Fact::PolicySaid(answer)));
                }
                let _ = answer.send(());
            }
            Wait::Fact(Fact::PolicyDue(answer)) => {
                if !self.policy_is_due(i) {
                    return Some(Wait::Fact(Fact::PolicyDue(answer)));
                }
                let _ = answer.send(());
            }
            Wait::Fact(Fact::PolicyRecorded(answer)) => {
                let _ = answer.send(self.policy_recorded(i));
            }
            Wait::Fact(Fact::PolicyWriting(answer)) => {
                let _ = answer.send(self.policy_writing(i, true));
            }
            Wait::Fact(Fact::Tools(answer)) => {
                let _ = answer.send(self.tools_told());
            }
            Wait::Fact(Fact::Tool(name, answer)) => {
                let _ = answer.send(self.tool_source(i, &name));
            }
            Wait::Fact(Fact::KeptPolicies(answer)) => {
                let _ = answer.send(self.kept_policies(i));
            }
        }
        None
    }

    fn looks_at(&mut self, i: usize) -> Screen {
        let seen = self.seen();
        let looks = &mut self.agents[i].mind.thought.looks;
        looks.push_back(seen.basis.clone());
        if looks.len() > LOOKS {
            looks.pop_front();
        }
        self.is_on(i, seen)
    }

    /// Asks the shell for a close-up of `part` of the newest frame, and says by which number.
    fn zooms_for_a_team(&mut self, part: Rect) -> Result<u64, String> {
        let frame = self.world.frame.as_ref().expect("it looked at one");
        let geometry = frame.meta.geometry;
        let [width, height] = geometry.image.map(f64::from);
        let side = |at: f64, long: f64, most: f64| {
            let begin = at.clamp(0.0, most);
            (begin, (at + long).clamp(begin, most) - begin)
        };
        let ((x, w), (y, h)) = (side(part.x, part.w, width), side(part.y, part.h, height));
        if w <= 0.0 || h <= 0.0 {
            return Err(format!(
                "nothing of that part is on the screen, which is {width} wide and {height} high"
            ));
        }
        self.facts.zooms += 1;
        let of = zoom::For::Team(self.facts.zooms);
        let rect = Rect { x, y, w, h };
        self.zoom(of, 1, "zoom", rect, geometry, Points::Pixels)?;
        Ok(self.facts.zooms)
    }

    // ---- what a line says ----

    /// What `line` comes to on the screen agent `i`'s steps are meant for, as the session reads it
    /// without asking anybody.
    fn means(&self, i: usize, line: &Line) -> Option<Means> {
        let on = self.agents[i].mind.thought.on.as_ref()?;
        let way = match &line.by {
            Some(by) => self.way_of(by)?,
            None => Points::Pixels,
        };
        let table = Elements {
            items: (on.screen.controls.iter())
                .map(|one| one.element.clone())
                .collect(),
            truncated: on.truncated,
        };
        let named = |number: u32| on.screen.controls.iter().find(|one| one.number == number);
        let of_control = |one: &Numbered| (one.number, one.element.name.clone());
        if let Some(number) = types_into(&line.text) {
            let control = named(number);
            return Some(Means {
                kind: "type".into(),
                point: control.map(|one| locate::centre(&one.element.rect)),
                control: control.map(of_control),
            });
        }
        let command = parse(&line.text, &all(way, on.screen.size)).ok()??;
        let (action, want) = match command {
            Command::Act(action) => {
                let want = Want::of(&line.text, &action, &self.config.control_words);
                (action, want)
            }
            Command::Numbered { target, act } => {
                let control = named(target.number).map(|one| Meant {
                    element: one.element.clone(),
                    renamed: false,
                    gone: false,
                });
                let want = Want::numbered(target.number, target.name.as_deref(), control);
                (act.at(want.at), Some(want))
            }
            _ => return None,
        };
        let kind = action.kind().to_string();
        let own = locate::point(&action);
        // What a team points at itself is where it lands; a model's point is where the control is
        // that it names.
        let found = want.map(|want| match (&line.by, want.is_numbered()) {
            (None, false) => Err(false),
            (_, numbered) => match Locating::start(want, None, Some(&table), Can::NOTHING).1 {
                Next::Done(Ok(found)) => Ok(found),
                _ => Err(numbered),
            },
        });
        let (point, control) = match found {
            Some(Ok(found)) => (Some(found.at), found.control),
            // A number that stands for nothing here, or for another control.
            Some(Err(true)) => (None, None),
            Some(Err(false)) | None => {
                let control = own.and_then(|at| locate::control_at(at, Some(&table)));
                (own, control.cloned())
            }
        };
        let control = control.and_then(|control| {
            let mut there = on.screen.controls.iter();
            there.find(|one| one.element == control).map(of_control)
        });
        Some(Means {
            kind,
            point,
            control,
        })
    }

    // ---- what a model would be asked ----

    /// What agent `i` would be asked in this round if it had the model `name`, on the screen its
    /// steps are meant for.
    fn asked_as(&self, i: usize, name: &str, changed: &Changed) -> Result<AskedAs, NoAnswer> {
        let model = (self.replaced.model(name)).ok_or_else(|| NoAnswer::NoModel(name.into()))?;
        let way = points(model.points());
        let observation = model.observation().unwrap_or_default();
        let agent = &self.agents[i];
        let thought = &agent.mind.thought;
        let task = self.task.as_ref().expect("a round is of a task");
        let seen = thought.on.as_ref().expect("its round began with a screen");
        let acting = self.acts_now(i);

        // What the user said before this round goes with the task, and what they said since is new.
        let before = thought.rounds.iter().rev().nth(1);
        let said = match &changed.said {
            Some(said) => said,
            None => &task.user[..before.map_or(0, |one| one.heard)],
        };
        // What others have just told it stands with the last of its replies: with the task, where
        // that may be left out.
        let told = match (thought.rounds.last(), changed.anew()) {
            (Some(now), true) => prompt::sticky(&Sticky {
                results: &[],
                cut: None,
                prose: 0,
                notes: &now.notes,
                inbox: &now.inbox,
                user: &[],
            }),
            _ => String::new(),
        };
        let mut lead = match &changed.goal {
            // In the place of the part it was given too.
            Some(goal) => self.lead(goal, said, &told, ""),
            None => self.lead(&task.text, said, &told, &self.part_text(i)),
        };
        if let Some(numbers) = &changed.memories {
            lead = self.with_memories(&lead, numbers);
        }
        let told: Vec<usize> = thought.replies().collect();
        let whole = (changed.whole)
            .unwrap_or_else(|| replies::whole(told.len(), self.config.history_replies));
        let (gone, _) = told.split_at(told.len().saturating_sub(whole));
        let older = match changed.steps {
            None => self.older(i, way, gone),
            Some(_) => String::new(),
        };
        let mut past = self.past(
            i,
            way,
            observation,
            changed,
            gone.last().map_or(0, |k| k + 1),
        );
        let mut list = self.list_text(acting, false, true);
        if acting {
            list.push_str(&self.jobs_text());
        }
        if observation == Observation::Screenshot {
            shown::without_finds(&mut past, &mut lead);
        }

        let others = self.others(i);
        let others: Vec<(&str, bool)> = (others.iter())
            .map(|(name, may_act)| (name.as_str(), *may_act))
            .collect();
        let more = self.told_of_the_session(i, acting);
        let now = Instant::now();
        let on = On {
            picture: seen.picture,
            image: seen.screen.size,
            age_ms: seen.basis.age_ms(now),
            frontmost: seen.screen.window.as_ref(),
            controls: seen.controls(),
            pointer: seen.screen.pointer,
        };
        let beside = Beside {
            sheet: thought.beside.sheet.as_ref(),
            began: thought.beside.began.as_ref(),
            showed: thought.beside.showed.told_in(way),
            holder: self.holder_told(i, acting),
            local: self.clock.local(),
        };
        let picture = (observation != Observation::A11yTree)
            .then(|| self.shown_on(&seen.screen.picture, seen.controls(), observation));
        let notes = changed.notes.as_ref().unwrap_or(&task.remembered);
        let before = (seen.before.as_ref()).filter(|_| picture.is_some());
        Ok(AskedAs {
            system: self.instructions(i, acting, &others, observation, &more)
                + &crate::session::request::pieces::of_its_own(&**model),
            task: lead,
            older,
            past,
            notes: prompt::remembered(notes),
            before: before.map(|before| Turn {
                role: Role::User,
                parts: vec![
                    Part::Text(before.words(now)),
                    Part::Jpeg(before.jpeg().clone()),
                ],
            }),
            now: Turn {
                role: Role::User,
                parts: self.screen_parts(list, &on, &beside, way, observation, picture),
            },
            max_output_tokens: agent.reply_tokens(),
        })
    }

    /// A line for each of these rounds of agent `i`, for a model that writes points this `way`.
    fn older(&self, i: usize, way: Points, rounds: &[usize]) -> String {
        let thought = &self.agents[i].mind.thought;
        let mut older = replies::InLines::default();
        for k in rounds {
            let steps = thought.rounds[*k].steps.iter().map(|step| {
                let known = match &step.came {
                    Came::Open(what) => self.came(what),
                    Came::Known(known) => known.clone(),
                };
                (thought.written(step, way), known)
            });
            older.add(self.line_of(steps));
        }
        older.told()
    }

    /// The replies from round `from` on for a model that writes points this `way`, each with what
    /// was told before it, and last what is new.
    fn past(
        &self,
        i: usize,
        way: Points,
        observation: Observation,
        changed: &Changed,
        from: usize,
    ) -> Vec<Turn> {
        let thought = &self.agents[i].mind.thought;
        let image = thought.image();
        let written = |step: &Kept| thought.written(step, way);
        let places = (observation != Observation::Som).then_some(way);
        let came = |step: &Kept| match &step.came {
            Came::Open(what) => self.came(what).text,
            Came::Known(known) if known.found.is_empty() => known.text.clone(),
            Came::Known(known) => find::told(&known.found, image, places),
        };
        let user = &self.task.as_ref().expect("a round is of a task").user;
        let heard = |k: Option<usize>| k.map_or(0, |k| thought.rounds[k].heard);
        let last = thought.rounds.len().saturating_sub(1);
        let with_the_task = |k: usize| k == last && changed.anew();
        let mut told: Vec<Reply<'_>> = Vec::new();
        match &changed.steps {
            None => {
                // What came of the last one that is no longer told is told still.
                for k in from.saturating_sub(1)..thought.rounds.len() {
                    let one = &thought.rounds[k];
                    let steps = one.steps.iter();
                    told.push(Reply {
                        notes: if with_the_task(k) { &[] } else { &one.notes },
                        inbox: if with_the_task(k) { &[] } else { &one.inbox },
                        user: match changed.said {
                            Some(_) => &[],
                            None => &user[heard(k.checked_sub(1))..one.heard],
                        },
                        lines: (steps.clone().filter(|step| !step.prose))
                            .map(|step| ResultLine {
                                line: written(step),
                                outcome: came(step),
                            })
                            .collect(),
                        prose: steps.filter(|step| step.prose).count(),
                        cut: one.cut.as_deref(),
                        told: k >= from,
                    });
                }
            }
            Some(steps) => {
                for alike in steps.chunk_by(|a, b| a.round == b.round) {
                    let kept = alike[0].round.checked_sub(1).map(|k| k as usize);
                    let kept = kept.and_then(|k| thought.rounds.get(k));
                    let kept: Vec<&Kept> = kept.iter().flat_map(|one| &one.steps).collect();
                    let lines = alike.iter().map(|step| {
                        // One of its own is told as the model wrote it.
                        let own = kept.iter().find(|kept| kept.line == step.line);
                        let (from, to) = (all(Points::Pixels, image), all(way, image));
                        ResultLine {
                            line: own.map_or_else(
                                || respaced(&step.line, &from, &to),
                                |own| written(own),
                            ),
                            outcome: step.text.clone(),
                        }
                    });
                    told.push(Reply {
                        lines: lines.collect(),
                        told: true,
                        ..Reply::default()
                    });
                }
                if let Some(now) = thought.rounds.last() {
                    told.push(Reply {
                        user: match changed.said {
                            Some(_) => &[],
                            None => &user[heard(last.checked_sub(1))..now.heard],
                        },
                        told: true,
                        ..Reply::default()
                    });
                }
            }
        }
        turns(&told)
    }
}

impl Changed {
    /// Whether what is new is not told with the last of the session's replies: they are others, or
    /// may be left out.
    fn anew(&self) -> bool {
        self.said.is_some() || self.steps.is_some()
    }
}

/// One round for a model: what it was told with it, and what it said.
#[derive(Default)]
struct Reply<'a> {
    notes: &'a [String],
    inbox: &'a [(String, String)],
    user: &'a [String],
    /// Its commands, each with what came of it.
    lines: Vec<ResultLine>,
    /// How many of its lines were no commands.
    prose: usize,
    cut: Option<&'a str>,
    /// The reply itself is told, and not only what came of it.
    told: bool,
}

/// These as the turns before the one with the screen, as an agent with a model is told them.
fn turns(replies: &[Reply<'_>]) -> Vec<Turn> {
    let mut turns = Vec::new();
    let mut turn = |role, text| {
        let parts = vec![Part::Text(text)];
        turns.push(Turn { role, parts });
    };
    let sticky = |before: Option<&Reply<'_>>, now: Option<&Reply<'_>>| {
        prompt::sticky(&Sticky {
            results: before.map_or(&[], |reply| &reply.lines),
            cut: before.and_then(|reply| reply.cut),
            prose: before.map_or(0, |reply| reply.prose),
            notes: now.map_or(&[], |reply| reply.notes),
            inbox: now.map_or(&[], |reply| reply.inbox),
            user: now.map_or(&[], |reply| reply.user),
        })
    };
    // What was told with a reply that had no command is told again.
    let (mut carry, mut before) = (String::new(), None);
    for reply in replies {
        if !reply.told {
            before = Some(reply);
            continue;
        }
        carry.push_str(&sticky(before, Some(reply)));
        if !reply.lines.is_empty() {
            let text = match std::mem::take(&mut carry) {
                text if text.is_empty() => "(a screenshot)".to_string(),
                text => text,
            };
            turn(Role::User, text);
            let lines: Vec<&str> = reply.lines.iter().map(|one| one.line.as_str()).collect();
            turn(Role::Assistant, lines.join("\n"));
        }
        before = Some(reply);
    }
    // The round under way has given steps already.
    if before.is_some_and(|reply| !reply.lines.is_empty()) {
        carry.push_str(&sticky(before, None));
    }
    if !carry.is_empty() {
        turn(Role::User, carry);
    }
    turns
}

/// All of a picture of this size, with points written this way.
fn all(points: Points, image: [u32; 2]) -> Space {
    Space {
        points,
        image,
        from: [0.0; 2],
    }
}

impl Track {
    /// Whether it was carried out, as far as it is known.
    pub(in crate::session) fn has_run(&self) -> bool {
        self.watched()
            || (self.fin.as_ref()).is_some_and(|fin| fin.status == ReceiptStatus::Applied)
    }

    /// Whether anything is different on the screen since; none while that is not known.
    pub(in crate::session) fn has_changed(&self) -> Option<bool> {
        match self.since() {
            Some(effect) => Some(effect.changed),
            None if self.watched() => None,
            None => (self.settled.as_ref()).map(|settled| settled.first_change_us.is_some()),
        }
    }
}
