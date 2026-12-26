//! The members written in code ([`crate::member`]) and the work they give: what work there is, for
//! what, and who has the right to act. Without an outermost member nothing here is used.
//!
//! A member's code runs in a task of its own, and what it asks for comes here as an order
//! ([`Order`]), after all it asked for before. The work of an agent has no code: while it has some
//! the agent is asked as it is when it works alone (`session.rs`), and its `done` ends the work in
//! place of the task.

use std::collections::{BTreeMap, HashMap};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use ra_model::Model;
use ra_protocol::{CoreMessage, FrameId, Show, ShowText};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::replaced::most_usd;
use crate::TaskPhase;
use crate::ability::{Ability, Answer, Inquiry, NoAnswer as Unanswered};
use crate::config::{AgentConfig, Config, Wake};
use crate::cx::{NoAnswer, Refused};
use crate::hand::{LiveParts, Parts};
use crate::live::{Live, Usual};
use crate::member::{
    AnyMember, Because, By, Cx, Did, Done, Event, Goal, Order, Ordered, Screen, Shared, Task, Told,
    Ways, With, Words, ours,
};
use crate::progress::{RequestKind, RightMoved, Step};
use crate::retry::{Trouble, Who};
use crate::session::checks::asks::{Asked, Open, Purpose, Put, Work};
use crate::session::request::backup::trouble;
use crate::session::request::requests::Stream;
use crate::session::request::speculation::Speculation;
use crate::session::request::tell::{Note, Whom};
use crate::session::task::breaks::Break;
use crate::session::task::of_task::When;
use crate::session::{Cut, Hedge, Inner, Last, Session, TaskState, Timer, ToUser};

/// The longest wait before the outermost member is run once more in a persistent task, when it
/// keeps ending without anything having been done.
const LONGEST_REST: Duration = Duration::from_secs(60);

pub(in crate::session) struct Members {
    written: HashMap<String, AnyMember>,
    /// The Live agent's name, and what it goes by.
    live: Option<(String, LiveParts)>,
    /// How Live works for the team.
    own_live: Arc<dyn Live>,
    outermost: Option<String>,
    shared: Arc<Shared>,
    /// The work under way, by its number: what was given comes after what it was given for.
    jobs: BTreeMap<u64, Job>,
    /// All of it stands still, the members' code too.
    held: watch::Sender<bool>,
    /// Those that wait for the task to go on after a pause for their code.
    paused: Vec<oneshot::Sender<()>>,
    /// What was asked for just before it did.
    later: Vec<Ordered>,
    /// The agent that has the right to act, and whether somebody has had it in this task.
    acts: Option<usize>,
    begun: bool,
    /// Why it goes elsewhere the next time it does.
    because: Option<Because>,
    /// What an agent's model asks the user, until those it works for have heard of it, and the
    /// piece of work it is asked in.
    asking: Option<(ToUser, Work)>,
    /// A guess at the user's words that was right, and these words, until those who get them have
    /// heard them.
    pub(in crate::session) guess: Option<(Speculation, String, Work)>,
    /// The `done` of the last agent whose work ended is the task's: nobody else is to look at it.
    stands: bool,
    /// The questions members put to the user, each with the work it was asked in.
    to_user: Vec<(u64, oneshot::Sender<String>)>,
    /// The task waits for the user, for nobody has anything else to do than to wait for the answer
    /// to one of them.
    waits: bool,
    /// When the outermost member is run once more, and what it is told.
    again: Option<(Instant, String)>,
    /// How often it has ended in a row with this many actions of the task sent.
    ended: (u32, u32),
}

/// Some work under way.
struct Job {
    who: String,
    /// The work it was given for; `None` for the outermost member's.
    of: Option<u64>,
    doer: Doer,
    told: Arc<Told>,
    /// What it let act in its place, the newest last: that has it for as long as it goes on.
    lent: Vec<u64>,
    /// The instructions that came after it, its own and those of whom it is for.
    instructed: Vec<String>,
    /// What the first agent that gets work of it is told ([`Goal::told`]).
    note: Option<String>,
    /// What the one that gave it, or one above that, said of it. One that is kept at it has the
    /// task itself: its `done` is the task's.
    ways: Ways,
}

enum Doer {
    Agent {
        i: usize,
        /// Its part, when that is not the task itself.
        part: Option<String>,
        /// Given the right to act with the work, it waits without it.
        with: With,
        had_right: bool,
        /// When the frame came that it was last asked over.
        looked: Option<Instant>,
    },
    Code {
        tell: UnboundedSender<Telling>,
        /// How much it was told that it has not heard yet. Nobody who works for it is asked
        /// until it has: it may change what they are to do.
        unheard: u32,
        /// How often it has said that nobody who works for it is to be asked ([`Cx::hold`]).
        holds: u32,
        _runs: Runs,
    },
    /// A command-line agent, which does it as a job (`jobs.rs`) and never has the right to act.
    Cli,
}

/// What the code of a member is told.
enum Telling {
    Words(Words),
    /// An event came that it may answer at once.
    Event,
}

/// Ends the task of a member's code when it is dropped.
struct Runs(AbortHandle);

impl Drop for Runs {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Jobs are numbered from 1.
const NO_JOB: u64 = 0;

/// A question a member put with [`Cx::ask`] or one of its like.
pub(in crate::session) struct Question {
    job: u64,
    number: u64,
    by: String,
    answer: oneshot::Sender<Result<Vec<Answer>, NoAnswer>>,
}

/// Runs a member's code, which stands still while it is `held`, and tells it what comes.
async fn runs(
    member: AnyMember,
    cx: Cx,
    goal: Goal,
    mut told: UnboundedReceiver<Telling>,
    mut held: watch::Receiver<bool>,
) {
    let mut ends = Ends(Some(&cx));
    let mut run = pin!(member.run(&cx, goal));
    let done = loop {
        if held.wait_for(|held| !held).await.is_err() {
            return;
        }
        tokio::select! {
            biased;
            _ = held.changed() => {}
            // Before what it is told: an event was sent to it before the telling, and what it
            // does about it is asked for before it says that it has heard.
            done = &mut run => break done,
            Some(telling) = told.recv() => {
                if let Telling::Words(words) = telling {
                    member.told(&cx, words);
                }
                cx.shared.order(cx.job, Order::Heard);
            }
        }
    };
    ends.0 = None;
    cx.shared.order(cx.job, Order::Over(done));
}

/// Code that panics ends its work as failed: those who wait for it would wait for ever.
struct Ends<'a>(Option<&'a Cx>);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        if let Some(cx) = self.0 {
            let done = Done::no(format!("the code of `{}` failed", cx.who));
            cx.shared.order(cx.job, Order::Over(done));
        }
    }
}

/// The member that takes the tasks goes to `parts`, with those it needs, where the caller names
/// none: that of the configuration's team ([`Config::members`]), or one that does
/// what its agents say of each other.
pub(in crate::session) fn team_of(
    config: &mut Config,
    parts: &mut Parts,
    models: &HashMap<String, Arc<dyn Model>>,
) -> Result<(), String> {
    let way = config.members.take();
    if let (Some(way), Some(outermost)) = (&way, &parts.outermost) {
        return Err(format!(
            "the tasks cannot go both to `{outermost}` and to `{}`, as the configuration's \
             team has it",
            way.outermost
        ));
    }
    let code = way.is_some() || parts.outermost.is_some();
    let says = |agent: &&AgentConfig| {
        !agent.wake.is_empty() || agent.when_stuck.is_some() || agent.route.is_some()
    };
    match config.agents.iter().find(says) {
        Some(agent) if code => {
            return Err(format!(
                "agent `{}`: `wake`, `when_stuck` and `route` are not for a session whose tasks go \
                 to a member written in code, which says who works",
                agent.name
            ));
        }
        _ => ours::check(&config.agents)?,
    }
    ours::can_ask(&config.agents, models)?;
    let team = match code {
        true => way,
        false => ours::listed(&mut config.agents),
    };
    if let Some(team) = team {
        parts.written.extend(team.members);
        parts.outermost = Some(team.outermost);
    }
    parts.written.extend(std::mem::take(&mut config.inner));
    Ok(())
}

impl Members {
    /// An error says which member cannot do its work, and why.
    pub(in crate::session) fn new(
        parts: &mut Parts,
        config: &Config,
        models: &HashMap<String, Arc<dyn Model>>,
        inner: &UnboundedSender<Inner>,
    ) -> Result<Self, String> {
        let written = std::mem::take(&mut parts.written);
        let outermost = parts.outermost.take();
        let own_live = parts.live.take().unwrap_or_else(|| Arc::new(Usual));
        let live = config.agents.iter().find(|agent| agent.live.is_some());
        let live = live.map(|agent| {
            let own = parts.members.get(&agent.name);
            (
                agent.name.clone(),
                own.map_or_else(LiveParts::default, |own| own.live.clone()),
            )
        });
        if let Some(name) = &outermost {
            if !written.contains_key(name) {
                return Err(format!(
                    "`{name}` is to take the tasks, and no member written in code is called so"
                ));
            }
            let mut agents = config.agents.iter().map(|agent| &agent.name);
            if let Some(name) = agents.find(|name| written.contains_key(*name)) {
                return Err(format!(
                    "an agent and a member written in code are both called `{name}`"
                ));
            }
            sound(name, &mut Vec::new(), &written, &live, config, models)?;
        }
        let inner = inner.clone();
        // The session's end is gone only when it is ending.
        let to = move |ordered| drop(inner.send(Inner::Ordered(ordered)));
        Ok(Self {
            written,
            live,
            own_live,
            outermost,
            shared: Arc::new(Shared::new(to, models.clone(), config.judge_thresholds)),
            jobs: BTreeMap::new(),
            held: watch::Sender::new(false),
            paused: Vec::new(),
            later: Vec::new(),
            acts: None,
            begun: false,
            because: None,
            asking: None,
            guess: None,
            stands: false,
            to_user: Vec::new(),
            waits: false,
            again: None,
            ended: (0, 0),
        })
    }

    /// Whether a member written in code takes the tasks.
    pub(in crate::session) fn on(&self) -> bool {
        self.outermost.is_some()
    }

    pub(in crate::session) fn own_live(&self) -> &dyn Live {
        &*self.own_live
    }

    /// What the Live agent goes by, when it is a member of another.
    pub(in crate::session) fn live(&self) -> Option<&LiveParts> {
        let (name, own) = self.live.as_ref().filter(|_| self.on())?;
        let named = |member: &AnyMember| member.members().contains(name);
        self.written.values().any(named).then_some(own)
    }

    /// The number of some work that is about to be given.
    pub(in crate::session) fn next_job(&self) -> u64 {
        self.shared.next()
    }

    fn outermost_job(&self) -> Option<u64> {
        self.jobs.first_key_value().map(|(id, _)| *id)
    }

    /// The work of agent `i`.
    pub(in crate::session) fn work_of(&self, i: usize) -> Option<u64> {
        let of_i = |job: &Job| matches!(job.doer, Doer::Agent { i: of, .. } if of == i);
        self.jobs.iter().find(|(_, job)| of_i(job)).map(|x| *x.0)
    }

    /// The work of agent `i` that it ends itself: what looks on has nothing to finish.
    pub(in crate::session) fn ends(&self, i: usize) -> Option<u64> {
        self.work_of(i).filter(|_| !self.looks_on(i))
    }

    pub(in crate::session) fn looks_on(&self, i: usize) -> bool {
        self.at_work(i)
            .is_some_and(|job| matches!(job.doer, Doer::Agent { with, .. } if with == With::Looks))
    }

    fn at_work(&self, i: usize) -> Option<&Job> {
        self.work_of(i).map(|id| &self.jobs[&id])
    }

    /// Whether agent `i` does what one that works alone does: its `done` is the task's.
    pub(in crate::session) fn keeps_at(&self, i: usize) -> bool {
        !self.on() || self.at_work(i).is_some_and(|job| job.ways.kept_at)
    }

    /// Whether it also was told of nothing else to do.
    pub(in crate::session) fn whole(&self, i: usize) -> bool {
        let instructed = |job: &Job| !job.instructed.is_empty();
        self.keeps_at(i) && !self.at_work(i).is_some_and(instructed)
    }

    /// Whether another can go on in place of agent `i`, and whether somebody looks at its `done`.
    pub(in crate::session) fn relieved(&self, i: usize) -> bool {
        self.at_work(i).is_some_and(|job| job.ways.relieved)
    }

    pub(in crate::session) fn checked(&self, i: usize) -> bool {
        self.at_work(i).is_some_and(|job| job.ways.checked)
    }

    /// The work under way that was given for `id`.
    pub(in crate::session) fn given_by(&self, id: u64) -> Vec<u64> {
        let given = self.jobs.iter().filter(|(_, job)| job.of == Some(id));
        given.map(|(id, _)| *id).collect()
    }

    /// The agent that gave the work `id`, when it was one: only Live gives any.
    pub(super) fn agent_that_gave(&self, id: u64) -> Option<usize> {
        match self.jobs[&self.jobs[&id].of?].doer {
            Doer::Agent { i, .. } => Some(i),
            _ => None,
        }
    }

    /// `id` and all that was given for it, the last given first.
    fn with_given(&self, id: u64) -> Vec<u64> {
        let mut of = vec![id];
        for (id, job) in self.jobs.range(id..) {
            if job.of.is_some_and(|giver| of.contains(&giver)) {
                of.push(*id);
            }
        }
        of.reverse();
        of
    }

    /// `id`, what it was given for, and so on to the outermost.
    fn up_from(&self, id: u64) -> impl Iterator<Item = u64> {
        std::iter::successors(Some(id), |id| self.jobs[id].of)
    }

    /// Whether a member's code does something itself, for it gave no work out and did not ask the
    /// user, or a command-line agent does.
    pub(in crate::session) fn code_works(&self) -> bool {
        let asked = |id| self.to_user.iter().any(|(of, _)| *of == id);
        self.jobs.iter().any(|(id, job)| match job.doer {
            Doer::Agent { .. } => false,
            Doer::Code { .. } => !asked(*id) && self.given_by(*id).is_empty(),
            Doer::Cli => true,
        })
    }

    /// Who has the right to act by what was given and lent, with the work it is for.
    fn holder(&self) -> Option<(u64, usize)> {
        let mut id = self.outermost_job()?;
        while let Some(to) = self.jobs[&id].lent.last() {
            id = *to;
        }
        match &self.jobs[&id].doer {
            Doer::Agent { i, .. } => Some((id, *i)),
            Doer::Code { .. } | Doer::Cli => None,
        }
    }

    /// Whether the work of agent `i` came with the right to act, or had it since.
    pub(in crate::session) fn given_the_right(&self, i: usize) -> bool {
        let doer = self.work_of(i).map(|id| &self.jobs[&id].doer);
        matches!(
            doer,
            Some(
                Doer::Agent {
                    with: With::RightToAct,
                    ..
                } | Doer::Agent {
                    had_right: true,
                    ..
                }
            )
        )
    }

    /// Whether everybody agent `i` works for has heard what they were told, and it is given work.
    pub(in crate::session) fn may_be_asked(&self, i: usize) -> bool {
        let heard = |id| self.jobs[&id].heard();
        let work = self.work_of(i);
        work.is_some_and(|id| self.up_from(id).all(heard)) && !*self.held.borrow()
    }

    /// The teams agent `i` works in, the innermost first; while it has no work those of the one that
    /// gets the task at once.
    fn teams_of(&self, i: usize) -> Vec<String> {
        if let Some(id) = self.work_of(i) {
            let teams = self.up_from(id).skip(1);
            return teams.map(|id| self.jobs[&id].who.clone()).collect();
        }
        let mut teams = Vec::new();
        let mut one = self.outermost.clone();
        while let Some(team) = one.filter(|one| self.written.contains_key(one)) {
            one = self.written[&team].begins();
            teams.insert(0, team);
        }
        teams
    }

    /// Those who know of each other in `team`.
    fn acquainted(&self, team: &str) -> Vec<String> {
        let mut known = Vec::new();
        for one in self.written[team].members() {
            match self.written.get(&one).is_some_and(AnyMember::acquainted) {
                true => known.extend(self.acquainted(&one)),
                false => known.push(one),
            }
        }
        known
    }

    /// Who gets the user's task at once, when the code of the teams says so before it runs.
    pub(in crate::session) fn begins(&self) -> Option<String> {
        let mut one = self.outermost.clone()?;
        while let Some(member) = self.written.get(&one) {
            one = member.begins()?;
        }
        Some(one)
    }

    /// Whether `name` is `team`, or one of those it works with, down to the last.
    fn reaches(&self, team: &str, name: &str) -> bool {
        team == name
            || self.written.get(team).is_some_and(|team| {
                let mut members = team.members().into_iter();
                members.any(|one| self.reaches(&one, name))
            })
    }
}

impl Job {
    /// Whether it has heard all it was told, and lets those who work for it be asked.
    fn heard(&self) -> bool {
        !matches!(
            self.doer,
            Doer::Code { unheard: 1.., .. } | Doer::Code { holds: 1.., .. }
        )
    }
}

/// Whether `name` and all those below it are there, none is part of itself and each can ask whom it
/// is to; `above` are those it is part of, the outermost first.
fn sound(
    name: &str,
    above: &mut Vec<String>,
    written: &HashMap<String, AnyMember>,
    live: &Option<(String, LiveParts)>,
    config: &Config,
    models: &HashMap<String, Arc<dyn Model>>,
) -> Result<(), String> {
    let by = above.last().cloned().unwrap_or_default();
    if let Some(at) = above.iter().position(|one| one == name) {
        let round: Vec<String> = (above[at..].iter().chain(&above[at..=at]))
            .map(|one| format!("`{one}`"))
            .collect();
        return Err(format!(
            "`{by}` gives work to `{name}`, which it works for itself: {}",
            round.join(" -> ")
        ));
    }
    let cli = config
        .cli_agents
        .agents
        .iter()
        .any(|agent| agent.name == name);
    let agent = config.agents.iter().find(|agent| agent.name == name);
    if cli && (agent.is_some() || written.contains_key(name)) {
        return Err(format!(
            "a command-line agent and another member are both called `{name}`"
        ));
    }
    if !written.contains_key(name) && agent.is_none() {
        return match cli {
            true => Ok(()),
            false if config.away.iter().any(|one| one == name) => Ok(()),
            false => Err(format!(
                "`{by}` gives work to `{name}`, which is neither an agent, nor a member written in \
                 code, nor a command-line agent that can be started here"
            )),
        };
    }
    if let Some(member) = written.get(name) {
        for asked in member.asks() {
            let ability = asked.ability(models);
            ability.map_err(|why| format!("`{name}` cannot ask as it is to: {why}"))?;
        }
        if let Some(model) = (member.models().iter()).find(|model| !models.contains_key(*model)) {
            return Err(format!(
                "`{name}` asks the model `{model}`, which is not among the session's models"
            ));
        }
    }
    above.push(name.into());
    for one in members_of(name, written, live) {
        sound(&one, above, written, live, config, models)?;
    }
    above.pop();
    Ok(())
}

/// Those that `name` gives work to: a member written in code says so itself, and a turn-based agent
/// gives none.
fn members_of(
    name: &str,
    written: &HashMap<String, AnyMember>,
    live: &Option<(String, LiveParts)>,
) -> Vec<String> {
    match (written.get(name), live) {
        (Some(member), _) => member.members(),
        (None, Some((own, parts))) if own == name => parts.behind.iter().cloned().collect(),
        (None, _) => Vec::new(),
    }
}

/// A member's part of the task, what `ends` it, and the instructions that came since.
pub(in crate::session) fn in_words(
    part: Option<&str>,
    ends: &str,
    instructed: &[String],
) -> String {
    let mut text = part.map_or(String::new(), |part| {
        format!("Your part of it: {part}\n{ends}\n")
    });
    for words in instructed {
        text.push_str(&format!("You were instructed since: {words}\n"));
    }
    text
}

/// Instructions that take the place of those before, as their member reads them.
pub(in crate::session) fn instead(words: &str) -> String {
    format!("New instructions, instead of those before: {words}")
}

impl Session {
    // ---- a task ----

    /// The outermost member takes the task that began, once more with `note`.
    pub(in crate::session) fn members_begin(&mut self, note: Option<String>) {
        let Some(name) = self.members.outermost.clone() else {
            return;
        };
        let task = self.task.as_ref().expect("it began");
        let what = match note {
            None => task.text.clone(),
            Some(note) => format!("{}\n\n{note}", task.text),
        };
        let id = self.members.shared.next();
        let told = Arc::new(Told::new());
        self.members_know();
        self.takes_work(id, None, name, Goal::new(what), With::RightToAct, told);
    }

    /// The members written in code see the task as it stands, and who cannot be asked for now.
    fn members_know(&self) {
        let (Some(task), true) = (&self.task, self.members.on()) else {
            return;
        };
        let now = Instant::now();
        let away = self.agents.iter().enumerate().filter_map(|(i, agent)| {
            let away = self.nobody_for(i);
            (!away.is_zero()).then(|| (agent.config.name.clone(), now + away))
        });
        self.members.shared.knows(|known| {
            known.task = Task {
                text: task.text.clone(),
                user: task.user.clone(),
                notes: task.remembered.clone(),
                persistent: self.config.persistent,
            };
            known.away = away.collect();
        });
    }

    /// The members' work, when work is broken off.
    pub(in crate::session) fn members_break(&mut self, by: Break<'_>) {
        match by {
            Break::Ended | Break::Left => self.members_end(),
            // They hear the words with the task (`task_hears`).
            Break::Words | Break::Heard { .. } => {}
            // It goes on once the task does; till then they stand still (`mind_the_members`).
            Break::Pause => {}
            // Where the task ends with it, that is their end.
            Break::Stop { .. } | Break::Halt | Break::Ends => {}
            // The task before it had its end.
            Break::Begins | Break::Told => {}
        }
    }

    /// The task is over, and with it all that was done for it.
    fn members_end(&mut self) {
        if let Some(id) = self.members.outermost_job() {
            for id in self.members.with_given(id) {
                self.one_ends(id, Done::no("the task is over"));
            }
        }
        let members = &mut self.members;
        members.later.clear();
        members.acts = None;
        members.begun = false;
        members.because = None;
        members.asking = None;
        members.waits = false;
        members.again = None;
        members.ended = (0, 0);
        members.paused.clear();
        members.held.send_replace(false);
    }

    /// What follows for the members from what has just come in.
    pub(in crate::session) fn mind_the_members(&mut self) {
        if !self.members.on() {
            return;
        }
        let Some(state) = self.task.as_ref().map(|task| task.state) else {
            return;
        };
        let held = match state {
            TaskState::Ended => return,
            TaskState::Paused { .. } => true,
            TaskState::WaitingUser => !self.members.waits,
            TaskState::Running | TaskState::Watching { .. } => false,
        };
        self.members.held.send_if_modified(|was| {
            let changes = *was != held;
            *was = held;
            changes
        });
        if held {
            return;
        }
        for goes_on in self.members.paused.drain(..) {
            // Its work may have ended meanwhile.
            let _ = goes_on.send(());
        }
        for (from, order) in std::mem::take(&mut self.members.later) {
            self.ordered(from, order);
        }
        if let Some((_, note)) = (self.members.again).take_if(|(at, _)| Instant::now() >= *at) {
            self.members_begin(Some(note));
        }
        // One of the orders may have ended the task.
        if self.live() {
            self.mind_the_answers();
            self.mind_the_hand();
            self.mind_the_asking();
            self.mind_the_guess();
        }
    }

    /// The user's words were those a guess was made on: its reply is the agent's once that has
    /// their work.
    fn mind_the_guess(&mut self) {
        let Some((guess, text, work)) = self.members.guess.take() else {
            return;
        };
        let i = guess.agent();
        let goes_on = self.still_on(work);
        if goes_on && !self.members.jobs.values().all(Job::heard) {
            self.members.guess = Some((guess, text, work));
        } else if goes_on && self.acts_now(i) && self.agents[i].mind.run.is_none() {
            self.adopt(guess, &text);
        } else {
            self.drop_speculation(guess, Some(&text), "the words went to another agent");
        }
    }

    /// The `guess` may be the reply to the user's `text`, which their members are told of first.
    pub(in crate::session) fn guess_waits(&mut self, guess: Speculation, text: String) {
        if let Some((before, text, _)) = self.members.guess.take() {
            self.drop_speculation(before, Some(&text), "the user said more");
        }
        self.members.guess = Some((guess, text, self.work()));
    }

    /// What an agent's model asks the user reaches them once those it works for have heard of it,
    /// unless the right to act went to another then, or the user said something meanwhile.
    fn mind_the_asking(&mut self) {
        let Some((ask, work)) = &self.members.asking else {
            return;
        };
        let (i, holds) = (ask.agent, self.still_on(*work) && self.acts_now(ask.agent));
        if holds && !self.may_be_asked(i) {
            return;
        }
        let (ask, _) = self.members.asking.take().expect("seen above");
        if holds {
            self.asks_user(ask);
        }
    }

    /// The model of agent `ask.agent`, which has work, asks the user something: those it works
    /// for hear of it first.
    pub(in crate::session) fn asks_first(&mut self, ask: ToUser) {
        let id = self.members.work_of(ask.agent).expect("it has work");
        self.happened(id, Did::Asked(ask.text.clone()));
        self.hear_first(id);
        self.members.asking = Some((ask, self.work()));
    }

    /// An ordinary task whose members have nothing to do but to wait for the user's answer
    /// waits for them as one does whose agent asked: it is no time it ran.
    fn mind_the_answers(&mut self) {
        let asked = !self.members.to_user.is_empty() && !self.rules().goes_on_alone;
        let asking = self.asks.members().next().is_some();
        let works = |job: &Job| matches!(job.doer, Doer::Agent { with, .. } if with != With::Looks);
        let waits = asked
            && !asking
            && !self.members.jobs.values().any(works)
            && !self.members.code_works();
        if waits == self.members.waits {
            return;
        }
        self.members.waits = waits;
        if waits {
            self.waits_for_user();
        } else {
            self.goes_on();
        }
    }

    /// The user said `text`: it is the answer to what they were asked, and the members' to hear.
    /// The agents have it with the task.
    pub(in crate::session) fn members_hear(&mut self, text: &str) {
        if !self.members.on() {
            return;
        }
        self.members.waits = false;
        self.members_know();
        for (_, answer) in self.members.to_user.drain(..) {
            // Whoever asked may have gone on without it.
            let _ = answer.send(text.into());
        }
        let words = Words {
            text: text.into(),
            by: By::User,
            instructs: true,
        };
        match self.members.outermost_job() {
            Some(id) => {
                self.hears(id, words);
            }
            // It had ended, and whether that is the task's end was still open.
            None => {
                let note = self.members.again.take().map(|(_, note)| note);
                self.members_begin(note);
            }
        }
    }

    /// What the agents that work beside the one that acts had ready is void: the user said
    /// something new.
    pub(in crate::session) fn others_interrupted(&mut self) {
        for i in 0..self.agents.len() {
            if self.members.ends(i).is_some() && i != self.actor {
                self.interrupt(i, Cut::Steered);
            }
        }
    }

    /// The outermost work is over, and with it an ordinary task. A persistent one ends when
    /// nothing is left on its list and its judge agrees; until then the outermost member is run
    /// again.
    fn outermost_over(&mut self, who: &str, done: Done) {
        let Done { ok, text } = done;
        match (ok, self.rules().tries_again) {
            (false, false) => self.end_task(TaskPhase::Failed, text),
            (false, true) => {
                self.runs_again(format!("It was tried, and came to nothing: {text}"));
            }
            (true, _) if self.members.stands => self.end_task(TaskPhase::Done, text),
            (true, _) => {
                if !self.refuses_done(self.actor, None) && !self.judge_done(self.actor, who, &text)
                {
                    self.end_task(TaskPhase::Done, text);
                }
            }
        }
    }

    /// The task is done as far as agent `i` can say, which has it for its own: nobody but those it
    /// works for is asked about it any more.
    pub(in crate::session) fn done_stands(&mut self, i: usize, text: Wording) {
        let Some(id) = self.members.ends(i) else {
            return self.end_task(TaskPhase::Done, text);
        };
        self.members.stands = true;
        self.work_ends(id, Done { ok: true, text });
    }

    /// Whether the outermost member has ended, and whether the task does is still open.
    pub(in crate::session) fn outermost_ended(&self) -> bool {
        self.members.on() && self.members.jobs.is_empty()
    }

    /// The task does not end with its outermost member: that is run once more, told `note`; ever
    /// later when nothing is done in between.
    pub(in crate::session) fn runs_again(&mut self, note: String) {
        let acted = self.task.as_ref().map_or(0, |task| task.actions);
        let (times, before) = self.members.ended;
        let times = if before == acted { times } else { 0 };
        self.members.ended = (times + 1, acted);
        let rest = match times {
            0 => Duration::ZERO,
            _ => Duration::from_secs(1 << (times - 1).min(6)).min(LONGEST_REST),
        };
        self.members.again = Some((Instant::now() + rest, note));
        self.after(rest, Timer::Tick);
    }

    // ---- orders ----

    /// A member asks for something. What it asked for just before all stood still is done when it
    /// goes on.
    pub(in crate::session) fn on_ordered(&mut self, (from, order): Ordered) {
        if *self.members.held.borrow() {
            self.members.later.push((from, order));
        } else {
            self.ordered(from, order);
        }
    }

    fn ordered(&mut self, from: u64, order: Order) {
        // Nothing comes of what is asked for in work that is over.
        let Some(job) = self.members.jobs.get_mut(&from) else {
            return;
        };
        let who = job.who.clone();
        match order {
            Order::Give {
                job,
                to,
                goal,
                with,
                told,
            } => self.gives(from, job, to, goal, with, told),
            Order::Tell { job, words } => {
                if self.members.given_by(from).contains(&job) {
                    self.hears(job, words);
                }
            }
            Order::PassOn(words) => {
                for job in self.members.given_by(from) {
                    self.hears(job, words.clone());
                }
            }
            Order::Stop(job) => {
                if self.members.given_by(from).contains(&job) {
                    self.work_ends(job, Done::no("it was stopped"));
                }
            }
            Order::Look(job) => {
                if let Some(i) = self.agent_of(from, job) {
                    self.agents[i].mind.wakes();
                }
            }
            Order::CountAnew(job) => {
                if let Some(i) = self.agent_of(from, job) {
                    self.count_anew(i);
                }
            }
            Order::GiveHand { member, answer } => {
                let _ = answer.send(self.lends(from, &member));
            }
            Order::Because(because) => self.members.because = Some(because),
            Order::Hold => {
                if let Doer::Code { holds, .. } = &mut job.doer {
                    *holds += 1;
                }
            }
            Order::HoldOver => {
                if let Doer::Code { holds, .. } = &mut job.doer {
                    *holds -= 1;
                }
            }
            Order::Ask {
                question,
                ability,
                inquiry,
                frame,
                kind,
                answer,
            } => {
                let question = Question {
                    job: from,
                    number: question,
                    by: who,
                    answer,
                };
                self.member_asks(question, ability, inquiry, frame, kind);
            }
            Order::Unwanted(number) => self.unwanted(|question| question.number == number),
            Order::AskUser { answer, .. } if !self.config.has("ask") => {
                // Whoever asked may have gone on without it.
                let _ = answer.send(crate::lacks::NOBODY.into());
            }
            Order::AskUser { text, answer } => {
                self.members.to_user.push((from, answer));
                self.happened(from, Did::Asked(text.clone()));
                let task = self.task.as_mut().expect("work is for a task");
                task.asks_in_words(text.clone());
                self.mind_the_answers();
                self.shows(text.clone(), Step::Ask { text });
            }
            Order::Say(text) => {
                self.happened(from, Did::Said(text.clone()));
                let instead = false;
                let say = Step::Say {
                    text: text.as_str().into(),
                    instead,
                };
                self.shows(text, say);
            }
            Order::Report(text) => self.happened(from, Did::Reports(text)),
            Order::Heard => {
                if let Doer::Code { unheard, .. } = &mut job.doer {
                    *unheard -= 1;
                }
            }
            Order::Hears => {
                if let Doer::Code { unheard, .. } = &mut job.doer {
                    *unheard += 1;
                }
            }
            Order::Pause { text, answer } => {
                self.members.paused.push(answer);
                self.breaks(text.into());
            }
            Order::Over(done) => self.work_ends(from, done),
        }
    }

    /// The agent at work in `job`, which `from` gave out.
    fn agent_of(&self, from: u64, job: u64) -> Option<usize> {
        let job = self
            .members
            .jobs
            .get(&job)
            .filter(|job| job.of == Some(from))?;
        match job.doer {
            Doer::Agent { i, .. } => Some(i),
            Doer::Code { .. } | Doer::Cli => None,
        }
    }

    /// The user is shown `text` of a member's, which the task's steps have as `step`.
    pub(in crate::session) fn shows(&mut self, text: String, step: Step) {
        let task = self.task.as_mut().expect("work is for a task");
        task.said.push(text.clone());
        self.step_now(step);
        self.next_notice += 1;
        self.send(CoreMessage::Show(Show {
            state: None,
            text: Some(ShowText {
                id: format!("member-{}", self.next_notice),
                text: text.into(),
                append: false,
            }),
            cost_usd: None,
        }));
    }

    /// Work `of` gives work to `to`.
    pub(in crate::session) fn gives(
        &mut self,
        of: u64,
        id: u64,
        to: String,
        goal: Goal,
        with: With,
        told: Arc<Told>,
    ) {
        let by = &self.members.jobs[&of].who;
        let its = members_of(by, &self.members.written, &self.members.live);
        let why = if !its.contains(&to) {
            format!("`{by}` does not name `{to}` among its members")
        } else if self.members.jobs.values().any(|job| job.who == to) {
            format!("`{to}` is at work already")
        } else if self.config.away.contains(&to) {
            format!("`{to}` does no work from here")
        } else {
            let gave = Did::Gave {
                to: to.clone(),
                what: goal.what.clone(),
            };
            self.happened(of, gave);
            return self.takes_work(id, Some(of), to, goal, with, told);
        };
        self.record(json!({
            "kind": "member", "event": "refused", "job": id, "of": of, "why": why,
        }));
        told.over(Done::no(why));
    }

    /// `who` does the work `id` from now on.
    fn takes_work(
        &mut self,
        id: u64,
        of: Option<u64>,
        who: String,
        mut goal: Goal,
        with: With,
        told: Arc<Told>,
    ) {
        let task = self.task.as_ref().expect("work is for a task");
        goal.user = std::iter::once(&task.text)
            .chain(&task.user)
            .cloned()
            .collect();
        self.record(json!({
            "kind": "member", "event": "given", "task": task.id, "job": id, "of": of, "who": who,
            "goal": goal.what, "may_act": with == With::RightToAct,
        }));
        let part = (goal.what != task.text).then(|| goal.what.clone());
        let giver = of.map(|of| &self.members.jobs[&of]);
        let given = std::mem::take(&mut goal.ways);
        let ways = giver.map(|giver| giver.ways);
        let ways = Ways {
            kept_at: ways.is_none_or(|of| of.kept_at && given.kept_at && part.is_none()),
            relieved: given.relieved || ways.is_some_and(|of| of.relieved),
            checked: given.checked || ways.is_some_and(|of| of.checked),
        };
        let instructed = giver.map_or(Vec::new(), |giver| giver.instructed.clone());
        let mut note = goal.note.take();
        let mut clis = self.config.cli_agents.agents.iter();
        let cli = clis.find(|agent| agent.name == who).cloned();
        let agent = (self.agents.iter()).position(|agent| agent.config.name == who);
        // It said that it was done, and it is not.
        let mut not_done = false;
        let doer = match agent {
            Some(i) => {
                if with == With::Looks {
                    self.looks_on(i);
                } else {
                    self.members.stands = false;
                    note = note.or_else(|| self.note_above(of));
                    if self.is_live(i) {
                        // Its session is told of the work (`live/work.rs`).
                        if let Some(note) = note.take() {
                            self.tell(Whom::Agent(i), note);
                        }
                    } else {
                        not_done = ways.kept_at && note.is_some();
                        self.agent_takes(i, part.as_deref(), note.take(), ways.relieved);
                    }
                }
                Doer::Agent {
                    i,
                    part,
                    with,
                    had_right: self.members.acts == Some(i),
                    looked: None,
                }
            }
            None if cli.is_some() => Doer::Cli,
            None => {
                let member = self.members.written[&who].clone();
                let cx = Cx {
                    job: id,
                    who: who.clone(),
                    inside: member.names().cloned(),
                    shared: self.members.shared.clone(),
                };
                let (tell, telling) = unbounded_channel();
                let held = self.members.held.subscribe();
                let code = tokio::spawn(runs(member, cx, goal.clone(), telling, held));
                // What it does at once comes before anything else.
                let _ = tell.send(Telling::Event);
                Doer::Code {
                    tell,
                    unheard: 1,
                    holds: 0,
                    _runs: Runs(code.abort_handle()),
                }
            }
        };
        let said = match doer {
            Doer::Cli => note.take().or_else(|| self.note_above(of)),
            Doer::Agent { .. } | Doer::Code { .. } => None,
        };
        if let Some(of) = of.filter(|_| with == With::RightToAct && self.may_hold(&doer)) {
            let giver = self.members.jobs.get_mut(&of);
            giver.expect("the caller saw it").lent.push(id);
        }
        let job = Job {
            who,
            of,
            doer,
            told,
            lent: Vec::new(),
            instructed,
            note,
            ways,
        };
        self.members.jobs.insert(id, job);
        if agent.is_some_and(|i| self.is_live(i)) {
            self.live_takes();
        }
        if let Some(agent) = cli {
            self.cli_takes(id, agent, &goal, said);
        }
        if let Some(i) = agent.filter(|_| not_done && self.rules().tries_again) {
            self.again(i, Trouble::Nothing, Who::Main, &Wording::default());
        }
    }

    /// What whoever gave `of`, or one above it, has to say to the first agent that gets work.
    fn note_above(&mut self, of: Option<u64>) -> Option<String> {
        let above: Vec<u64> = self.members.up_from(of?).collect();
        let mut jobs = above.into_iter();
        jobs.find_map(|id| self.members.jobs.get_mut(&id)?.note.take())
    }

    /// Whether whoever does some work may have the right to act: a team may, for those that work for it.
    fn may_hold(&self, doer: &Doer) -> bool {
        match doer {
            Doer::Agent { i, .. } => self.agents[*i].config.may_act,
            Doer::Code { .. } => true,
            Doer::Cli => false,
        }
    }

    /// Agent `i` begins some work: `part` of the task, or the task itself. It is told `note`.
    fn agent_takes(&mut self, i: usize, part: Option<&str>, note: Option<String>, relieved: bool) {
        let user = self.task.as_ref().map_or(0, |task| task.user.len());
        // It hears why with the right to act, or goes on with what the user said.
        let told = self.members.because.is_some() || user > self.agents[i].mind.seen_user;
        let agent = &mut self.agents[i];
        agent.mind.next = When::Now;
        agent.mind.retry.takes_work(relieved);
        let note = note.or_else(|| {
            // It knows what it did for the task before.
            agent.mind.last.as_ref()?;
            match part {
                Some(part) => Some(format!("You have new work: {part}")),
                None if told => None,
                None => Some("You are given the task again: go on with it.".into()),
            }
        });
        if let Some(note) = note {
            self.tell(Whom::Agent(i), note);
        }
    }

    /// Agent `i` begins to look on, and waits until it is told to look.
    fn looks_on(&mut self, i: usize) {
        let agent = &mut self.agents[i];
        agent.mind.next = match agent.config.wake.contains(&Wake::TaskStart) {
            true => When::Now,
            false => When::Rest,
        };
    }

    /// Work `from` lets `member` act, which works for it.
    fn lends(&mut self, from: u64, member: &str) -> Result<(), Refused> {
        let given = self.members.given_by(from).into_iter();
        let mut given = given.filter(|id| self.members.jobs[id].who == member);
        let Some(id) = given.next() else {
            let by = &self.members.jobs[&from].who;
            return Err(Refused(format!("`{member}` has no work from `{by}`")));
        };
        if !self.may_hold(&self.members.jobs[&id].doer) {
            return Err(Refused(format!("`{member}` may not act")));
        }
        let lent = &mut (self.members.jobs.get_mut(&from).expect("the caller saw it")).lent;
        lent.retain(|to| *to != id);
        lent.push(id);
        Ok(())
    }

    /// Words come to the member that does the work `id`. Returns why it will not hear them, when
    /// that is known at once.
    pub(in crate::session) fn hears(&mut self, id: u64, words: Words) -> Option<String> {
        let instructs = words.instructs && matches!(words.by, By::Member(_));
        if instructs {
            const WHY: &str = "the work it was doing is another now";
            for id in self.members.with_given(id) {
                match self.members.jobs[&id].doer {
                    Doer::Agent { i, .. } => {
                        self.take_back_from(i, WHY);
                        if self.is_live(i) {
                            self.live_anew();
                        }
                    }
                    Doer::Code { .. } | Doer::Cli => {}
                }
            }
        }
        let job = self.members.jobs.get_mut(&id).expect("the caller saw it");
        if instructs {
            job.instructed.push(words.text.clone());
        }
        match &mut job.doer {
            Doer::Code { tell, unheard, .. } => {
                *unheard += 1;
                // It is gone when it has just ended, which is on its way here.
                let _ = tell.send(Telling::Words(words));
                None
            }
            Doer::Agent { i, with, .. } => {
                // The user's words it has with the task.
                let By::Member(by) = words.by else {
                    return None;
                };
                let i = *i;
                let note = Note {
                    from: Some(by),
                    at_once: match with {
                        // It looks only when it is told to.
                        With::Looks => self.agents[i].config.wake.contains(&Wake::Inbox),
                        // The one that acts looks again by itself.
                        _ => instructs || self.members.acts != Some(i),
                    },
                    ..match instructs {
                        true => instead(&words.text).into(),
                        false => words.text.into(),
                    }
                };
                self.tell(Whom::Agent(i), note)
            }
            Doer::Cli => {
                let text = match words.by {
                    By::User => format!("The user says: {}", words.text),
                    By::Member(_) if instructs => instead(&words.text),
                    By::Member(_) => words.text,
                };
                self.tell(Whom::Job(id), text)
            }
        }
    }

    /// What agent `i` had ready is not carried out any more, and no policy goes on for it.
    fn take_back_from(&mut self, i: usize, why: &str) {
        if self.acts_now(i) {
            self.new_work();
            let why = &Wording::from(why);
            self.policies_over(why);
            // What it waited for would be done by whoever acts then.
            self.drop_watches(why, |_| true);
            if self.watching() {
                self.watch_over();
            }
        }
        self.agents[i].mind.waiting = None;
        // One that is told why does not hear beside that its reply was cut short.
        let cut = match self.members.because {
            Some(_) => Cut::Ended,
            None => Cut::Taken,
        };
        self.interrupt(i, cut);
        if self.is_live(i) {
            self.live_void(why);
        }
    }

    // ---- the end of some work ----

    /// The work `id` is over, and all that was given for it.
    pub(in crate::session) fn work_ends(&mut self, id: u64, done: Done) {
        let mut all = self.members.with_given(id);
        all.pop();
        for given in all {
            self.one_ends(given, Done::no("the work it was for is over"));
        }
        let outermost = self.members.jobs[&id].of.is_none();
        let who = self.members.jobs[&id].who.clone();
        self.one_ends(id, done.clone());
        // Who may act now is seen to with what comes in next.
        self.after(Duration::ZERO, Timer::Tick);
        if outermost {
            self.outermost_over(&who, done);
        }
    }

    fn one_ends(&mut self, id: u64, done: Done) {
        let job = &self.members.jobs[&id];
        if let Doer::Agent { i, .. } = job.doer {
            self.take_back_from(i, "the work it was for is over");
            self.agents[i].mind.next = When::Rest;
            if self.is_live(i) {
                self.live_work_over();
            }
        }
        self.cli_ends(id);
        let job = self.members.jobs.remove(&id).expect("the caller saw it");
        self.record(json!({
            "kind": "member", "event": "over", "job": id, "who": job.who, "ok": done.ok,
            "text": done.text,
        }));
        self.unwanted(|question| question.job == id);
        self.members.to_user.retain(|(of, _)| *of != id);
        if let Some(of) = job.of {
            let giver = self.members.jobs.get_mut(&of).expect("it ends last");
            giver.lent.retain(|to| *to != id);
            // Code hears of it by its own `Job`; of the agents only Live gives work.
            if let Doer::Agent { i, .. } = giver.doer {
                let came = match done.ok {
                    true => format!("My job is done: {}", done.text),
                    false => format!("My job came to nothing: {}", done.text),
                };
                let note = Note {
                    from: Some(job.who.clone()),
                    ..came.into()
                };
                self.tell(Whom::Agent(i), note);
            }
            let done = done.clone();
            self.happened(of, Did::Over { of: job.who, done });
        }
        job.told.over(done);
        // Whoever gave the work says who goes on before anybody does.
        if let Some(of) = job.of {
            self.hear_first(of);
        }
    }

    // ---- the right to act ----

    /// Whether agent `i` is the one that acts: with members, only while it has the right to.
    pub(in crate::session) fn acts_now(&self, i: usize) -> bool {
        i == self.actor && (!self.members.on() || self.members.acts == Some(i))
    }

    /// Whether nobody needs the mouse and the keyboard, for none of those at work has the right to act.
    pub(in crate::session) fn right_is_free(&self) -> bool {
        self.members.on() && self.members.acts.is_none()
    }

    /// The right to act goes where the work under way says. What the agent that had it had ready is void.
    fn mind_the_hand(&mut self) {
        let holder = self.members.holder();
        let to = holder.map(|(_, held)| held);
        let from = self.members.acts;
        // Whoever has just been told something may give it out again at once.
        if to == from || to.is_none() && !self.members.jobs.values().all(Job::heard) {
            return;
        }
        const WHY: &str = "another agent acts now";
        if let Some(from) = from {
            self.take_back_from(from, WHY);
        }
        let because = self.members.because.take_if(|_| to.is_some());
        if let Some(from) = from {
            // The one that takes over is told what became of its last reply, and it is not again.
            let last = self.agents[from].mind.last.as_mut();
            if let Some(last) = last.filter(|last| because.is_some() && last.told) {
                last.reported = true;
            }
        }
        self.members.acts = to;
        let Some((id, i)) = holder else {
            return;
        };
        let giver = self.members.jobs[&id].of.expect("the outermost is code");
        let giver = self.members.jobs[&giver].who.clone();
        let job = self.members.jobs.get_mut(&id).expect("seen above");
        let again = match &mut job.doer {
            Doer::Agent { had_right, .. } => std::mem::replace(had_right, true),
            Doer::Code { .. } | Doer::Cli => unreachable!("they do not hold it themselves"),
        };
        let again = again && i != self.actor;
        let note = match &because {
            Some(because) => Some(because.note.clone()).filter(|note| !note.is_empty()),
            None if again => {
                let by = self.agents[self.actor].config.name.clone();
                let did = self.last_commands(self.actor, "Its last commands:");
                Some(format!(
                    "`{by}` held the right to act meanwhile.{did}\nYou hold the right to act \
                     again: look at the new screenshot before you go on."
                ))
            }
            None => None,
        };
        if let Some(note) = note {
            self.tell(Whom::Agent(i), note);
        }
        self.agents[i].mind.wakes();
        if self.is_live(i) {
            self.live_has_the_hand(!again);
        }
        let begun = std::mem::replace(&mut self.members.begun, true);
        match because {
            Some(because) if i != self.actor => self.move_right(i, because.why, because.detail),
            None if begun && i != self.actor => {
                let why = say!("actor.decided", by = giver);
                self.move_right(i, RightMoved::Handover, why);
            }
            _ if !begun => self.first_acts(i),
            _ => {}
        }
    }

    // ---- the agents at work ----

    /// Whether agent `i` may be asked at all: with members, only for the work it was given, or
    /// about a task that is over ([`Wake::TaskEnd`]). The Live agent is asked nothing: its session
    /// is told (`live/work.rs`).
    pub(in crate::session) fn may_be_asked(&self, i: usize) -> bool {
        !self.members.on() || !self.is_live(i) && (self.members.may_be_asked(i) || !self.live())
    }

    /// Whom agent `i` is told of, each with whether it may act: every other agent, or in a team
    /// those it works with as far as they know of each other ([`crate::member::Member::acquainted`])
    /// and the agents that no team names. The Live agent is no part of a task but where a team
    /// names it, and those who check are none for one whose own hand does without them.
    pub(in crate::session) fn others(&self, i: usize) -> Vec<(String, bool)> {
        let members = &self.members;
        let mut known = None;
        if members.on() {
            let teams = members.teams_of(i);
            // One behind the Live agent knows of nobody: Live says to it what it is to know.
            let known_to = |team: &&String| {
                let team = members.written.get(*team);
                team.is_some_and(AnyMember::acquainted)
            };
            let Some(team) = teams.iter().take_while(known_to).last() else {
                return Vec::new();
            };
            known = Some(members.acquainted(team));
        }
        let named = |name: &String| {
            let mut teams = members.written.values();
            teams.any(|team| team.members().contains(name))
        };
        let bindings = self
            .config
            .checks
            .iter()
            .flat_map(|plan| plan.bindings.values());
        let checks: Vec<_> = match self.by_shared_hand(i) {
            true => Vec::new(),
            false => bindings.flat_map(|asked| asked.agents()).collect(),
        };
        let agents = self.agents.iter().enumerate().filter(|(j, other)| {
            let name = &other.config.name;
            *j != i
                && !checks.contains(&name.as_str())
                && (other.config.live.is_none() || named(name))
                && (known.as_ref()).is_none_or(|known| known.contains(name) || !named(name))
        });
        let agents = agents.map(|(_, other)| (other.config.name.clone(), other.config.may_act));
        let teams = known.iter().flatten();
        let teams = teams.filter(|name| members.written.contains_key(*name));
        agents
            .chain(teams.map(|name| (name.clone(), true)))
            .collect()
    }

    /// A note of agent `i` for `to`, one it is told of; returns why it cannot be passed on.
    pub(in crate::session) fn notes_to(
        &mut self,
        i: usize,
        to: &str,
        text: String,
    ) -> Result<(), String> {
        let mut others = self.others(i).into_iter();
        if !others.any(|(name, _)| name == to) {
            return Err(format!("no other agent is called `{to}`"));
        }
        let from = self.agents[i].config.name.clone();
        let mut jobs = self.members.jobs.iter();
        if let Some((&id, job)) = jobs.find(|(_, job)| job.who == to) {
            if let Doer::Agent { i: to, .. } = job.doer
                && self.is_live(to)
            {
                const WHY: &str = "you decided this before a note that has come for you";
                self.take_back_from(to, WHY);
                self.live_hears_a_note();
            }
            let (by, instructs) = (By::Member(from), false);
            self.hears(
                id,
                Words {
                    text,
                    by,
                    instructs,
                },
            );
            return Ok(());
        }
        let agent = self.agents.iter().position(|agent| agent.config.name == to);
        let Some(j) = agent else {
            return Err(format!("`{to}` is not at work"));
        };
        // The one that acts looks on its own; anyone else only when a note wakes it.
        let wakes = j != self.actor && self.live();
        let note = Note {
            from: Some(from),
            at_once: wakes && self.agents[j].config.wake.contains(&Wake::Inbox),
            ..text.into()
        };
        self.tell(Whom::Agent(j), note);
        Ok(())
    }

    /// Agent `i` writes that `to`, one it is told of, is to go on in its place: the team that has
    /// both hears it. Returns whether there is one.
    pub(in crate::session) fn hands_over(&mut self, i: usize, to: &str) -> bool {
        let mut others = self.others(i).into_iter();
        let Some(id) = (self.members.work_of(i)).filter(|_| others.any(|x| x == (to.into(), true)))
        else {
            return false;
        };
        let up: Vec<u64> = self.members.up_from(id).collect();
        for pair in up.windows(2) {
            let (below, team) = (&self.members.jobs[&pair[0]], &self.members.jobs[&pair[1]]);
            let members = members_of(&team.who, &self.members.written, &self.members.live);
            let mut members = members.into_iter();
            if let Some(member) = members.find(|one| self.members.reaches(one, to)) {
                let who = self.agents[i].config.name.clone();
                let did = Did::HandsOver(member);
                below.told.event(Event { who, did });
                self.hear_first(pair[1]);
                return true;
            }
        }
        false
    }

    /// Agent `i`'s work comes to nothing for now, `what` says how: those it works for hear it, with
    /// what became of its last reply.
    pub(in crate::session) fn stalls(
        &mut self,
        i: usize,
        why: RightMoved,
        what: &Wording,
        stuck: bool,
    ) {
        let Some(id) = self.members.work_of(i) else {
            return;
        };
        let last = self.agents[i]
            .mind
            .last
            .as_ref()
            .filter(|last| !last.reported);
        let lines = last.map_or(Vec::new(), |last| self.lines(last));
        if let Some(last) = self.agents[i].mind.last.as_mut() {
            last.told = true;
        }
        let what = what.clone();
        self.happened(
            id,
            Did::Stalled {
                why,
                what,
                lines,
                stuck,
            },
        );
        self.hear_first(id);
    }

    /// Whether agent `i`, which does not act, is to look: at first, when it is told something,
    /// when its last reply was cut short, and when the screen has changed since it looked. One
    /// that was given the right to act with its work waits for it to come back.
    pub(in crate::session) fn is_to_look(&self, i: usize) -> bool {
        let agent = &self.agents[i];
        let wakes = agent.mind.next != When::Rest;
        let Some(id) = self.members.work_of(i) else {
            return wakes;
        };
        let Doer::Agent { with, looked, .. } = self.members.jobs[&id].doer else {
            unreachable!("the work of an agent");
        };
        match with {
            With::Looks => return wakes,
            With::RightToAct if agent.config.may_act => return false,
            _ => {}
        }
        let said = (self.task.as_ref()).is_some_and(|task| task.user.len() > agent.mind.seen_user);
        let cut = |last: &Last| {
            !last.reported && matches!(last.cut, Some(Cut::Steered | Cut::Lost | Cut::Taken))
        };
        let changed = self.world.changes.last_change();
        wakes || said || agent.mind.last.as_ref().is_some_and(cut) || changed > looked
    }

    /// What an agent with a part of the task is told of it, beside the task.
    pub(in crate::session) fn part_text(&self, i: usize) -> String {
        let Some(id) = self.members.work_of(i) else {
            return String::new();
        };
        let job = &self.members.jobs[&id];
        let Doer::Agent { part, with, .. } = &job.doer else {
            unreachable!("the work of an agent");
        };
        let instructed = &job.instructed;
        if *with == With::Looks {
            let what = part.as_ref();
            let what = what.map_or(String::new(), |part| {
                format!("What the others do of it now: {part}\n")
            });
            return what + &in_words(None, "", instructed);
        }
        in_words(
            part.as_deref(),
            "Write `done` as soon as your part is finished, with what came of it: others do the \
             rest.",
            instructed,
        )
    }

    /// The part agent `i` was given, when that is not the task itself, and what it was instructed
    /// since.
    pub(in crate::session) fn part_of(&self, i: usize) -> Option<(Option<&str>, &[String])> {
        let job = &self.members.jobs[&self.members.work_of(i)?];
        match &job.doer {
            Doer::Agent { part, .. } => Some((part.as_deref(), &job.instructed)),
            Doer::Code { .. } | Doer::Cli => None,
        }
    }

    /// Agent `i`, which has work and does not act, is asked over the newest frame.
    pub(in crate::session) fn looks_now(&mut self, i: usize) {
        let received = self.world.frame.as_ref().map(|frame| frame.received);
        let id = self.members.work_of(i);
        let job = id.and_then(|id| self.members.jobs.get_mut(&id));
        if let Some(Doer::Agent { looked, .. }) = job.map(|job| &mut job.doer) {
            *looked = received;
        }
    }

    /// A reply of agent `i`, which has work and does not act, was read to its end: `error` is why
    /// it failed, and `any` is whether it held a command. As often as ends a task that ends its
    /// work.
    pub(in crate::session) fn look_over(
        &mut self,
        i: usize,
        error: Option<&ra_model::Error>,
        any: bool,
    ) {
        let Some(id) = self.members.ends(i) else {
            return;
        };
        let ran = self.task_ran();
        let mind = &mut self.agents[i].mind;
        if any {
            return mind.retry.moved();
        }
        let trouble = error.map_or(Trouble::Nothing, trouble);
        let again = mind.retry.after(trouble, Who::Main, ran);
        let most = self.config.retry.in_a_row;
        if mind.retry.in_a_row() >= most {
            let why = match error {
                Some(error) => say!("end.no_answers", times = most, why = error.words()),
                None => say!("end.no_commands", times = most),
            };
            return self.work_ends(id, Done::no(why));
        }
        mind.next = When::Later {
            at: Instant::now() + again.wait,
            changed: None,
        };
        self.after(again.wait, Timer::Tick);
    }

    // ---- what happened ----

    /// Those who gave agent `i` its work, and those who gave them theirs, hear what it did.
    pub(in crate::session) fn agent_did(&mut self, i: usize, did: impl FnOnce() -> Did) {
        if let Some(id) = self.members.work_of(i) {
            self.happened(id, did());
        }
    }

    /// As [`Session::agent_did`], of a reply that is over: whoever hears of it may change who
    /// goes on, and nobody is asked before they have.
    pub(in crate::session) fn round_over(&mut self, i: usize, round: impl FnOnce() -> Did) {
        if let Some(id) = self.members.work_of(i) {
            self.happened(id, round());
            self.hear_first(id);
        }
    }

    /// Those whose code `id` is for, and its own, hear what happened before any who work for them are
    /// asked again: it may change what these are to do.
    fn hear_first(&mut self, id: u64) {
        for up in self.members.up_from(id).collect::<Vec<_>>() {
            let job = self.members.jobs.get_mut(&up).expect("it is under way");
            if let Doer::Code { tell, unheard, .. } = &mut job.doer {
                *unheard += 1;
                let _ = tell.send(Telling::Event);
            }
        }
    }

    /// Those who gave the work `id`, and those who gave them theirs, hear what its member did.
    pub(in crate::session) fn happened(&self, id: u64, did: Did) {
        self.members_know();
        let who = self.members.jobs[&id].who.clone();
        let event = Event { who, did };
        for up in self.members.up_from(id) {
            self.members.jobs[&up].told.event(event.clone());
        }
    }

    /// The members see the newest frame, unless it is hidden from the models.
    pub(in crate::session) fn members_see(&self) {
        let frame = self.world.frame.as_ref().filter(|frame| !frame.hidden);
        if let (true, Some(frame)) = (self.members.on(), frame) {
            self.members.shared.show(Screen {
                frame: frame.meta.frame_id,
                picture: frame.jpeg.clone(),
                changed: frame.meta.changed.clone(),
            });
        }
    }

    // ---- questions and the budget ----

    /// What an agent's request can cost at most, with the one to its backup model, to be set aside
    /// while it is out: nothing in a session with one model. `Err`: it is not made now. While
    /// others are out it waits for them when too little is left; alone it is made.
    pub(in crate::session) fn set_aside(
        &self,
        own: &Hedge,
        hedge: Option<&Hedge>,
    ) -> Result<Option<f64>, ()> {
        if !self.members.on() {
            return Ok(None);
        }
        let requests = std::iter::once(own).chain(hedge);
        let most: f64 = requests
            .filter_map(|one| Some(most_usd(one.model.prices()?, &one.request)))
            .sum();
        let made = !self.requests.costs() || self.is_left(Some(most));
        made.then_some(Some(most)).ok_or(())
    }

    pub(super) fn member_asks(
        &mut self,
        question: Question,
        ability: Arc<dyn Ability>,
        inquiry: Inquiry,
        frame: Option<FrameId>,
        kind: RequestKind,
    ) {
        let bills = ability.bills(&inquiry);
        let most: f64 = bills.iter().filter_map(|bill| bill.most).sum();
        if !self.is_left(Some(most)) {
            let _ = question.answer.send(Err(NoAnswer::Budget));
            return;
        }
        let put = Put {
            ability,
            inquiry,
            // On the books of the one that acts, as the session's own questions are.
            agents: vec![self.actor; bills.len()],
            basis: frame.or(self.newest_frame()).unwrap_or_default(),
            limit: None,
            purpose: Purpose::Member(Box::new(question)),
            step: Some((kind, None)),
        };
        self.put_question(put);
    }

    /// A member's question has its answers, or will have none.
    pub(in crate::session) fn member_answered(
        &mut self,
        question: Question,
        requests: BTreeMap<usize, Asked>,
        answers: Result<Vec<Answer>, Unanswered>,
    ) {
        self.question_over(&question, requests);
        // Whoever asked may have gone on without it.
        let _ = question.answer.send(answers.map_err(NoAnswer::from));
    }

    /// Nothing more comes of the requests of a member's question.
    pub(in crate::session) fn question_over(
        &mut self,
        question: &Question,
        requests: BTreeMap<usize, Asked>,
    ) {
        for request in requests.into_values() {
            let mut more = question.note();
            match request.over {
                Some((text, end)) => {
                    more["text"] = json!(text);
                    self.settle(&request.call, end, more);
                }
                // The others had settled it, or nobody waits for it any more.
                None => self.cut(&request.call, Stream::BrokenOff, None, more),
            }
        }
    }

    /// Breaks off the questions of members nobody waits for any more.
    pub(super) fn unwanted(&mut self, which: impl Fn(&Question) -> bool) {
        let which = |_, open: &Open| matches!(&open.purpose, Purpose::Member(q) if which(q));
        self.break_questions(which);
    }
}

impl Question {
    /// Of a step or a round that is not a member's code: it is in no job.
    pub(super) fn of_a_step(
        by: String,
        answer: oneshot::Sender<Result<Vec<Answer>, NoAnswer>>,
    ) -> Self {
        Self {
            job: NO_JOB,
            number: 0,
            by,
            answer,
        }
    }

    pub(super) fn is_of_a_step(&self) -> bool {
        self.job == NO_JOB
    }

    /// Whether it is such a one, that nobody waits for any more.
    pub(super) fn is_unwanted_step(&self) -> bool {
        self.is_of_a_step() && self.answer.is_closed()
    }

    /// What the record of a request for it holds beside the request's own.
    pub(in crate::session) fn note(&self) -> serde_json::Value {
        json!({"asked_by": self.by})
    }
}
