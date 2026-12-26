//! What a member at work can ask of the session.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use ra_model::{Error, ErrorKind, Model};
use ra_protocol::{Changed, FrameId};
use ra_words::Wording;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at, timeout};

use super::job::{Job, Told};
use super::{Done, Goal, Inside, Query, Whom, Words};
use crate::ability::{self, Ability, Answer, Chat, Inquiry, Kind, Question, Said, Typed};
use crate::cx::{NoAnswer, Refused};
use crate::progress::{RequestKind, RightMoved};
use crate::prompt;
use crate::{Thresholds, ability::Words as InWords};

/// The longest text of [`Cx::write`]: a page, for a plan or a review.
const WRITTEN_TOKENS: u32 = 1000;

const OVER: &str = "the work it was for is over";

/// The session, for one member at work. Whatever is asked goes to the session's own loop; nothing
/// comes of it once the work is over.
#[derive(Clone)]
pub struct Cx {
    /// The work it is for.
    pub(crate) job: u64,
    /// What the session calls the member it is for.
    pub(crate) who: String,
    /// The names of the member's own code, where they are not the session's.
    pub(crate) inside: Option<Arc<Inside>>,
    pub(crate) shared: Arc<Shared>,
}

/// What all of a session's members have in common.
pub(crate) struct Shared {
    to: Box<dyn Fn(Ordered) + Send + Sync>,
    /// How many jobs and questions there were.
    numbers: AtomicU64,
    models: HashMap<String, Arc<dyn Model>>,
    /// What makes a yes, a no or neither of a decision model's answer.
    thresholds: Thresholds,
    screen: watch::Sender<Option<Shown>>,
    known: watch::Sender<Known>,
}

/// What the members know of the task under way beside the screen.
#[derive(Default)]
pub(crate) struct Known {
    pub(crate) task: Task,
    /// From when on each agent's model may be asked again.
    pub(crate) away: HashMap<String, Instant>,
}

/// The user's task as it stands ([`Cx::task`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Task {
    /// In the user's words.
    pub text: String,
    /// What they said since.
    pub user: Vec<String>,
    /// What the models at work remembered.
    pub notes: Vec<String>,
    /// It goes on until its goal is reached ([`crate::Config::persistent`]).
    pub persistent: bool,
}

/// The newest frame whose picture a model may be shown.
#[derive(Clone)]
struct Shown {
    screen: Screen,
    /// How many frames there were on which something had changed.
    changes: u64,
}

/// An order, with the work it is given in.
pub(crate) type Ordered = (u64, Order);

/// What a member asks for.
pub(crate) enum Order {
    Give {
        job: u64,
        to: String,
        goal: Goal,
        with: With,
        told: Arc<Told>,
    },
    Tell {
        job: u64,
        words: Words,
    },
    PassOn(Words),
    Stop(u64),
    /// The member is to look at the screen now.
    Look(u64),
    /// The member's rounds are counted anew.
    CountAnew(u64),
    GiveHand {
        member: String,
        answer: oneshot::Sender<Result<(), Refused>>,
    },
    Because(Because),
    /// Nobody who works for the member is asked before the [`Order::HoldOver`] for this.
    Hold,
    HoldOver,
    Ask {
        /// The number of the question.
        question: u64,
        ability: Arc<dyn Ability>,
        inquiry: Inquiry,
        /// The frame it is about.
        frame: Option<FrameId>,
        /// What the user is shown it as.
        kind: RequestKind,
        answer: oneshot::Sender<Result<Vec<Answer>, NoAnswer>>,
    },
    /// Nobody waits for the answer to this question any more.
    Unwanted(u64),
    AskUser {
        text: String,
        answer: oneshot::Sender<String>,
    },
    Say(String),
    Report(String),
    /// The member has had what it was told last, and what it did at once is in the orders before
    /// this.
    Heard,
    /// It has not had what came to it before a [`Order::Heard`] of its own.
    Hears,
    /// Its code failed, as the text tells the user; answered when the task goes on.
    Pause {
        text: String,
        answer: oneshot::Sender<()>,
    },
    /// The work is over.
    Over(Done),
}

/// What goes with some work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum With {
    /// The right to act ([`Cx::work`]).
    RightToAct,
    /// Nothing ([`Cx::start`]).
    Nothing,
    /// Nor is there anything to finish: it looks on ([`Cx::beside`]).
    Looks,
}

/// Why the right to act goes elsewhere ([`Cx::because`]).
pub(crate) struct Because {
    pub(crate) why: RightMoved,
    pub(crate) detail: Wording,
    pub(crate) note: String,
}

impl Shared {
    pub(crate) fn new(
        to: impl Fn(Ordered) + Send + Sync + 'static,
        models: HashMap<String, Arc<dyn Model>>,
        thresholds: Thresholds,
    ) -> Self {
        Self {
            to: Box::new(to),
            numbers: AtomicU64::new(0),
            models,
            thresholds,
            screen: watch::Sender::new(None),
            known: watch::Sender::default(),
        }
    }

    pub(crate) fn knows(&self, change: impl FnOnce(&mut Known)) {
        self.known.send_modify(change);
    }

    pub(crate) fn order(&self, job: u64, order: Order) {
        (self.to)((job, order));
    }

    /// The number of another job or question.
    pub(crate) fn next(&self) -> u64 {
        self.numbers.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A frame came whose picture a model may be shown.
    pub(crate) fn show(&self, screen: Screen) {
        self.screen.send_modify(|shown| {
            let before = shown.as_ref().map_or(0, |shown| shown.changes);
            let changes = before + u64::from(!matches!(screen.changed, Changed::Nothing {}));
            *shown = Some(Shown { screen, changes });
        });
    }
}

/// The screen as a frame showed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub frame: FrameId,
    /// A JPEG.
    pub picture: Bytes,
    /// What had changed since the frame before.
    pub changed: Changed,
}

impl Cx {
    /// The member it is for.
    pub fn who(&self) -> &str {
        match &self.inside {
            Some(inside) => inside.within(&self.who),
            None => &self.who,
        }
    }

    /// What the models know `member` as, for words to one about another: in a team that does a part
    /// of the work in another its code has a shorter name for it.
    pub fn name_of(&self, member: &str) -> String {
        match &self.inside {
            Some(inside) => inside.outside(member),
            None => member.into(),
        }
    }

    // ---- work for others ----

    /// Gives `member` work, and the right to act with it, which goes back once the work is over. A team
    /// has the right to act for those it gives work to in turn; a member that may not act leaves it where
    /// it is. A member does one thing at a time: given more it refuses, and the job is over at
    /// once.
    pub fn work(&self, member: &str, goal: impl Into<Goal>) -> Job {
        self.give(member, goal.into(), With::RightToAct)
    }

    /// Gives `member` work without the right to act: several may so look and think at once. None of
    /// their actions is carried out before [`Cx::let_act`].
    pub fn start(&self, member: &str, goal: impl Into<Goal>) -> Job {
        self.give(member, goal.into(), With::Nothing)
    }

    /// Has `member`, an agent, look on while others do the work `goal`. It looks at the screen when
    /// it is told to ([`Job::look`]) and at no other time, hears what they did since, and may write
    /// them a note or show the user something. It has nothing to finish: this ends with the
    /// work it was given for, or when it is stopped.
    pub fn beside(&self, member: &str, goal: impl Into<Goal>) -> Job {
        self.give(member, goal.into(), With::Looks)
    }

    fn give(&self, member: &str, goal: Goal, with: With) -> Job {
        let job = self.shared.next();
        let told = Arc::new(Told::new());
        let order = Order::Give {
            job,
            to: self.name_of(member),
            goal,
            with,
            told: told.clone(),
        };
        self.shared.order(self.job, order);
        Job {
            id: job,
            of: self.job,
            by: self.who.clone(),
            who: member.into(),
            inside: self.inside.clone(),
            told,
            shared: self.shared.clone(),
        }
    }

    /// Gives the right to act to `member`, which has work from here. What the one that had it had ready
    /// is not carried out, and `member` looks at the newest screen.
    pub async fn let_act(&self, member: &str) -> Result<(), Refused> {
        let member = self.name_of(member);
        self.asks(|answer| Order::GiveHand { member, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// Why the right to act goes elsewhere the next time it does: the user is shown `why` and `detail`, and
    /// the one that gets it is told `note` before it looks, in place of what the session says by
    /// itself. Left out, the user is shown that this member decided it.
    pub fn because(&self, why: RightMoved, detail: impl Into<Wording>, note: impl Into<String>) {
        let (detail, note) = (detail.into(), note.into());
        let because = Because { why, detail, note };
        self.shared.order(self.job, Order::Because(because));
    }

    /// Nobody who works for this member is asked anything, and the right to act stays where it is, until
    /// what this returns is dropped: for a question whose answer decides who goes on. Called at
    /// once after an event ([`super::Events`]), it comes before the next request.
    pub fn hold(&self) -> Hold<'_> {
        self.shared.order(self.job, Order::Hold);
        Hold(self)
    }

    /// Passes `words` on to all that work for this member now.
    pub fn pass_on(&self, words: Words) {
        self.shared.order(self.job, Order::PassOn(words));
    }

    /// Tells the one that gave the work what it is about ([`super::Did::Reports`]).
    pub fn report(&self, text: impl Into<String>) {
        self.shared.order(self.job, Order::Report(text.into()));
    }

    // ---- the task ----

    /// The user's task as it stands.
    pub fn task(&self) -> Task {
        self.shared.known.borrow().task.clone()
    }

    /// Waits until the user says something more, whether they were asked or not.
    pub async fn user_says(&self) -> String {
        let mut known = self.shared.known.subscribe();
        let before = known.borrow().task.user.len();
        let said = known.wait_for(|known| known.task.user.len() > before).await;
        let said = said.ok().map(|known| known.task.user[before].clone());
        match said {
            Some(said) => said,
            // The session is over, and this is dropped with it.
            None => std::future::pending().await,
        }
    }

    /// For how long nobody can be asked for the agent `member`, as its provider last said. None for
    /// a member written in code.
    pub fn away(&self, member: &str) -> Duration {
        let member = self.name_of(member);
        let until = self.shared.known.borrow().away.get(&member).copied();
        until.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(Instant::now())
        })
    }

    // ---- the screen ----

    /// The newest frame, or the first when none has come yet.
    pub async fn screen(&self) -> Screen {
        let mut newest = self.shared.screen.subscribe();
        first(&mut newest).await
    }

    /// The screen each time something on it changes. One who looks seldom gets the newest alone.
    pub fn changes(&self) -> Screens {
        self.screens(None)
    }

    /// The screen each time `period`, more than none, has passed. The time a question or other work
    /// takes in between is not made up for.
    pub fn every(&self, period: Duration) -> Screens {
        let mut ticks = interval_at(Instant::now() + period, period);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        self.screens(Some(ticks))
    }

    fn screens(&self, ticks: Option<Interval>) -> Screens {
        let newest = self.shared.screen.subscribe();
        let seen = newest.borrow().as_ref().map_or(0, |shown| shown.changes);
        Screens {
            newest,
            seen,
            ticks,
        }
    }

    // ---- questions ----

    /// Asks `whom` about `screen`. The most it can cost is set aside of the budget first; dropping
    /// this breaks the request off.
    pub async fn ask(
        &self,
        whom: impl Into<Whom>,
        screen: &Screen,
        query: impl Into<Query>,
    ) -> Result<Answer, NoAnswer> {
        let inquiry = query.into().about(vec![screen.picture.clone()]);
        let frame = Some(screen.frame);
        let answers = self.inquires(whom.into(), inquiry, frame, RequestKind::Help);
        let answers = answers.await?;
        Ok(answers.into_iter().next().expect("one to each question"))
    }

    /// The same for several questions, or pictures, or one put in other words: an answer to
    /// each question.
    pub async fn inquire(
        &self,
        whom: impl Into<Whom>,
        inquiry: Inquiry,
    ) -> Result<Vec<Answer>, NoAnswer> {
        self.inquire_as(RequestKind::Help, whom, inquiry).await
    }

    /// The same, and the user is shown it as `kind`: as a check, say.
    pub async fn inquire_as(
        &self,
        kind: RequestKind,
        whom: impl Into<Whom>,
        inquiry: Inquiry,
    ) -> Result<Vec<Answer>, NoAnswer> {
        self.inquires(whom.into(), inquiry, None, kind).await
    }

    /// Has the session's model of this name write something: a plan, what is wrong with some
    /// work. A decision model writes nothing.
    pub async fn write(
        &self,
        model: &str,
        screens: &[Screen],
        text: impl Into<String>,
    ) -> Result<String, NoAnswer> {
        let inquiry = Inquiry {
            about: String::new(),
            pictures: screens.iter().map(|one| one.picture.clone()).collect(),
            questions: vec![Question {
                name: "text".into(),
                picture: 0,
                text: String::new(),
                kind: Kind::YesNo,
            }],
            words: InWords {
                system: prompt::WRITE.into(),
                text: text.into(),
                max_output_tokens: WRITTEN_TOKENS,
                read: Arc::new(|text, _| Answer::new(Said::Nothing, text.trim())),
            },
        };
        let frame = screens.last().map(|one| one.frame);
        let answers = self.inquires(self.chat(model)?, inquiry, frame, RequestKind::Help);
        let answers = answers.await?;
        Ok(answers.into_iter().next().expect("asked one").why)
    }

    /// The session's model of this name as one that can be asked, to count votes of, say.
    pub fn ability(&self, model: &str) -> Result<Arc<dyn Ability>, NoAnswer> {
        let (model, thresholds) = (self.model(model)?.clone(), self.shared.thresholds);
        Ok(Arc::new(Typed { model, thresholds }))
    }

    /// The same, asked in words whatever it is: with [`Inquiry::in_words`] there is nothing else.
    pub(crate) fn chat(&self, model: &str) -> Result<Whom, NoAnswer> {
        let ability: Arc<dyn Ability> = Arc::new(Chat::new(self.model(model)?.clone()));
        Ok(ability.into())
    }

    fn model(&self, name: &str) -> Result<&Arc<dyn Model>, NoAnswer> {
        let model = self.shared.models.get(name);
        model.ok_or_else(|| NoAnswer::NoModel(name.into()))
    }

    async fn inquires(
        &self,
        whom: Whom,
        inquiry: Inquiry,
        frame: Option<FrameId>,
        kind: RequestKind,
    ) -> Result<Vec<Answer>, NoAnswer> {
        let (ability, wait) = match whom {
            Whom::Model(name) => (self.ability(&name)?, None),
            Whom::Asked(asked) => {
                let ability = asked.ability(&self.shared.models);
                (ability.map_err(NoAnswer::NoModel)?, Some(asked.wait()))
            }
            Whom::Ability(ability) => (ability, None),
        };
        let answers = self.puts(ability, inquiry, frame, kind);
        match wait {
            None => answers.await,
            Some(wait) => (timeout(wait, answers).await)
                .unwrap_or_else(|_| Err(ability::NoAnswer::Late.into())),
        }
    }

    async fn puts(
        &self,
        ability: Arc<dyn Ability>,
        inquiry: Inquiry,
        frame: Option<FrameId>,
        kind: RequestKind,
    ) -> Result<Vec<Answer>, NoAnswer> {
        let question = self.shared.next();
        let mut open = Open {
            cx: self,
            question: Some(question),
        };
        let answers = self
            .asks(|answer| Order::Ask {
                question,
                ability,
                inquiry,
                frame,
                kind,
                answer,
            })
            .await;
        open.question = None;
        answers.unwrap_or(Err(NoAnswer::Over))
    }

    // ---- the user ----

    /// Shows the user a line.
    pub fn say(&self, text: impl Into<String>) {
        self.shared.order(self.job, Order::Say(text.into()));
    }

    /// Asks the user, and waits for what they say next. The others work on meanwhile. The words
    /// count as all they say does: every model at work hears them, and [`super::Member::told`] is
    /// called with them.
    pub async fn ask_user(&self, text: impl Into<String>) -> String {
        let text = text.into();
        let said = self.asks(|answer| Order::AskUser { text, answer }).await;
        match said {
            Some(said) => said,
            // The work is over, and this is dropped with it.
            None => std::future::pending().await,
        }
    }

    // ---- for one whose code runs elsewhere ----

    /// While this is held, nobody who works for the member is asked: until its code, in another
    /// process, say, has had what [`super::Member::told`] was called with or what
    /// [`super::Events::next`] gave last, and has said what it does about it. Taken there and
    /// then, before anything is waited for.
    pub fn hears(&self) -> Hears {
        self.shared.order(self.job, Order::Hears);
        Hears(self.clone())
    }

    /// The member's code failed, as `text` tells the user: the task is paused. This returns when
    /// they have said that it goes on.
    pub async fn pause(&self, text: impl Into<String>) {
        let text = text.into();
        self.asks(|answer| Order::Pause { text, answer }).await;
    }

    /// Puts an order and waits; `None` when the work it is from is over.
    async fn asks<T>(&self, order: impl FnOnce(oneshot::Sender<T>) -> Order) -> Option<T> {
        let (answer, answered) = oneshot::channel();
        self.shared.order(self.job, order(answer));
        answered.await.ok()
    }
}

/// Those who work for a member wait ([`Cx::hold`]).
pub struct Hold<'a>(&'a Cx);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.shared.order(self.0.job, Order::HoldOver);
    }
}

/// What came to a member has not reached its code ([`Cx::hears`]).
pub struct Hears(Cx);

impl Drop for Hears {
    fn drop(&mut self) {
        self.0.shared.order(self.0.job, Order::Heard);
    }
}

/// A question that is out: dropped before its answer came, it is broken off.
struct Open<'a> {
    cx: &'a Cx,
    question: Option<u64>,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        if let Some(question) = self.question {
            (self.cx.shared).order(self.cx.job, Order::Unwanted(question));
        }
    }
}

/// The screen, again and again ([`Cx::changes`], [`Cx::every`]).
pub struct Screens {
    newest: watch::Receiver<Option<Shown>>,
    /// The changes it has shown, as [`Shown::changes`] counts.
    seen: u64,
    /// Without it, at each change.
    ticks: Option<Interval>,
}

impl Screens {
    /// It may be waited for in a `select!`.
    pub async fn next(&mut self) -> Screen {
        if let Some(ticks) = &mut self.ticks {
            ticks.tick().await;
            return first(&mut self.newest).await;
        }
        let seen = self.seen;
        let shown = shown(&mut self.newest, |shown| shown.changes > seen).await;
        self.seen = shown.changes;
        shown.screen
    }
}

async fn first(newest: &mut watch::Receiver<Option<Shown>>) -> Screen {
    shown(newest, |_| true).await.screen
}

/// The newest frame, once it is one that `fits`.
async fn shown(
    newest: &mut watch::Receiver<Option<Shown>>,
    fits: impl Fn(&Shown) -> bool,
) -> Shown {
    let shown = newest.wait_for(|shown| shown.as_ref().is_some_and(&fits));
    let shown = shown.await.ok().and_then(|shown| shown.clone());
    match shown {
        Some(shown) => shown,
        // The session is over, and this is dropped with it.
        None => std::future::pending().await,
    }
}

/// Why a question that was out has no answer.
impl From<ability::NoAnswer> for NoAnswer {
    fn from(none: ability::NoAnswer) -> Self {
        match none {
            ability::NoAnswer::Failed(error) => NoAnswer::Failed(error),
            ability::NoAnswer::Late => {
                NoAnswer::Failed(Error::new(ErrorKind::Timeout, "no answer in time"))
            }
        }
    }
}
