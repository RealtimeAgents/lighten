//! The tasks of the sessions so far, read out of the records that [`crate::Records`] writes: a file a
//! session, `session-TIME.jsonl` or `session-TIME-2.jsonl` after the second since 1970 in which it
//! began, one JSON object a line, whose `core_ms` counts from the session's start. Which task each is of
//! says [`Told`]. Whoever lists tasks, shows one or reports on one asks here, and knows no field of a record.
//! A list is told from the sessions' summaries (`past/summary.rs`), which are made here too.
//! (`tools/summarize.py` reads them by itself: also those of other versions.)

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::ops::Deref;
use std::path::Path;
use std::time::SystemTime;

use ra_words::Wording;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::records::{Told, is_being_written};

mod summary;

/// Which task of which session: `session-1765954800.jsonl#2`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Id {
    /// The name of its session's file.
    pub session: String,
    /// Its number in there.
    pub task: u64,
}

impl Id {
    /// None for a text that names no session's file, whatever other file it may name.
    pub fn read(text: &str) -> Option<Self> {
        let (session, task) = text.split_once('#')?;
        began(session)?;
        Some(Self {
            session: session.into(),
            task: task.parse().ok()?,
        })
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.session, self.task)
    }
}

/// How a task came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Its model said that it was done.
    Done,
    /// Its model gave it up, or it had no more to spend.
    Failed,
    /// Somebody or something ended it before, a limit for one; or it never ended: another task took its
    /// place, or its session was over.
    Stopped,
    /// The user said no to what they were asked last. Whatever its model says of it then: what it was for
    /// was not done for want of their yes, and nothing failed.
    Denied,
    /// The same, where they gave no answer in time, nor said anything since.
    Unanswered,
    /// It has not ended, and its session goes on.
    Running,
}

/// A task as a list has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    /// What was to be done, in the words it was given in.
    pub text: String,
    pub outcome: Outcome,
    /// What was said at its end, which may be nothing. None for one that has no end.
    pub answer: Option<Wording>,
    /// When it began, in seconds since 1970.
    pub started: f64,
    /// How long it took: to its end, or without one to the next task's start or the session's last record.
    pub seconds: f64,
    /// How much of that it waited for the user's answers.
    pub waited_s: f64,
    /// What its requests cost, also those that ended after it. None where no provider said.
    pub cost_usd: Option<f64>,
    pub tokens: Option<Tokens>,
    /// Who did it; none in records from before there were teams.
    pub team: Option<Team>,
    /// How often its models were asked; none before its end.
    pub rounds: Option<u64>,
    /// Those that worked on it, as the configuration calls them; none before its end.
    pub models: Vec<String>,
}

/// How many went out and came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    /// Its file's name.
    pub name: String,
    /// In English; none before the task's end.
    pub title: Option<String>,
}

/// A task with all that happened in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Whole {
    pub task: Task,
    /// In the order they happened.
    pub steps: Vec<Step>,
    pub agents: Vec<Agent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// In seconds after the task's start.
    pub at_s: f64,
    pub what: Happened,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Happened {
    /// The model told the user something.
    Said(String),
    /// It asked them something in words.
    Question(String),
    /// What the user said while it ran.
    User(String),
    Action(Action),
    Confirm(Confirm),
    Policy(Policy),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub id: String,
    /// What it acts on; empty where the model did not write that.
    pub text: String,
    /// The line the model wrote.
    pub line: String,
    /// What became of it, in the protocol's words, and why; none when no receipt came.
    pub status: Option<String>,
    pub reason: Option<String>,
    /// Whether the screen changed after it, where that is known.
    pub changed: Option<bool>,
    /// What was different after it, as the model was told.
    pub effect: Option<String>,
    /// The task's end took it back: it did not fail, whatever the reason.
    pub by_end: bool,
}

/// A question to the user before an action. One that is put twice, by the model and then by the app's own
/// rule, is one.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    /// The action's id.
    pub action: String,
    pub text: String,
    /// The state it came to, in the protocol's words: `shown` when it had no answer.
    pub answer: String,
    /// Who had it asked, in the protocol's words.
    pub by: String,
    /// What the action would have done, as the protocol has it; only the app's own rule knows that.
    pub about: Option<Value>,
}

/// What became of a policy that acts for the task ([`crate::Step::Policy`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub event: String,
    pub revision: u64,
    pub version: Option<u64>,
    pub was: Option<u64>,
    pub means: Option<[f64; 2]>,
    pub detail: String,
    pub score: Option<f64>,
}

/// One agent's part of a task.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub name: String,
    /// None for one of a team that says the next step itself, which has a title.
    pub model: Option<String>,
    pub title: Option<String>,
    /// How long it was the one that acts, and how many requests it made; none before the task's end.
    pub ms: Option<f64>,
    pub requests: Option<u64>,
    /// What its requests cost, counted as the task's are: all the agents' together are the task's.
    pub cost_usd: Option<f64>,
}

/// What a session was that had one task to do.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    /// The task's words as the records have them, without a password that was in them.
    pub text: Option<String>,
    /// Whether its model said that it was done; none when it has no end.
    pub done: Option<bool>,
    /// How many actions ended each way, in the protocol's words; `no_result` for those whose end had not
    /// come when the session was over.
    pub actions: BTreeMap<String, u64>,
    pub time: Option<Time>,
    /// None when the session was over before the task was.
    pub agents: Option<Vec<Agent>>,
}

/// What a task's time went to. The parts and the rules are those of `tools/summarize.py`, which says why each
/// ends where it does.
#[derive(Debug, Clone, PartialEq)]
pub struct Time {
    /// All of them together are the time from the task's start to its end.
    pub ms_by_part: BTreeMap<Part, f64>,
    /// The longest stretch of one part other than acting; none when there was none.
    pub longest_pause: Option<Pause>,
}

/// In the order that takes a moment several hold at once (a hedge beside its request, a question inside its
/// action's time): nothing counts twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Confirmation,
    Question,
    RightToAct,
    Acting,
    Model,
    Settle,
    Rest,
}

const PARTS: [Part; 7] = [
    Part::Confirmation,
    Part::Question,
    Part::RightToAct,
    Part::Acting,
    Part::Model,
    Part::Settle,
    Part::Rest,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pause {
    pub part: Part,
    pub ms: f64,
    /// When it began, after the task did.
    pub from_ms: f64,
}

/// The tasks of all sessions with records in `folder`, the newest first; an operation, such as an instant
/// command, is none. Records without a summary are read once a task of theirs may be the next: whoever wants
/// the last few does not wait for all. `written` is the file that the caller's own session writes.
pub fn tasks(folder: &Path, written: Option<&Path>) -> impl Iterator<Item = Task> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut sessions: Vec<_> = files
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let began = began(&name)?;
            // Asked of the file: on Windows its folder knows it only once it is closed.
            let last = file.path().metadata().ok()?.modified().ok()?;
            let last = last.duration_since(SystemTime::UNIX_EPOCH).ok()?;
            Some((last.as_secs_f64(), began, name))
        })
        .collect();
    sessions.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Those read that are still to be given, the newest last.
    let mut read: Vec<Task> = Vec::new();
    std::iter::from_fn(move || {
        // Sessions go on beside each other, a browser's job for one: what was last written to before this
        // task began has none that is newer.
        while let Some((_, began, name)) =
            sessions.pop_if(|(last, ..)| read.last().is_none_or(|task| task.started <= *last))
        {
            let file = folder.join(&name);
            if let Some(mut tasks) = summary::tasks(&file, began, written) {
                stopped_with_it(&mut tasks, &file, written);
                read.extend(tasks);
            }
            read.sort_by(|a, b| a.started.total_cmp(&b.started));
        }
        read.pop()
    })
}

/// The task `id` of those; none when there is none.
pub fn whole(folder: &Path, id: &Id, written: Option<&Path>) -> Option<Whole> {
    let file = folder.join(&id.session);
    let text = std::fs::read_to_string(&file).ok()?;
    let mut tasks = tasks_of(&id.session, began(&id.session)?, &text);
    stopped_with_it(&mut tasks, &file, written);
    let task = tasks.into_iter().find(|task| task.id == *id)?;
    let records = read(&text, |_| true);
    Some(Whole {
        task,
        steps: steps(&records, id.task),
        agents: agents(&records, id.task),
    })
}

/// What the records `text` of a session say of its last task, and of all its actions.
pub fn run(text: &str) -> Run {
    let records = read(text, |_| true);
    let mut run = Run {
        time: time(&records),
        ..Run::default()
    };
    for record in &records {
        if begins_task(record) {
            run.text = string(&record["text"]);
        } else if ends_task(record) {
            run.done = record["ok"].as_bool();
        } else if is(record, "task", "agents") {
            let task = record["task"].as_u64();
            run.agents = task.map(|task| agents(&records, task));
        } else if record["kind"] == "action" {
            let status = record["status"].as_str().unwrap_or("no_result");
            *run.actions.entry(status.into()).or_default() += 1;
        }
    }
    run
}

/// When the session of a file began; none for a file that is none of its.
fn began(name: &str) -> Option<f64> {
    let middle = name.strip_prefix("session-")?.strip_suffix(".jsonl")?;
    let mut parts = middle.split('-');
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let began = parts.next().filter(|part| digits(part))?;
    let more = parts.next();
    (more.is_none_or(digits) && parts.next().is_none()).then(|| began.parse().ok())?
}

/// Whether a session writes this file now: the caller's own, or another beside it, such as a browser job's.
fn is_live(file: &Path, written: Option<&Path>) -> bool {
    let own = written.is_some_and(|written| written.file_name() == file.file_name());
    own || is_being_written(file)
}

/// A record, and the task or operation it is of.
struct Record {
    of: Option<u64>,
    record: Value,
}

impl Deref for Record {
    type Target = Value;

    fn deref(&self) -> &Value {
        &self.record
    }
}

/// Of the records `text` those in the lines that are `needed`.
fn read(text: &str, needed: impl Fn(&str) -> bool) -> Vec<Record> {
    let told = Told::read(text);
    let lines = told
        .lines
        .iter()
        .map(|line| (line.of, &text[line.at.clone()]));
    let read = lines
        .filter(|(_, line)| needed(line))
        .filter_map(|(of, line)| {
            let record = serde_json::from_str(line).ok()?;
            Some(Record { of, record })
        });
    let mut records: Vec<Record> = read.collect();
    // One that names a task is of that, also where a file from before has it out of its order.
    let begun = records.iter().filter(|record| begins_task(record));
    let begun: BTreeSet<u64> = begun.filter_map(|start| start["task"].as_u64()).collect();
    for record in &mut records {
        let named = record["task"].as_u64();
        record.of = named.filter(|task| begun.contains(task)).or(record.of);
    }
    records
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

fn is(record: &Value, kind: &str, event: &str) -> bool {
    record["kind"] == kind && record["event"] == event
}

/// Whether what a record begins or ends is an operation and no task ([`crate::What`]).
fn is_operation(record: &Value) -> bool {
    record["what"] == "operation"
}

fn begins_task(record: &Value) -> bool {
    is(record, "task", "start") && !is_operation(record)
}

/// An operation from before the task may end after its start.
fn ends_task(record: &Value) -> bool {
    is(record, "task", "end") && !is_operation(record)
}

/// The models' replies, each with the task it was for.
fn replies(records: &[Record]) -> impl Iterator<Item = (u64, &Record)> {
    let replies = records.iter().filter(|record| record["kind"] == "model");
    replies.filter_map(|record| Some((record.of?, record)))
}

/// Where the session that writes `file` is over, the last of its tasks is not running, though it has no end.
fn stopped_with_it(tasks: &mut [Task], file: &Path, written: Option<&Path>) {
    if let Some(last) = tasks.last_mut()
        && last.outcome == Outcome::Running
        && !is_live(file, written)
    {
        last.outcome = Outcome::Stopped;
    }
}

/// The tasks of one session, the oldest first. The last is running where it has no end: whether the session
/// still does is for [`stopped_with_it`].
fn tasks_of(session: &str, began: f64, text: &str) -> Vec<Task> {
    /// One that is being read, with times on the session's clock.
    struct Reading {
        task: Task,
        from: f64,
        /// When it ended, once it has.
        end: Option<f64>,
        /// What it lacks when the user's last answer was no yes: they said no, or nothing in time.
        refused: Option<Outcome>,
        /// How long it waited for the user's answers, and since when it does.
        waited: f64,
        asked: Option<f64>,
    }
    impl Reading {
        fn hears(&mut self, ms: f64) {
            self.waited += self.asked.take().map_or(0.0, |asked| ms - asked);
        }
    }
    // A long session has far more lines than these. The core writes them without a space between.
    let needed = [
        r#""kind":"task""#,
        r#""kind":"model""#,
        r#""kind":"run""#,
        r#""confirmation""#,
        r#""waiting_user""#,
    ];
    let records = read(text, |line| needed.iter().any(|what| line.contains(what)));
    let mut tasks: Vec<Reading> = Vec::new();
    let run = records.iter().find(|record| record["kind"] == "run");
    let in_use = run.and_then(|run| {
        // Older records have one name for Live beside this one.
        string(&run["team"]["name"]).or_else(|| string(&run["team"]["normal"]["name"]))
    });
    for record in &records {
        let ms = number(&record["core_ms"]);
        let message = &record["message"];
        let its = (tasks.iter_mut()).rfind(|one| Some(one.task.id.task) == record.of);
        if begins_task(record) {
            tasks.push(Reading {
                task: Task {
                    id: Id {
                        session: session.into(),
                        task: record.of.unwrap_or(0),
                    },
                    text: string(&record["text"]).unwrap_or_default(),
                    outcome: Outcome::Stopped,
                    answer: None,
                    started: began + ms / 1000.0,
                    seconds: 0.0,
                    waited_s: 0.0,
                    cost_usd: None,
                    tokens: None,
                    team: in_use.clone().map(|name| Team { name, title: None }),
                    rounds: None,
                    models: Vec::new(),
                },
                from: ms,
                end: None,
                refused: None,
                waited: 0.0,
                asked: None,
            });
        } else if is(record, "task", "agents") {
            // The core's books of it, written once it is over.
            if let Some(Reading { task, .. }) = its {
                task.rounds = record["rounds"].as_u64();
                let agents = record["agents"].as_array().into_iter().flatten();
                for model in agents.filter_map(|agent| string(&agent["model"])) {
                    if !task.models.contains(&model) {
                        task.models.push(model);
                    }
                }
                if let Some(name) = string(&record["team"]["name"]) {
                    let title = string(&record["team"]["title"]);
                    task.team = Some(Team { name, title });
                }
            }
        } else if record["kind"] == "shell" && message["type"] == "confirmation" {
            if let Some(task) = its {
                match message["state"].as_str() {
                    None | Some("shown") => _ = task.asked.get_or_insert(ms),
                    Some(_) => task.hears(ms),
                }
                task.refused = match message["state"].as_str() {
                    Some("no") => Some(Outcome::Denied),
                    Some("timed_out") => Some(Outcome::Unanswered),
                    _ => None,
                };
            }
        } else if message["state"] == "waiting_user" {
            // It asked in words: what the user says next is the answer.
            if let Some(task) = its {
                task.asked.get_or_insert(ms);
            }
        } else if is(record, "task", "user") {
            if let Some(task) = its {
                task.hears(ms);
                // What they say in words after a question that ran out is their answer to it.
                task.refused = (task.refused).filter(|refused| *refused != Outcome::Unanswered);
            }
        } else if ends_task(record)
            && let Some(task) = its
        {
            task.hears(ms);
            task.end = Some(ms);
            task.task.outcome = match (record["stopped"].is_string(), task.refused) {
                (true, _) => Outcome::Stopped,
                (false, Some(refused)) => refused,
                (false, None) if record["ok"] == true => Outcome::Done,
                (false, None) => Outcome::Failed,
            };
            let words = serde_json::from_value(record["words"].clone());
            let text = || record["text"].as_str().unwrap_or_default().into();
            task.task.answer = Some(words.unwrap_or_else(|_| text()));
        }
    }
    for (of, record) in replies(&records) {
        let Some(Reading { task, .. }) = tasks.iter_mut().rfind(|one| one.task.id.task == of)
        else {
            continue;
        };
        if let Some(cost) = record["cost_usd"].as_f64() {
            *task.cost_usd.get_or_insert(0.0) += cost;
        }
        let tokens = |what: &str| record[what].as_u64();
        if let (Some(input), Some(output)) = (tokens("input_tokens"), tokens("output_tokens")) {
            let none = Tokens {
                input: 0,
                output: 0,
            };
            let all = task.tokens.get_or_insert(none);
            all.input += input;
            all.output += output;
        }
    }
    // The last line may have been cut off with the app.
    let mut back = text.lines().rev();
    let last = back.find_map(|line| serde_json::from_str::<Value>(line).ok()?["core_ms"].as_f64());
    let last = last.unwrap_or(0.0);
    let next = tasks.iter().skip(1).map(|one| one.from);
    let until: Vec<f64> = next.chain([last]).collect();
    if let Some(last) = tasks.last_mut().filter(|one| one.end.is_none()) {
        last.task.outcome = Outcome::Running;
    }
    let all = tasks.into_iter().zip(until);
    let told = all.map(|(one, next)| Task {
        seconds: (one.end.unwrap_or(next) - one.from) / 1000.0,
        waited_s: one.waited / 1000.0,
        ..one.task
    });
    told.collect()
}

/// What each agent did for the task of this number, the first from the core's books of it.
fn agents(records: &[Record], task: u64) -> Vec<Agent> {
    let agent = |name: &Value, of: &Value| Agent {
        name: string(name).unwrap_or_default(),
        model: string(&of["model"]),
        title: string(&of["title"]),
        ms: of["ms"].as_f64(),
        requests: of["requests"].as_u64(),
        cost_usd: None,
    };
    let of_it =
        |record: &&Record| is(record, "task", "agents") && record["task"].as_u64() == Some(task);
    let books = records.iter().rfind(of_it);
    let named = books.and_then(|books| books["agents"].as_array());
    let named = named.into_iter().flatten();
    let mut agents: Vec<Agent> = named.map(|one| agent(&one["name"], one)).collect();
    let run = records.iter().find(|record| record["kind"] == "run");
    let members = run.and_then(|run| run["members"].as_array());
    for (_, record) in replies(records).filter(|(of, _)| *of == task) {
        let Some(name) = record["agent"].as_str() else {
            continue;
        };
        if !agents.iter().any(|agent| agent.name == name) {
            // A task under way has no books yet. Who works is in the session's first record: the
            // model of this one may be one that a team without a model asked.
            let mut members = members.into_iter().flatten();
            let member = members.find(|member| member["name"] == name);
            agents.push(match member {
                Some(member) => agent(&record["agent"], member),
                None => agent(&record["agent"], record),
            });
        }
        let agent = agents.iter_mut().find(|agent| agent.name == name);
        if let (Some(agent), Some(cost)) = (agent, record["cost_usd"].as_f64()) {
            *agent.cost_usd.get_or_insert(0.0) += cost;
        }
    }
    agents
}

/// What was said and done from the task's start on.
fn steps(records: &[Record], task: u64) -> Vec<Step> {
    let of_it = records.iter().filter(|record| record.of == Some(task));
    let mut records = of_it.skip_while(|record| !is(record, "task", "start"));
    let start = records
        .next()
        .map_or(0.0, |record| number(&record["core_ms"]));
    /// Adds one, and says where it is.
    fn add(steps: &mut Vec<Step>, at_s: f64, what: Happened) -> usize {
        steps.push(Step { at_s, what });
        steps.len() - 1
    }
    let at = |ms: f64| (ms - start) / 1000.0;
    let mut steps: Vec<Step> = Vec::new();
    // The model's words by the reply they came in, whose later pieces are added to them, and its
    // last words, which a question to the user ends with.
    let mut said: HashMap<&str, usize> = HashMap::new();
    let mut last_said = None;
    let mut asked: HashMap<&str, usize> = HashMap::new();
    for record in records {
        let ms = record["core_ms"].as_f64().unwrap_or(start);
        let message = &record["message"];
        let event = record["event"].as_str().or(message["type"].as_str());
        match (record["kind"].as_str().unwrap_or_default(), event) {
            ("task", Some("user")) => {
                let text = string(&record["text"]).unwrap_or_default();
                add(&mut steps, at(ms), Happened::User(text));
                last_said = None;
            }
            ("core", Some("show")) => {
                let text = &message["text"];
                // The session's own notices are not the model's words.
                if let (Some(reply), Some(words)) = (text["id"].as_str(), text["text"].as_str())
                    && !reply.starts_with("core-")
                {
                    let before = said.get(reply).filter(|_| text["append"] == true);
                    match before.map(|before| &mut steps[*before].what) {
                        Some(Happened::Said(whole) | Happened::Question(whole)) => {
                            whole.push_str(words);
                        }
                        _ => {
                            let what = Happened::Said(words.into());
                            said.insert(reply, add(&mut steps, at(ms), what));
                        }
                    }
                    last_said = said.get(reply).copied();
                }
                if message["state"] == "waiting_user"
                    && let Some(last) = last_said
                    && let Happened::Said(words) = &mut steps[last].what
                {
                    steps[last].what = Happened::Question(std::mem::take(words));
                }
            }
            ("core", Some("act")) => last_said = None,
            ("shell", Some("confirmation")) => {
                let action = message["action_id"].as_str().unwrap_or_default();
                let said = |what: &str| string(&message[what]).unwrap_or_default();
                let now = Confirm {
                    action: action.into(),
                    text: said("text"),
                    answer: message["state"].as_str().unwrap_or("shown").into(),
                    by: said("by"),
                    about: Some(message["about"].clone()).filter(|about| !about.is_null()),
                };
                match asked.get(action).map(|before| &mut steps[*before].what) {
                    // Only the app's own rule knows what the action does: that is kept, whichever of the two
                    // came first.
                    Some(Happened::Confirm(before)) if now.about.is_none() => {
                        before.answer = now.answer;
                    }
                    Some(before) => *before = Happened::Confirm(now),
                    None => {
                        let what = Happened::Confirm(now);
                        asked.insert(action, add(&mut steps, at(ms), what));
                    }
                }
            }
            ("action", _) => {
                let sent = record["act_sent_core_ms"].as_f64().unwrap_or(ms);
                let action = Action {
                    id: string(&record["action_id"]).unwrap_or_default(),
                    text: string(&record["description"]).unwrap_or_default(),
                    line: string(&record["line"]).unwrap_or_default(),
                    status: string(&record["status"]),
                    reason: string(&record["reason"]),
                    // Settled with no change seen: no visible change. Neither: not known.
                    changed: match () {
                        () if record["first_change_shell_us"].is_number() => Some(true),
                        () if record["settled_shell_us"].is_number() => Some(false),
                        () => None,
                    },
                    effect: string(&record["effect"]["text"]),
                    by_end: record["by_end"] == true,
                };
                add(&mut steps, at(sent), Happened::Action(action));
            }
            ("policy_event", Some(event)) => {
                let policy = Policy {
                    event: event.into(),
                    revision: record["revision"].as_u64().unwrap_or(0),
                    version: record["version"].as_u64(),
                    was: record["was"].as_u64(),
                    means: serde_json::from_value(record["means"].clone()).ok(),
                    detail: string(&record["detail"]).unwrap_or_default(),
                    score: record["score"].as_f64(),
                };
                add(&mut steps, at(ms), Happened::Policy(policy));
            }
            _ => {}
        }
    }
    // An action's record is written only once the screen came to rest.
    steps.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    steps
}

/// What the time of the last task in `records` went to; none when there is no task.
fn time(records: &[Record]) -> Option<Time> {
    let from = records.iter().rposition(|record| begins_task(record))?;
    let start = records[from]["core_ms"].as_f64()?;
    let task = &records[from + 1..];
    let ended = task.iter().find(|record| ends_task(record));
    let end = ended.and_then(|record| record["core_ms"].as_f64());
    let end = end.unwrap_or_else(|| {
        let written = task.iter().filter_map(|record| record["core_ms"].as_f64());
        written.fold(start, f64::max)
    });
    let holder = records[..from].iter().rfind(|record| is_holder(record));
    // Each stretch opens its part at its start and closes it at its end; between two such times the first
    // part open, in their order, has the moment.
    let mut edges = vec![(end, Part::Rest, 0)];
    let held = holder.is_some_and(|holder| is_held(holder));
    for (part, since, until) in stretches(task, held, start, end) {
        let (since, until) = (since.max(start), until.min(end));
        if since < until {
            edges.extend([(since, part, 1), (until, part, -1)]);
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut open = [0; PARTS.len()];
    let mut runs: Vec<Pause> = Vec::new();
    let mut at = start;
    for (when, part, step) in edges {
        if when > at {
            let part = PARTS.into_iter().find(|part| open[*part as usize] > 0);
            let part = part.unwrap_or(Part::Rest);
            match runs.last_mut().filter(|last| last.part == part) {
                Some(last) => last.ms += when - at,
                None => runs.push(Pause {
                    part,
                    ms: when - at,
                    from_ms: at - start,
                }),
            }
            at = when;
        }
        open[part as usize] += step;
    }
    let mut ms_by_part = BTreeMap::from(PARTS.map(|part| (part, 0.0)));
    for run in &runs {
        *ms_by_part.entry(run.part).or_default() += run.ms;
    }
    // The first of several as long.
    let pauses = runs
        .into_iter()
        .rev()
        .filter(|run| run.part != Part::Acting);
    Some(Time {
        ms_by_part,
        longest_pause: pauses.max_by(|a, b| a.ms.total_cmp(&b.ms)),
    })
}

/// Whether a record says who has the right to act.
fn is_holder(record: &Value) -> bool {
    record["kind"] == "shell" && record["message"]["type"] == "holder"
}

fn is_held(holder: &Value) -> bool {
    holder["message"]["holder"]["kind"] == "agent"
}

/// When each part held in the records of a task; what is still open at its end lasts to it. `held`: the agent
/// had the right to act when it began.
fn stretches(task: &[Record], held: bool, start: f64, end: f64) -> Vec<(Part, f64, f64)> {
    let mut stretches = Vec::new();
    // Since when, by the action's id; empty for what is not of an action.
    let mut open: HashMap<(Part, &str), f64> = HashMap::new();
    if !held {
        open.insert((Part::RightToAct, ""), start);
    }
    // A reply may be recorded twice, the second time without its tokens: when each was sent, read to its end
    // and recorded, by its id.
    let mut requests: HashMap<&str, [Option<f64>; 4]> = HashMap::new();
    for record in task {
        let Some(at) = record["core_ms"].as_f64() else {
            continue;
        };
        let mut closes = |part, id| {
            if let Some(since) = open.remove(&(part, id)) {
                stretches.push((part, since, at));
            }
        };
        let message = &record["message"];
        let id = message["action_id"].as_str().unwrap_or_default();
        let kind = record["kind"].as_str().unwrap_or_default();
        match (kind, message["type"].as_str().unwrap_or_default()) {
            ("shell", "confirmation") if message["state"] == "shown" => {
                open.insert((Part::Confirmation, id), at);
            }
            ("shell", "confirmation") => closes(Part::Confirmation, id),
            ("core", "show") => match message["state"].as_str() {
                None => {}
                Some("waiting_user") => _ = open.entry((Part::Question, "")).or_insert(at),
                Some(_) => closes(Part::Question, ""),
            },
            ("shell", "holder") => {
                // What the change of holder voided ends here, whenever its receipt comes.
                let dropped = message["dropped"].as_array().into_iter().flatten();
                for id in dropped.filter_map(Value::as_str) {
                    closes(Part::Acting, id);
                }
                match is_held(record) {
                    true => closes(Part::RightToAct, ""),
                    false => _ = open.entry((Part::RightToAct, "")).or_insert(at),
                }
            }
            ("core", "act") => _ = open.insert((Part::Acting, id), at),
            ("shell", "receipt") if message["status"] != "queued" => {
                closes(Part::Acting, id);
                if message["status"] == "applied" {
                    open.insert((Part::Settle, id), at);
                }
            }
            ("shell", "settled") => closes(Part::Settle, id),
            ("model", _) => {
                if let Some(reply) = record["reply_id"].as_str() {
                    let times = requests.entry(reply).or_default();
                    let names = [
                        "sent_core_ms",
                        "read_until_core_ms",
                        "end_core_ms",
                        "core_ms",
                    ];
                    for (time, name) in times.iter_mut().zip(names) {
                        *time = record[name].as_f64().or(*time);
                    }
                }
            }
            _ => {}
        }
    }
    stretches.extend((open.into_iter()).map(|((part, _), since)| (part, since, end)));
    for [sent, read_until, ended, recorded] in requests.into_values() {
        // To its end, or to when the core stopped reading it if that came first.
        let stops = [read_until, ended].into_iter().flatten().reduce(f64::min);
        if let (Some(sent), Some(stop)) = (sent, stops.or(recorded)) {
            stretches.push((Part::Model, sent, stop));
        }
    }
    stretches
}
