//! A stronger model takes over while the fast one is stuck.

use std::collections::VecDeque;
use std::future::pending;
use std::time::Duration;

use ra_words::{Wording, say};
use tokio::time::Instant;

use crate::ability::AskConfig;
use crate::cx::BoxFuture;
use crate::member::{Cx, Did, Done, Events, Goal, Hold, Job, Member};
use crate::progress::{RequestKind, RightMoved};
use crate::prompt;
use crate::stronger::{AtWork, Work, changes_hands};

/// How many of the last commands of the one at work go with the question to [`Switch::judge`].
const COMMANDS: usize = 12;

/// `fast` does the work until it is stuck, by any one of the signs below. Then `strong` goes on,
/// told why and what `fast` did last, until it has moved the task on; and back. Each of the two
/// may also say that the other is to go on: then that one keeps the work.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    pub fast: String,
    pub strong: String,
    /// So many actions in a row not run, for a reason that lies in the action. At least 1.
    pub refusals: u32,
    /// So many replies in a row that came to nothing ([`Did::Round`]). At least 1.
    pub still_replies: u32,
    /// So many seconds in which nothing it did changed the screen. Above 0.
    pub idle_s: f64,
    /// It asks the user what it asked before; they do not see it twice.
    pub ask_again: bool,
    /// It gives up.
    pub fail: bool,
    /// `strong` has moved the task on with so many replies that changed the screen. At least 1.
    pub back_after: u32,
    /// Who is asked, beside these signs, whether the one at work is getting on, and while `strong`
    /// is, whether it still has to be. A sure answer decides; without one the signs do.
    pub judge: Option<AskConfig>,
    /// The least time between two such questions, in seconds.
    pub judge_every_s: f64,
}

/// How the turn of one of the two ends.
enum Turn<'a> {
    /// With the work.
    Over(Done),
    Passes(Passes<'a>),
}

/// The other one is to go on.
struct Passes<'a> {
    why: RightMoved,
    detail: Wording,
    /// The last commands of the one before, when it was not told what became of them.
    lines: Vec<String>,
    /// Nobody is asked until the other one has the work.
    held: Option<Hold<'a>>,
}

fn passes<'a>(
    why: RightMoved,
    detail: impl Into<Wording>,
    lines: Vec<String>,
    held: Option<Hold<'a>>,
) -> Turn<'a> {
    Turn::Passes(Passes {
        why,
        detail: detail.into(),
        lines,
        held,
    })
}

impl Member for Switch {
    fn members(&self) -> Vec<String> {
        vec![self.fast.clone(), self.strong.clone()]
    }

    fn asks(&self) -> Vec<AskConfig> {
        self.judge.iter().cloned().collect()
    }

    fn begins(&self) -> Option<String> {
        Some(self.fast.clone())
    }

    fn acquainted(&self) -> bool {
        true
    }

    async fn run(&self, cx: &Cx, goal: Goal) -> Done {
        let goal = goal.kept_at().relieved();
        let mut judge = Judge::new(self, cx);
        let mut asked = Vec::new();
        let mut fast = cx.work(&self.fast, &goal);
        let mut did = fast.events();
        loop {
            judge.begins(AtWork::Usual);
            let turn = self.fast_acts(cx, &fast, &mut did, &mut asked, &mut judge);
            let stuck = match turn.await {
                Turn::Over(done) => return done,
                Turn::Passes(stuck) => stuck,
            };
            let keeps = stuck.why == RightMoved::Handover;
            let note = match keeps {
                true => String::new(),
                false => self.stands_in(cx, &stuck),
            };
            cx.because(stuck.why, &stuck.detail, note);
            let strong = cx.work(&self.strong, &goal);
            drop(stuck.held);

            judge.begins(AtWork::Stronger);
            let moved_on = match self.strong_acts(cx, &strong, keeps, &mut judge).await {
                Turn::Over(done) => return done,
                Turn::Passes(moved_on) => moved_on,
            };
            let note = match moved_on.why {
                RightMoved::Handover => String::new(),
                _ => self.goes_back(cx, &moved_on),
            };
            cx.because(moved_on.why, &moved_on.detail, note);
            if !fast.running() {
                fast = cx.work(&self.fast, &goal);
                did = fast.events();
            }
            strong.stop();
            drop(moved_on.held);
        }
    }
}

impl Switch {
    async fn fast_acts<'a>(
        &self,
        cx: &'a Cx,
        fast: &Job,
        did: &mut Events,
        asked: &mut Vec<String>,
        judge: &mut Judge<'a>,
    ) -> Turn<'a> {
        // A provider that wants to be left alone for longer would only keep the task waiting.
        let away = || cx.away(&self.strong) > cx.away(&self.fast);
        loop {
            let event = tokio::select! {
                biased;
                event = did.next() => event,
                says = judge.answered() => {
                    match says {
                        // Nothing is lost with the reply under way but time.
                        Says::Passes(why) if !judge.acted && !away() => {
                            return passes(RightMoved::NoProgress, why, Vec::new(), None);
                        }
                        says => judge.said = Some(says),
                    }
                    continue;
                }
            };
            let Some(event) = event else {
                let done = fast.done().await;
                if done.ok || !self.fail || away() {
                    return Turn::Over(done);
                }
                let why = match done.text.as_str() {
                    "" => "it gave up".into(),
                    text => format!("it gave up: {text}"),
                };
                return passes(RightMoved::Failed, why, Vec::new(), None);
            };
            match event.did {
                Did::Sent(_) => judge.acted = true,
                Did::Waited => judge.said = None,
                Did::Round {
                    lines,
                    refused,
                    idle,
                    still,
                    ..
                } => {
                    judge.did(&lines);
                    if away() {
                        continue;
                    }
                    let sign = self.sign(refused, idle, still);
                    let (says, held) = judge.says(sign.is_some()).await;
                    match (says, sign) {
                        (Says::Passes(why), _) => {
                            return passes(RightMoved::NoProgress, why, lines, held);
                        }
                        (Says::Stays, _) => fast.count_anew(),
                        (Says::Unsure, Some((why, detail))) => {
                            return passes(why, detail, lines, held);
                        }
                        (Says::Unsure, None) => {}
                    }
                }
                Did::Asked(text) if self.ask_again && !away() => {
                    let question = key(&text);
                    if asked.contains(&question) {
                        let detail = say!("stuck.asked_again", asked = text);
                        return passes(RightMoved::AskedAgain, detail, Vec::new(), None);
                    }
                    asked.push(question);
                }
                Did::Stalled {
                    why,
                    what,
                    lines,
                    stuck: true,
                } if !away() => return passes(why, what, lines, None),
                Did::HandsOver(to) if to == self.strong => {
                    return passes(RightMoved::Handover, "", Vec::new(), None);
                }
                _ => {}
            }
        }
    }

    /// `strong` acts: until it has moved the task on, or as long as it likes when it `keeps` it.
    async fn strong_acts<'a>(
        &self,
        cx: &'a Cx,
        strong: &Job,
        keeps: bool,
        judge: &mut Judge<'a>,
    ) -> Turn<'a> {
        let away = || cx.away(&self.fast) > cx.away(&self.strong);
        let mut did = strong.events();
        let mut moved = 0;
        loop {
            let event = tokio::select! {
                biased;
                event = did.next() => event,
                says = judge.answered() => {
                    match says {
                        Says::Passes(why) if !judge.acted && !away() => {
                            return passes(RightMoved::Progressed, why, Vec::new(), None);
                        }
                        says => judge.said = Some(says),
                    }
                    continue;
                }
            };
            let Some(event) = event else {
                return Turn::Over(strong.done().await);
            };
            let (lines, changed) = match event.did {
                Did::HandsOver(to) if to == self.fast => {
                    return passes(RightMoved::Handover, "", Vec::new(), None);
                }
                _ if keeps => continue,
                Did::Sent(_) => {
                    judge.acted = true;
                    continue;
                }
                Did::Waited => {
                    judge.said = None;
                    continue;
                }
                Did::Stalled {
                    why, what, lines, ..
                } if cx.task().persistent && !away() => return passes(why, what, lines, None),
                Did::Round { lines, changed, .. } => {
                    judge.did(&lines);
                    (lines, changed)
                }
                _ => continue,
            };
            moved += u32::from(changed);
            if away() {
                continue;
            }
            let due = moved >= self.back_after;
            let (says, held) = judge.says(due).await;
            match says {
                Says::Passes(why) => return passes(RightMoved::Progressed, why, lines, held),
                Says::Stays => moved = 0,
                Says::Unsure if due => {
                    let did = "its actions changed the screen";
                    return passes(RightMoved::Progressed, did, lines, held);
                }
                Says::Unsure => {}
            }
        }
    }

    /// The sign that `fast` is stuck, if there is one.
    fn sign(&self, refused: u32, idle: u32, still: Duration) -> Option<(RightMoved, String)> {
        if refused >= self.refusals {
            let what = format!("{refused} of its actions in a row were not run");
            Some((RightMoved::Refused, what))
        } else if idle >= self.still_replies {
            let what = format!("{idle} of its replies in a row changed nothing on the screen");
            Some((RightMoved::NoChange, what))
        } else if still.as_secs_f64() >= self.idle_s {
            let what = format!("nothing it did changed the screen for {} s", self.idle_s);
            Some((RightMoved::NoProgress, what))
        } else {
            None
        }
    }

    /// What `strong` is told when it takes over.
    fn stands_in(&self, cx: &Cx, stuck: &Passes) -> String {
        let back = match (&self.judge, self.back_after) {
            (Some(_), _) => "the hard part is over".into(),
            (None, 1) => "your actions have changed the screen".into(),
            (None, n) => format!("{n} of your replies have changed the screen"),
        };
        let (fast, why) = (cx.name_of(&self.fast), prompt::sentence(&stuck.detail));
        format!(
            "`{fast}` was stuck: {why} You hold the right to act now; it goes back to `{fast}` \
             once {back}.{}",
            stuck.commands()
        )
    }

    /// What `fast` is told when it goes on.
    fn goes_back(&self, cx: &Cx, moved_on: &Passes) -> String {
        format!(
            "`{}` held the right to act while you were stuck, and {}.{}\nYou hold the right to act \
             again.",
            cx.name_of(&self.strong),
            moved_on.detail,
            moved_on.commands()
        )
    }
}

impl Passes<'_> {
    fn commands(&self) -> String {
        match self.lines.is_empty() {
            true => String::new(),
            false => format!(" Its last commands:\n  {}", self.lines.join("\n  ")),
        }
    }
}

/// A question as it is compared with the ones asked before: its words, lower case.
fn key(text: &str) -> String {
    let text = text.to_lowercase();
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// Asks [`Switch::judge`] beside the work, at most every so often. The one at work waits for the
/// answer only when the signs say that the other one is to go on.
struct Judge<'a> {
    /// Who is asked, if anybody is, and the least time between two questions.
    asks: Option<(AskConfig, Duration)>,
    cx: &'a Cx,
    by: AtWork,
    /// Its last commands since it got the right to act, each with what became of it.
    did: VecDeque<String>,
    /// It has sent an action since its last round.
    acted: bool,
    /// When a question was put last, and how much the user had said by then.
    asked: Option<(Instant, usize)>,
    open: Option<BoxFuture<Says>>,
    /// The last answer, until the next round is over.
    said: Option<Says>,
}

enum Says {
    Unsure,
    /// The one at work goes on.
    Stays,
    /// The other one is to, and why.
    Passes(String),
}

impl<'a> Judge<'a> {
    fn new(switch: &Switch, cx: &'a Cx) -> Self {
        let every = Duration::from_secs_f64(switch.judge_every_s);
        Self {
            asks: switch.judge.clone().map(|judge| (judge, every)),
            cx,
            by: AtWork::Usual,
            did: VecDeque::new(),
            acted: false,
            asked: None,
            open: None,
            said: None,
        }
    }

    /// What was asked about the one before is of no use to the one at work now.
    fn begins(&mut self, by: AtWork) {
        self.by = by;
        self.did.clear();
        self.acted = false;
        self.open = None;
        self.said = None;
    }

    /// A round of the one at work is over.
    fn did(&mut self, lines: &[String]) {
        self.acted = false;
        self.did.extend(lines.iter().cloned());
        let old = self.did.len().saturating_sub(COMMANDS);
        self.did.drain(..old);
    }

    /// Puts a question, unless nobody is to be asked, or not yet.
    fn puts_one(&mut self) -> bool {
        let Some((judge, every)) = &self.asks else {
            return false;
        };
        let early = self.asked.is_some_and(|(at, _)| at.elapsed() < *every);
        if early || self.did.is_empty() {
            return false;
        }
        self.asked = Some((Instant::now(), self.cx.task().user.len()));
        let did = self.did.iter().cloned().collect();
        let asked = asked(self.cx.clone(), judge.clone(), self.by, did);
        self.open = Some(Box::pin(asked));
        true
    }

    /// The answer to the question that is out. There is none once the user says more.
    async fn answered(&mut self) -> Says {
        let Some(open) = &mut self.open else {
            return pending().await;
        };
        let says = tokio::select! {
            biased;
            _ = self.cx.user_says() => None,
            says = open => Some(says),
        };
        self.open = None;
        let said = self.cx.task().user.len();
        match says.filter(|_| self.asked.is_some_and(|(_, then)| then == said)) {
            Some(says) => says,
            None => pending().await,
        }
    }

    /// What it says now that a round is over; `due` when the signs say that the other one is to
    /// go on. Then nobody is asked anything until what comes with the answer is dropped.
    async fn says(&mut self, due: bool) -> (Says, Option<Hold<'a>>) {
        match self.said.take() {
            Some(Says::Unsure) if !due => {}
            Some(Says::Stays) => {
                self.puts_one();
                return (Says::Stays, None);
            }
            Some(says) => return (says, None),
            None => {}
        }
        if self.open.is_none() && !self.puts_one() || !due {
            return (Says::Unsure, None);
        }
        let (cx, held) = (self.cx, self.cx.hold());
        let says = tokio::select! {
            biased;
            // It goes on with that.
            _ = cx.user_says() => Says::Stays,
            says = self.answered() => says,
        };
        self.open = None;
        (says, Some(held))
    }
}

/// Asks `judge` about the one at work, which did this last.
async fn asked(cx: Cx, judge: AskConfig, by: AtWork, did: Vec<String>) -> Says {
    let (picture, task) = (cx.screen().await.picture, cx.task());
    let work = Work {
        by,
        task: &task.text,
        user: &task.user,
        notes: &task.notes,
        did: &did,
    };
    let answers = cx.inquire_as(RequestKind::Check, &judge, work.inquiry(picture));
    let Ok(answer) = answers.await.map(|mut answers| answers.remove(0)) else {
        return Says::Unsure;
    };
    let what = match (changes_hands(&answer), by) {
        (None, _) => return Says::Unsure,
        (Some(false), _) => return Says::Stays,
        (Some(true), AtWork::Usual) => "a model that was asked says it is not getting on",
        (Some(true), AtWork::Stronger) => "a model that was asked says you can go on",
    };
    Says::Passes(match answer.why.trim_end_matches('.') {
        "" => what.into(),
        why => format!("{what}: {why}"),
    })
}
