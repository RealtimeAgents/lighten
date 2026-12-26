//! What a policy did, to be looked at again and tried over: for whoever writes it, the built-in writer and
//! teams alike ([`crate::cx::Cx::policy_recorded`]). A round is lost in a few frames, and why is seldom
//! plain from what somebody thought to show of it: here it is looked for, moment by moment, what the picture
//! shows beside what the policy held; and a change is run over those seconds before it goes in.
//!
//! All times are the policy's own (`env.now()`), in seconds.

use std::collections::HashMap;
use std::fmt::Write;

use bytes::Bytes;
use ra_policy::{Change, Over, Shot, around, brief, changed};
use ra_protocol::{Changed, Micros, ReceiptStatus, Rect};
use serde_json::{Value, json};

use crate::policies::{cut_to, roomy};
use crate::sheet::{Picture, sheet};

/// The most frames of a look, how many stand beside each other, and how wide each is.
const FRAMES: usize = 32;
const ACROSS: u32 = 4;
const WIDE: u32 = 340;
/// So many to a picture: a larger one would be made smaller by whoever looks at it.
const TILES: usize = 16;
/// Without a distance of its own a look has so many.
const FRAMES_USUALLY: f64 = 16.0;
/// What an action came to is known so long after it was decided on.
const AFTER_US: Micros = 1_500_000;
/// The most characters: of a state that is told whole, of what changed in one, and of all that was said.
const WHOLE: usize = 1200;
const PART: usize = 400;
const SAID: usize = 6000;
/// The most actions that are told, the last ones.
const DID: usize = 40;

/// A part of the recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub from_s: f64,
    pub to_s: f64,
    /// How far apart the frames are that are shown.
    pub every_s: Option<f64>,
    /// The part of the screen that is shown; without, where anything moved.
    pub part: Option<Rect>,
}

/// What there is to be seen, and in words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Looked {
    pub text: String,
    pub pictures: Vec<Bytes>,
    /// Code ran: false when it did not load, and for a look.
    pub ran: bool,
}

/// What is recorded of a policy; the clones are of the same recording.
#[derive(Clone)]
pub struct Recorded {
    pub(crate) over: Over,
    /// The rounds that are over by now: how many there were, and of the last ones what each scored, how
    /// long it ran and when it was over.
    pub(crate) rounds: (u64, Vec<Played>),
}

/// A round that is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Played {
    pub score: Option<f64>,
    pub ran_us: Micros,
    pub over_us: Micros,
}

impl std::fmt::Debug for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Recorded")
            .field(&self.over.reel.span())
            .finish()
    }
}

impl Recorded {
    /// A part of it: its frames side by side, and beside each what the policy held then and did.
    pub async fn look(&self, span: Span) -> Looked {
        self.apart(move |it| it.looks(span)).await
    }

    /// What `change` makes of a part of it, beside what the policy did then. Nothing of it is sent.
    pub async fn tries(&self, change: Change, span: Span) -> Looked {
        self.apart(move |it| it.runs(&change, span)).await
    }

    /// Beside the session, which goes on, and giving way to the policy that plays: on a slow computer this
    /// takes seconds. In a thread of its own, for one that gave way once may not be let forward again.
    async fn apart(&self, work: impl FnOnce(&Self) -> Looked + Send + 'static) -> Looked {
        let it = self.clone();
        let done = tokio::task::spawn_blocking(move || {
            let works = std::thread::spawn(move || {
                ra_policy::give_way();
                work(&it)
            });
            works.join().unwrap_or_default()
        });
        done.await.unwrap_or_default()
    }

    /// The policy's time of a moment on the engine's clock.
    pub fn at_s(&self, us: Micros) -> f64 {
        us.saturating_sub(self.over.started_us) as f64 / 1e6
    }

    /// What time it is for the policy, and the rounds that were over since there were `known` of them: one
    /// who looks at something of before does not see what goes wrong meanwhile.
    pub(crate) fn meanwhile(&self, known: u64) -> String {
        let (all, last) = &self.rounds;
        let now = self.over.reel.span().map_or(0.0, |(_, to)| self.at_s(to));
        let new = all.saturating_sub(known) as usize;
        if new == 0 {
            return format!("Meanwhile the policy plays on; it is {now:.2} now.\n");
        }
        let told: Vec<String> = (last[last.len().saturating_sub(new)..].iter())
            .map(|round| {
                let score = round
                    .score
                    .map_or("no score".into(), |score| score.to_string());
                format!("{score} in {:.0} s", round.ran_us as f64 / 1e6)
            })
            .collect();
        let which = match new {
            1 => format!("round {all} was over"),
            new => format!("rounds {} to {all} were over", all + 1 - new as u64),
        };
        let over = last.last().map_or(0.0, |round| self.at_s(round.over_us));
        format!(
            "Meanwhile {which}: {}; the last at {over:.2}. It is {now:.2} now.\n",
            told.join(", ")
        )
    }

    fn us(&self, at_s: f64) -> Micros {
        self.over.started_us + (at_s.max(0.0) * 1e6) as Micros
    }

    fn between(&self, span: Span) -> (Vec<Shot>, Micros) {
        let (from_us, to_us) = (self.us(span.from_s), self.us(span.to_s.max(span.from_s)));
        // What was decided at the end has landed after it.
        (self.over.reel.between(from_us, to_us + AFTER_US), to_us)
    }

    fn nothing(&self, span: Span) -> Looked {
        let there = self.over.reel.span().map(|(from, to)| {
            format!(
                " It goes from {:.2} to {:.2}.",
                self.at_s(from),
                self.at_s(to)
            )
        });
        Looked {
            text: format!(
                "Nothing is recorded from {:.2} to {:.2}.{}\n",
                span.from_s,
                span.to_s,
                there.unwrap_or_default()
            ),
            ..Looked::default()
        }
    }

    fn looks(&self, span: Span) -> Looked {
        let (shots, to_us) = self.between(span);
        let shown = frames(&shots, to_us, span.every_s);
        let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
            return self.nothing(span);
        };
        let landed = self.landed(&shots);
        let mut text = format!(
            "From {:.2} to {:.2}, {} frames, each with its time in the picture. Beside each: what the \
             policy held after its tick on it, first all of it and then what had changed, and what it did \
             from there to the next.\n",
            self.at_s(shots[*first].now_us),
            self.at_s(shots[*last].now_us),
            shown.len()
        );
        let mut before = None;
        for (nth, at) in shown.iter().enumerate() {
            let until = shown.get(nth + 1).copied();
            let until = until.unwrap_or_else(|| shots.partition_point(|it| it.now_us <= to_us));
            let part = &shots[*at..until.max(at + 1)];
            let did = part.iter().flat_map(|shot| &shot.did);
            let did = did.map(|(id, line)| match landed.get(id.as_str()) {
                Some(came) => format!("{line} ({came})"),
                None => format!("{line} (never landed)"),
            });
            let said = part.iter().filter_map(|shot| shot.said.as_deref());
            let did = [
                listed("did", did.collect()),
                listed("said", said.map(String::from).collect()),
                self.lost(part),
            ];
            let held = held(&mut before, &shots[*at].state);
            let _ = writeln!(
                text,
                "- {:.2}: {held}{}",
                self.at_s(shots[*at].now_us),
                did.concat()
            );
        }
        Looked {
            text,
            pictures: self.pictures(&shots, &shown, span.part),
            ran: false,
        }
    }

    fn runs(&self, change: &Change, span: Span) -> Looked {
        let (played, to_us) = self.between(span);
        let shown = frames(&played, to_us, span.every_s);
        if shown.is_empty() {
            return self.nothing(span);
        }
        let ran = match self.over.run(change, self.us(span.from_s), to_us) {
            Ok(ran) => ran,
            Err(why) => {
                return Looked {
                    text: format!("Your code did not run: {why}\n"),
                    ..Looked::default()
                };
            }
        };
        let mut text = format!(
            "Your code ran over {:.2} to {:.2}, from the state the policy held when that began. Nothing of \
             it was sent anywhere. A step took it {} ms, one in ten more than {}.\n",
            span.from_s, span.to_s, ran.took_ms.0, ran.took_ms.1
        );
        if let Some(why) = &ran.stopped {
            let _ = writeln!(text, "It did not come to the end: {why}.");
        }
        let lost = self.lost(&ran.shots);
        if !lost.is_empty() {
            let _ = writeln!(
                text,
                "Of its {} steps{}",
                ran.shots.len(),
                lost.trim_start_matches(';')
            );
        }
        if ran.unread > 0 {
            let _ = writeln!(
                text,
                "{} of its questions for text had no answer: only a place that the policy had read itself \
                 then, the same rectangle, can be read here.",
                ran.unread
            );
        }
        let landed = self.landed(&played);
        let yours: Vec<(Micros, String)> = acts(&ran.shots)
            .map(|(at, _, line)| (at, line.into()))
            .collect();
        let theirs: Vec<(Micros, String)> = (acts(&played))
            .filter(|(at, ..)| *at <= to_us)
            .map(|(at, id, line)| match landed.get(id) {
                Some(came) => (at, format!("{line} ({came})")),
                None => (at, format!("{line} (never landed)")),
            })
            .collect();
        text += &self.told("It would have done", &yours);
        text += &self.told("The policy that played did", &theirs);
        text += &self.differs(&ran.shots, &played);
        let said: Vec<(Micros, String)> = (ran.shots.iter())
            .filter_map(|shot| Some((shot.now_us, shot.said.clone()?)))
            .collect();
        if !said.is_empty() {
            let lines = said
                .iter()
                .map(|(at, said)| format!("- {:.2} {said}\n", self.at_s(*at)));
            text += &format!("It said:\n{}", last(lines.collect(), SAID));
        }
        // What it made of the frames that are shown.
        text += "What it held on the frames of the picture, first all of it and then what had changed:\n";
        let mut before = None;
        for at in &shown {
            let now_us = played[*at].now_us;
            if let Some(shot) = ran.shots.iter().find(|shot| shot.now_us >= now_us) {
                let held = held(&mut before, &shot.state);
                let _ = writeln!(text, "- {:.2}: {held}", self.at_s(now_us));
            }
        }
        Looked {
            text,
            pictures: self.pictures(&played, &shown, span.part),
            ran: true,
        }
    }

    /// What became of each action, by its id.
    fn landed(&self, shots: &[Shot]) -> HashMap<String, String> {
        let mut landed = HashMap::new();
        for receipt in shots.iter().flat_map(|shot| &shot.inputs) {
            let ra_policy::Input::Receipt(receipt) = receipt else {
                continue;
            };
            let word = |value: Value| value.as_str().unwrap_or_default().to_string();
            let came = match (receipt.times.inject_start_us, receipt.status) {
                (Some(at), _) => format!("landed {:.2}", self.at_s(at)),
                (None, ReceiptStatus::Queued) => continue,
                (None, status) => {
                    let why = [
                        receipt.reason.map(|reason| word(json!(reason))),
                        receipt.detail.clone(),
                    ];
                    let why: Vec<String> = why.into_iter().flatten().collect();
                    format!("{}: {}", word(json!(status)), why.join(", "))
                }
            };
            landed.insert(receipt.action_id.clone(), came);
        }
        landed
    }

    /// Where the ticks came to nothing, and why.
    fn lost(&self, shots: &[Shot]) -> String {
        let mut why: Vec<(&str, usize)> = Vec::new();
        for lost in shots.iter().filter_map(|shot| shot.lost.as_deref()) {
            match why.iter_mut().find(|(known, _)| *known == lost) {
                Some((_, times)) => *times += 1,
                None => why.push((lost, 1)),
            }
        }
        let why: Vec<String> = (why.into_iter().take(3))
            .map(|(why, times)| format!("{times} came to nothing: {why}"))
            .collect();
        match why.is_empty() {
            true => String::new(),
            false => format!("; {}", why.join("; ")),
        }
    }

    fn told(&self, who: &str, did: &[(Micros, String)]) -> String {
        if did.is_empty() {
            return format!("{who}: nothing.\n");
        }
        let left = did.len().saturating_sub(DID);
        let lines = did[left..]
            .iter()
            .map(|(at, line)| format!("- {:.2} {line}\n", self.at_s(*at)));
        let before = match left {
            0 => String::new(),
            left => format!(" (the last {DID}; {left} before these)"),
        };
        format!("{who}{before}:\n{}", lines.collect::<String>())
    }

    /// Where the code first does something else than the policy did.
    fn differs(&self, ran: &[Shot], played: &[Shot]) -> String {
        let lines = |shot: Option<&Shot>| -> Vec<String> {
            let did = shot.into_iter().flat_map(|shot| &shot.did);
            did.map(|(_, line)| line.clone()).collect()
        };
        let other = ran.iter().find_map(|shot| {
            let then = played.iter().find(|then| then.now_us == shot.now_us);
            let (yours, theirs) = (lines(Some(shot)), lines(then));
            (yours != theirs).then_some((shot.now_us, yours, theirs))
        });
        let Some((at, yours, theirs)) = other else {
            return "It does just what the policy did then, and when: with it these seconds would have gone \
                    the same way.\n"
                .into();
        };
        let words = |did: Vec<String>| match did.is_empty() {
            true => "nothing".into(),
            false => did.join(", "),
        };
        format!(
            "The first thing it does otherwise is at {:.2}: {}, where the policy did {}. From there on the \
             frames show what came of the policy's actions, not of yours.\n",
            self.at_s(at),
            words(yours),
            words(theirs)
        )
    }

    /// The frames `shown` side by side, cut to `part` or to where anything moved.
    fn pictures(&self, shots: &[Shot], shown: &[usize], part: Option<Rect>) -> Vec<Bytes> {
        let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
            return Vec::new();
        };
        let part = part.or_else(|| moved(&shots[*first..=*last]));
        let tiles: Vec<(Picture, String)> = (shown.iter())
            .filter_map(|at| {
                let (_, jpeg) = shots[*at].frame()?;
                let time = format!("{:.2}", self.at_s(shots[*at].now_us));
                Some((cut_to(jpeg, part)?, time))
            })
            .collect();
        let sheets = tiles.chunks(TILES);
        sheets
            .filter_map(|tiles| sheet(tiles, ACROSS, WIDE))
            .collect()
    }
}

fn listed(what: &str, all: Vec<String>) -> String {
    match all.is_empty() {
        true => String::new(),
        false => format!("; {what} {}", all.join(", ")),
    }
}

fn acts(shots: &[Shot]) -> impl Iterator<Item = (Micros, &str, &str)> {
    let each = |shot: &'_ Shot| shot.now_us;
    (shots.iter()).flat_map(move |shot| {
        (shot.did.iter()).map(move |(id, line)| (each(shot), id.as_str(), line.as_str()))
    })
}

/// The state after the one before it, which it becomes: what changed, or all of the first.
fn held<'a>(before: &mut Option<&'a Value>, state: &'a Value) -> String {
    match before.replace(state) {
        None => format!("held {}", cut(&brief(state).to_string(), WHOLE)),
        Some(before) => {
            let changed = changed(before, state);
            match changed
                .as_object()
                .is_some_and(|changed| changed.is_empty())
            {
                true => "the same".into(),
                false => cut(&brief(&changed).to_string(), PART),
            }
        }
    }
}

/// Which steps are shown: those with the frames nearest to the times wanted, up to `to_us`.
fn frames(shots: &[Shot], to_us: Micros, every_s: Option<f64>) -> Vec<usize> {
    let with: Vec<usize> = (shots.iter().enumerate())
        .filter(|(_, shot)| shot.now_us <= to_us && shot.frame().is_some())
        .map(|(at, _)| at)
        .collect();
    let (Some(first), Some(last)) = (with.first(), with.last()) else {
        return Vec::new();
    };
    let (from, to) = (shots[*first].now_us as f64, shots[*last].now_us as f64);
    let every = every_s.map_or((to - from) / (FRAMES_USUALLY - 1.0), |every| every * 1e6);
    let every = every.max((to - from) / (FRAMES - 1) as f64).max(1.0);
    let mut shown: Vec<usize> = Vec::new();
    let mut wanted = from;
    while wanted < to + every / 2.0 {
        let apart = |at: &usize| (shots[*at].now_us as f64 - wanted).abs();
        let near = with.iter().min_by(|a, b| apart(a).total_cmp(&apart(b)));
        shown.extend(near.filter(|at| shown.last() != Some(at)));
        wanted += every;
    }
    shown
}

/// Where anything moved from the first of these steps on; `None` when that is not known.
fn moved(shots: &[Shot]) -> Option<Rect> {
    let mut part: Option<Rect> = None;
    for (frame, _) in shots.iter().skip(1).filter_map(Shot::frame) {
        match &frame.changed {
            Changed::Rects { rects } => {
                part = rects.iter().copied().chain(part).reduce(around);
            }
            Changed::Everything {} => return None,
            Changed::Nothing {} => {}
        }
    }
    part.map(roomy)
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.into(),
    }
}

/// The last of `lines` that fit into so many characters, after how many there were.
fn last(lines: Vec<String>, most: usize) -> String {
    let mut long = 0;
    let fits = lines.iter().rev().take_while(|line| {
        long += line.len();
        long <= most
    });
    let left = lines.len() - fits.count();
    let told = lines[left..].concat();
    match left {
        0 => told,
        left => format!("- ({left} before these)\n{told}"),
    }
}
