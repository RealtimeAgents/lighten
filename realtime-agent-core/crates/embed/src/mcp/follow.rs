//! A task followed from outside, as from a terminal: its steps as they come, its open question put
//! to the user at the client, more words for it, and how the session stands.
//!
//! A question goes to a client by the protocol's own way to ask the user behind it
//! (`elicitation/create`), and only while the client follows the task and says that it may
//! (`ask_user`). It is on the screen all the while. Nothing shows who answers at a client: a no
//! counts, as it lets nothing happen, but a yes only where the user has said in the app that a
//! terminal speaks for them ([`super::Mcp::terminal_answers`]). An answer that counts goes the way of
//! the shell's own events, through the gate and to the core as if it had been given on the screen,
//! and the first one stands.

use std::collections::{BTreeSet, VecDeque};

use rmcp::model::{
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationSchema,
    MetaObject, RequestMetaObject, ServerRequest,
};
use rmcp::service::{Peer, PeerRequestOptions};
use rmcp::{RoleServer, model::ClientResult};
use serde_json::Value;

use ra_core::{Progress, Said, Standing, Step};
use ra_protocol::{About, PauseAnswer, PauseAnswered, Persistent, PolicyAnswer, PolicyAnswered};

use super::*;
use crate::{AnswerName, ShellEvent};

/// How many steps are kept, for a client that begins to follow late or reads slowly.
const STEPS: usize = 2000;
/// The field of the form that asks for words.
const WORDS: &str = "answer";
/// Fields of a question's `_meta`, for the command in a terminal: what is asked (`may_it`, `goes_on`, `what`,
/// `policy`), and whether a yes counts there.
const ASKS: &str = "lighten/asks";
const YES_COUNTS: &str = "lighten/yes_counts";

#[derive(Default)]
pub(crate) struct Followed {
    /// The last steps of the session's tasks, each with its number, counted from 1.
    steps: VecDeque<(u64, Progress)>,
    last: u64,
    pub(super) open: Option<Open>,
    /// The tasks that clients gave.
    pub(super) given: BTreeSet<u64>,
    /// The task Persistent was turned on for: it goes off again at that task's end.
    persistent_for: Option<u64>,
    /// How the session stands, as the core last said, and how often it has.
    standing: Option<Standing>,
    told: u64,
}

/// The question the user is asked now, by the number of the step that asked it.
#[derive(Clone)]
pub(super) struct Open {
    pub(super) number: u64,
    pub(super) task: u64,
    pub(super) question: Question,
    pub(super) text: String,
    /// What an action is about ([`facts`]). For the user alone: one who answers at a client may see no card.
    facts: String,
}

#[derive(Clone)]
pub(super) enum Question {
    /// Whether an action goes, a job begins, or a command-line agent has leave: by its id.
    MayIt(String),
    /// Something to be answered in words.
    What,
    /// Whether a paused task goes on or ends: by the pause's number.
    GoesOn(u64),
    /// Whether a policy is written, by the question's number. Whether one is kept is asked on the
    /// screen alone: that question may stand for days.
    Policy(u64),
}

impl Followed {
    /// Keeps a step. Returns whether Persistent goes off with it.
    pub(crate) fn step(&mut self, progress: &Progress) -> bool {
        // How a policy stands comes every second and is old by the next: it would push out what
        // happened. What is remembered of the user, or was, is told to them alone.
        if let Step::PolicyShows(_) | Step::Memory { .. } | Step::MemoryOver { .. } = progress.step
        {
            return false;
        }
        self.last += 1;
        if self.steps.len() == STEPS {
            self.steps.pop_front();
        }
        self.steps.push_back((self.last, progress.clone()));
        let opened = |question, text: &str| {
            Some(Open {
                number: self.last,
                task: progress.task,
                question,
                text: text.into(),
                facts: String::new(),
            })
        };
        let open = self.open.as_ref();
        match &progress.step {
            Step::Confirm {
                action_id,
                state: ConfirmationState::Shown,
                text,
                about,
                ..
            } => {
                let open = opened(Question::MayIt(action_id.clone()), text);
                let facts = facts(about.as_deref());
                self.open = open.map(|open| Open { facts, ..open });
            }
            Step::Ask { text } => self.open = opened(Question::What, text),
            Step::Pause { pause, text, .. } => {
                let text = format!("Paused: {text} Does it go on? No ends the task.");
                self.open = opened(Question::GoesOn(*pause), &text);
            }
            Step::PolicyAsk { question, text, .. } => {
                let text = format!(
                    "This is too fast to do step by step. Write a policy for it? It would: {text}"
                );
                self.open = opened(Question::Policy(*question), &text);
            }
            Step::PolicyAnswered { question, .. }
                if open.is_some_and(
                    |open| matches!(&open.question, Question::Policy(number) if number == question),
                ) =>
            {
                self.open = None;
            }
            Step::Confirm { action_id, .. }
                if open.is_some_and(
                    |open| matches!(&open.question, Question::MayIt(id) if id == action_id),
                ) =>
            {
                self.open = None;
            }
            Step::User { .. } if open.is_some_and(|o| matches!(o.question, Question::What)) => {
                self.open = None;
            }
            Step::Resume {} | Step::End { .. } if open.is_some_and(|o| o.task == progress.task) => {
                self.open = None;
            }
            _ => {}
        }
        let over = matches!(progress.step, Step::End { .. });
        over && self
            .persistent_for
            .take_if(|task| *task == progress.task)
            .is_some()
    }

    pub(crate) fn stands(&mut self, standing: &Standing) {
        self.standing = Some(standing.clone());
        self.told += 1;
    }

    /// How the session stands, as the core last said.
    pub(crate) fn standing(&self) -> Option<Standing> {
        self.standing.clone()
    }

    /// The task followed when none is named: the one of the newest step.
    fn newest(&self) -> Option<u64> {
        self.steps.back().map(|(_, step)| step.task)
    }

    /// The steps of `task` after the one numbered `after`, and whether it has ended.
    fn since(&self, task: u64, after: u64) -> (Vec<Value>, bool) {
        let of_task = || self.steps.iter().filter(|(_, step)| step.task == task);
        let new = of_task().filter(|(number, _)| *number > after);
        let steps = new.map(|(number, step)| {
            let mut step = serde_json::to_value(step).expect("a step is JSON");
            step["n"] = json!(number);
            step
        });
        let over = of_task().any(|(_, step)| matches!(step.step, Step::End { .. }));
        (steps.collect(), over)
    }
}

/// Follows `task`, or the newest one: its steps after the one numbered `after`, at once when there
/// are, or as soon as one comes, for up to `wait` seconds. With `asks`, the client whose user is to
/// be asked the open question: until that is over, or the task goes on meanwhile.
pub(super) async fn task_steps(
    inner: &Arc<Inner>,
    connection: u64,
    (task, after, wait): (Option<u64>, u64, f64),
    asks: Option<&Peer<RoleServer>>,
) -> Content {
    let deadline = Instant::now() + Duration::from_secs_f64(wait.min(LONGEST_WAIT.as_secs_f64()));
    // How it ended, for when its steps have been pushed out by later ones.
    let mut ended = None;
    if let Some(task) = task {
        // Its first step may still be on its way: the core knows it before.
        let known = ask_core(inner, |answer| Outside::Task {
            task: Some(task),
            answer,
        });
        let Some(report) = known.await? else {
            return Err(no_task(task));
        };
        ended = end_of(&report);
    }
    let mut put_here = false;
    loop {
        let woken = inner.wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        let (task, (steps, over), open, asking, ends) = {
            let mut state = inner.lock();
            let followed = &state.mcp.followed;
            let Some(task) = task.or_else(|| followed.newest()) else {
                return Err(
                    "No task has begun since the app started its session: run_task starts one."
                        .into(),
                );
            };
            let client = state.mcp.clients.get(&connection);
            let was = client.and_then(|client| client.put);
            let asking = client.is_some_and(|client| client.asking);
            let open = followed.open.clone();
            let (steps, over) = followed.since(task, after);
            // One that is over is taken back at the client first.
            let ends = asking && open.as_ref().map(|open| open.number) != was;
            let open = open.filter(|open| open.task == task && was != Some(open.number));
            if !state
                .mcp
                .may_know(connection, task, over || ended.is_some())
            {
                return Err(not_told(task));
            }
            // Words count only from one that may speak to the task at all.
            let speaks = state.mcp.may_speak_to(connection, task);
            let open = open.filter(|open| speaks || !matches!(open.question, Question::What));
            (task, (steps, over), open, asking, ends)
        };
        if ends {
            woken.await;
            continue;
        }
        if !over && let Some(end) = &ended {
            let mut end = end.clone();
            // Its own step is gone, or still on its way here: this is the one after those told.
            let last = after + 1;
            end["n"] = json!(last);
            let told = json!({"task_id": task, "steps": [end], "last": last, "over": true});
            return Ok(vec![text_part(&told.to_string())]);
        }
        if steps.is_empty()
            && let (Some(open), Some(peer)) = (open, asks)
        {
            put_here = true;
            is_asked(inner, connection, Some(open.number));
            let (inner, peer) = (inner.clone(), peer.clone());
            tokio::spawn(async move { put(&inner, connection, &peer, open).await });
            continue;
        }
        let waits = asking && put_here;
        if !steps.is_empty() || over || Instant::now() >= deadline && !waits {
            let last = steps.last().map_or(json!(after), |step| step["n"].clone());
            let told = json!({"task_id": task, "steps": steps, "last": last, "over": over});
            return Ok(vec![text_part(&told.to_string())]);
        }
        match waits {
            true => woken.await,
            false => drop(tokio::time::timeout_at(deadline, woken).await),
        }
    }
}

/// The last step of a task that is over, as far as the core still knows it.
fn end_of(report: &TaskReport) -> Option<Value> {
    let phase = match report.phase {
        TaskPhase::Done => "done",
        TaskPhase::Failed => "failed",
        TaskPhase::Stopped(_) => "stopped",
        TaskPhase::Running | TaskPhase::WaitingUser | TaskPhase::Paused(_) => return None,
    };
    let text = report.ended_with.as_deref().unwrap_or_default();
    Some(json!({"task": report.id, "step": "end", "phase": phase, "text": text, "ms": report.ms}))
}

/// Whom what goes out is for and the whole of it, and the names of what is deleted, as the card has them.
fn facts(about: Option<&About>) -> String {
    let Some(about) = about else {
        return String::new();
    };
    let more = (about.more).map_or(String::new(), |more| format!(" and {more} more"));
    let what = Some(about.what.join(", ") + &more).filter(|_| !about.what.is_empty());
    let all = [
        ("To", about.to.as_deref()),
        ("It says", about.sends.as_deref()),
        ("It is about", what.as_deref()),
    ];
    let said = |(name, said): (&str, Option<&str>)| Some(format!("\n\n{name}: {}", said?));
    all.into_iter().filter_map(said).collect()
}

/// The user at the client is asked the question of this number from now on, or none any more.
fn is_asked(inner: &Inner, connection: u64, number: Option<u64>) {
    let mut state = inner.lock();
    if let Some(client) = state.mcp.clients.get_mut(&connection) {
        client.asking = number.is_some();
        client.put = number.or(client.put);
    }
    drop(state);
    inner.wake.notify_waiters();
}

/// Puts the open question to the user at the client, until they answer there or it is over.
async fn put(inner: &Arc<Inner>, connection: u64, peer: &Peer<RoleServer>, open: Open) {
    let form = ElicitationSchema::builder();
    // A yes or a no is all there is to the others.
    let (form, asks) = match open.question {
        Question::What => (form.required_string(WORDS), "what"),
        Question::MayIt(_) => (form, "may_it"),
        Question::GoesOn(_) => (form, "goes_on"),
        Question::Policy(..) => (form, "policy"),
    };
    let yes_counts = inner.lock().mcp.terminal_answers;
    let mut message = open.text.clone() + &open.facts;
    if !yes_counts && asks != "what" {
        message.push_str("\n\nA no counts here at once. A yes is given on the app's screen only.");
    }
    let mut meta = MetaObject::new();
    meta.insert(ASKS.into(), json!(asks));
    meta.insert(YES_COUNTS.into(), json!(yes_counts));
    let question = ElicitRequest::new(ElicitRequestParams::FormElicitationParams {
        meta: Some(RequestMetaObject(meta)),
        message,
        requested_schema: form.build().expect("the form has no field but the one"),
    });
    let sent = peer
        .send_cancellable_request(
            ServerRequest::ElicitRequest(question),
            PeerRequestOptions::no_options(),
        )
        .await;
    if let Ok(mut sent) = sent {
        let over = |state: &State| {
            let now = state.mcp.followed.open.as_ref();
            now.is_none_or(|now| now.number != open.number)
        };
        let answer = tokio::select! {
            answer = &mut sent.rx => Some(answer),
            () = lasts(inner, &over) => None,
        };
        match answer {
            Some(Ok(Ok(ClientResult::ElicitResult(result)))) => {
                answered_there(inner, connection, open, result);
            }
            // The client cannot ask, or is gone: the question stays on the screen.
            Some(_) => {}
            None => {
                let why = "it was answered on the screen, or is over";
                let _ = sent.cancel(Some(why.into())).await;
            }
        }
    }
    is_asked(inner, connection, None);
}

/// Waits until `over` holds, however long.
async fn lasts(inner: &Inner, over: &impl Fn(&State) -> bool) {
    while !until(inner, Instant::now() + LONGEST_WAIT, over).await {}
}

/// A word on the open question, given at the client: where it counts, as if given on the screen.
/// Any other leaves the question there: a yes nobody vouches for, neither a yes nor a no, a refusal
/// to say something in words.
fn answered_there(inner: &Arc<Inner>, connection: u64, open: Open, result: ElicitResult) {
    let yes = match result.action {
        ElicitationAction::Accept => true,
        ElicitationAction::Decline => false,
        _ => return,
    };
    let (client, counts, still, typed) = {
        let state = inner.lock();
        let mcp = &state.mcp;
        let now = mcp.followed.open.as_ref();
        let still = now.is_some_and(|now| now.number == open.number);
        let counts = match open.question {
            Question::What => mcp.may_speak_to(connection, open.task),
            Question::MayIt(_) | Question::GoesOn(_) | Question::Policy(..) => {
                !yes || mcp.terminal_answers
            }
        };
        (mcp.name(connection), counts, still, mcp.typed(connection))
    };
    if !counts || !still {
        return;
    }
    let answered = |said: Value| {
        let record = json!({"kind": "mcp", "event": "answer", "client": client,
                            "question": open.text, "answer": said});
        self::record(inner, record);
    };
    let event = match open.question {
        Question::MayIt(action_id) => {
            let answer = if yes { AnswerName::Yes } else { AnswerName::No };
            ShellEvent::ConfirmAnswered { action_id, answer }
        }
        Question::GoesOn(pause) => {
            let answer = match yes {
                true => PauseAnswer::Continue,
                false => PauseAnswer::End,
            };
            ShellEvent::PauseAnswered(PauseAnswered { pause, answer })
        }
        Question::Policy(question) => {
            let answer = match yes {
                true => PolicyAnswer::Write,
                false => PolicyAnswer::NotNow,
            };
            ShellEvent::PolicyAnswered(PolicyAnswered {
                question,
                answer,
                policy: None,
            })
        }
        Question::What => {
            let content = result.content.unwrap_or_default();
            let text = content[WORDS].as_str().unwrap_or_default().trim();
            if !yes || text.is_empty() {
                return;
            }
            answered(json!(text));
            if typed {
                return inner.typed_for(open.task, text.into());
            }
            // What comes of it shows in the task's steps, or no session is there to hear it.
            let _ = asks_core(inner, |answer| Outside::Say {
                client: client.clone(),
                task: open.task,
                text: text.into(),
                answer,
            });
            return;
        }
    };
    answered(json!(yes));
    // Before the action it lets go: the shell holds one back that it knows of no yes for.
    if let ShellEvent::ConfirmAnswered { action_id, .. } = &event {
        let action_id = action_id.clone();
        let state = inner.lock();
        inner.tell_shell(&state, ShellCommand::EndConfirm { action_id, yes });
    }
    inner.event(event, Bytes::new());
}

/// More words for the task under way. A client's words go only to a task that a client gave, and as a
/// client's; those that count as the user's go to theirs too, as if typed in the app.
pub(super) async fn say(inner: &Arc<Inner>, connection: u64, text: &str) -> Content {
    let now = ask_core(inner, |answer| Outside::Task { task: None, answer }).await?;
    let Some(now) = now else {
        return Err("Not said: no task is under way. run_task starts one.".into());
    };
    let (client, may, typed) = {
        let state = inner.lock();
        let may = state.mcp.may_speak_to(connection, now.id);
        (state.mcp.name(connection), may, state.mcp.typed(connection))
    };
    if !may {
        return Err(format!(
            "Not said: the user gave the task under way (task {}) in the app, and it hears only \
             them.",
            now.id
        ));
    }
    let id = now.id;
    record(
        inner,
        json!({"kind": "mcp", "event": "say", "client": client, "task": id, "text": text}),
    );
    if typed {
        inner.typed_for(id, text.into());
        return Ok(vec![text_part(&format!("Task {id} was told."))]);
    }
    let says = |answer| Outside::Say {
        client,
        task: id,
        text: text.into(),
        answer,
    };
    Ok(vec![text_part(&match ask_core(inner, says).await? {
        Said::Told => format!("Task {id} was told."),
        Said::Kept => format!(
            "Task {id} is paused, and only the user lets it go on, with Continue in the app: \
             nothing goes on by this. Your words are kept, and it hears them when it does."
        ),
        Said::Over => return Err(format!("Not said: task {id} is over.")),
    })])
}

/// The user lets the paused task go on, from where they typed it.
pub(super) fn go_on(inner: &Arc<Inner>) -> Content {
    let paused = inner.lock().mcp.followed.open.clone();
    let Some((pause, task)) = paused.and_then(|open| match open.question {
        Question::GoesOn(pause) => Some((pause, open.task)),
        _ => None,
    }) else {
        return Err("No task is paused.".into());
    };
    let answer = PauseAnswer::Continue;
    inner.event(
        ShellEvent::PauseAnswered(PauseAnswered { pause, answer }),
        Bytes::new(),
    );
    Ok(vec![text_part(&format!("Task {task} goes on."))])
}

/// How the session stands, as JSON.
pub(super) async fn status(inner: &Arc<Inner>) -> Content {
    let now = ask_core(inner, |answer| Outside::Task { task: None, answer }).await?;
    let state = inner.lock();
    let Some(standing) = &state.mcp.followed.standing else {
        return Err("The app's session is still starting: try again in a moment.".into());
    };
    let mut told = serde_json::to_value(standing).expect("how it stands is JSON");
    if let Some(now) = now.filter(|_| !told["task"].is_null()) {
        told["task"]["text"] = json!(now.text);
        told["task"]["ms"] = json!(now.ms);
    }
    told["stopped"] = json!(state.gate.stopped());
    told["terminal_answers"] = json!(state.mcp.terminal_answers);
    told["client"] = json!(state.mcp.driver.map(|driver| state.mcp.name(driver)));
    told["records"] = json!(inner.records_file);
    Ok(vec![text_part(&told.to_string())])
}

/// Turns Persistent on for the task about to be given, as its menu item does. Returns whether it
/// was off, or why it cannot be on.
pub(super) async fn persistent_on(inner: &Arc<Inner>) -> Result<bool, String> {
    let before = {
        let state = inner.lock();
        if state.persistent {
            return Ok(false);
        }
        state.mcp.followed.told
    };
    inner.event(
        ShellEvent::Persistent(Persistent { on: true }),
        Bytes::new(),
    );
    // The core says how things stand once it is on, and also when it will not be.
    let told = |state: &State| state.mcp.followed.told > before;
    until(inner, Instant::now() + LONGEST_WAIT, &told).await;
    let state = inner.lock();
    let persistent = state.mcp.followed.standing.as_ref();
    match persistent.map(|standing| &standing.persistent) {
        Some(switch) if !switch.on => Err(format!(
            "Persistent cannot be turned on: {}",
            switch
                .why_not
                .as_deref()
                .unwrap_or("the app does not say why.")
        )),
        _ => Ok(true),
    }
}

/// What came of a task given with Persistent on for it alone.
pub(super) fn persistent_until_the_end_of(inner: &Inner, task: Option<u64>) {
    match task {
        Some(_) => inner.lock().mcp.followed.persistent_for = task,
        None => inner.event(
            ShellEvent::Persistent(Persistent { on: false }),
            Bytes::new(),
        ),
    }
}
