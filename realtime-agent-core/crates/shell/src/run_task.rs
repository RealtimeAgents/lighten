//! One task from its text to its end, and what became of it: `--run-task TEXT --out FILE`. The
//! Mac's `Shell/RunTaskParts.swift`, with the same names in the report as far as it goes.

use std::path::PathBuf;
use std::time::Duration;

use ra_core::{Phase, Progress, Step, What};
use ra_protocol::{Show, ShowState};
use serde_json::{Map, Value, json};

use crate::pages::told;

/// A run starts only once the person let go of the mouse and the keyboard for this long, so that
/// it takes none of their input, and waits for that at most so long.
pub const QUIET: Duration = Duration::from_secs(10);
pub const QUIET_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub text: String,
    pub out: Option<PathBuf>,
    pub limit: Duration,
    pub model: Option<String>,
    /// Benchmark and test runs whose task grants what it asks for: no question is put.
    pub pre_authorized: bool,
    /// Without waiting until the mouse and the keyboard rest: nobody sits at this screen.
    pub at_once: bool,
    /// `session.policy` for this run; null takes it away.
    pub policy: Option<Value>,
    /// The folder of the configuration, in place of the app's.
    pub folder: Option<PathBuf>,
}

impl Asked {
    /// Reads the program's arguments, without its name.
    pub fn read(arguments: &[String]) -> Result<Self, String> {
        let mut asked = Self {
            text: String::new(),
            out: None,
            limit: Duration::from_secs(180),
            model: None,
            pre_authorized: false,
            at_once: false,
            policy: None,
            folder: None,
        };
        let mut rest = arguments.iter();
        while let Some(name) = rest.next() {
            if name == "--pre-authorized" {
                asked.pre_authorized = true;
                continue;
            }
            if name == "--at-once" {
                asked.at_once = true;
                continue;
            }
            let known = [
                "--run-task",
                "--out",
                "--limit",
                "--model",
                "--policy",
                "--folder",
            ];
            if !known.contains(&name.as_str()) {
                return Err(format!("`{name}` is not an argument of --run-task"));
            }
            let value = rest.next().filter(|value| !value.is_empty());
            let value = value.ok_or_else(|| format!("`{name}` needs a value"))?;
            match name.as_str() {
                "--run-task" => asked.text = value.clone(),
                "--out" => asked.out = Some(value.into()),
                "--model" => asked.model = Some(value.clone()),
                "--folder" => asked.folder = Some(value.into()),
                "--limit" => {
                    let seconds = value.parse::<f64>().ok();
                    let limit =
                        seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
                    asked.limit = limit.filter(|limit| !limit.is_zero()).ok_or_else(|| {
                        format!("`--limit` must be a positive number of seconds, not `{value}`")
                    })?;
                }
                _ if value == "off" => asked.policy = Some(Value::Null),
                _ => {
                    let policy = serde_json::from_str::<Value>(value).ok();
                    asked.policy = Some(policy.filter(Value::is_object).ok_or(
                        "`--policy` is `off` or the JSON object of session.policy for this run, such as `{}`",
                    )?);
                }
            }
        }
        match asked.text.is_empty() {
            true => Err("`--run-task` needs the task's text".into()),
            false => Ok(asked),
        }
    }

    /// Changes the app's configuration into this run's.
    pub fn apply(&self, config: &mut Value) -> Result<(), String> {
        let set = |config: &mut Value, path: [&str; 2], value: Value| {
            let section = &mut config[path[0]];
            if section.is_null() {
                *section = json!({});
            }
            section[path[1]] = value;
        };
        if let Some(model) = &self.model {
            choose_model(config, model)?;
        }
        if self.pre_authorized {
            set(config, ["gate", "pre_authorized"], json!(true));
        }
        if let Some(policy) = &self.policy {
            set(config, ["session", "policy"], policy.clone());
            // Whatever the team in use has.
            set(config, ["session", "policy_settled"], json!(true));
        }
        // Nor is it one of the user's own, which their memory goes with.
        config["session"]["memory"]["on"] = json!(false);
        // Its budget is its own, whatever the day has cost.
        config["session"]["budget_for"] = json!("session");
        // The task is given from outside the app: nobody is asked about its policies, unless what
        // was given for them says so.
        if let Some(policy) = config["session"]["policy"].as_object_mut() {
            for asks in ["ask_to_write", "ask_to_keep"] {
                let given = self.policy.as_ref().map_or(&Value::Null, |it| &it[asks]);
                policy.insert(asks.into(), json!(given == true));
            }
        }
        Ok(())
    }
}

/// Has the configuration's model of this name do the work.
pub fn choose_model(config: &mut Value, model: &str) -> Result<(), String> {
    let names: Vec<_> = config["models"].as_array().into_iter().flatten().collect();
    let mut names = names.iter().filter_map(|one| one["name"].as_str());
    if !names.clone().any(|name| name == model) {
        let has = names.by_ref().collect::<Vec<_>>().join(", ");
        return Err(format!(
            "the configuration has no model called `{model}`; it has {has}"
        ));
    }
    let session = &mut config["session"];
    if !session["team"].is_null() {
        told(&mut session["team"])["model"] = json!(model);
    } else {
        let agents = session["agents"].as_array_mut().into_iter().flatten();
        let main = agents.filter(|agent| agent["name"] == "main").last();
        let main = main.and_then(Value::as_object_mut).ok_or_else(|| {
            format!("the configuration has no agent called `main` to run `{model}`")
        })?;
        main.insert("model".into(), json!(model));
        // The choice for the run wins over a question of which model takes it.
        main.remove("route");
    }
    Ok(())
}

/// How a run came to its end.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// The task is over: how it stands, and what stopped it.
    Task {
        phase: Phase,
        stopped: Option<String>,
    },
    /// It was an instant command, such as "undo": an operation and no task.
    Instant,
    /// The agent asked the person something.
    Asked,
    Limit,
    Session(String),
}

/// Reads the end of a run from what the core shows.
#[derive(Debug, Default)]
pub struct Watch {
    pub end: Option<End>,
    pub last_text: Option<String>,
    last_id: Option<String>,
    pub last_state: Option<ShowState>,
    pub cost_usd: Option<f64>,
    /// What the text began, and its number: what was under way before it may end after its start.
    began: Option<(What, u64)>,
}

impl Watch {
    fn finish(&mut self, end: End) {
        self.end.get_or_insert(end);
    }

    pub fn shown(&mut self, show: &Show) {
        // The last reply's cost may come after its end.
        self.cost_usd = show.cost_usd.or(self.cost_usd);
        if self.end.is_some() {
            return;
        }
        if let Some(text) = &show.text {
            match &mut self.last_text {
                Some(last) if text.append && self.last_id.as_ref() == Some(&text.id) => {
                    last.push_str(&text.text);
                }
                last => *last = Some(text.text.to_string()),
            }
            self.last_id = Some(text.id.clone());
        }
        let Some(state) = show.state else { return };
        self.last_state = Some(state);
        if state == ShowState::WaitingUser {
            self.finish(End::Asked);
        }
    }

    pub fn stepped(&mut self, progress: &Progress) {
        match &progress.step {
            Step::Start { what, .. } => self.began = Some((*what, progress.task)),
            Step::End { .. }
                if [What::Operation, What::Talk]
                    .map(|what| Some((what, progress.task)))
                    .contains(&self.began) =>
            {
                self.finish(End::Instant);
            }
            Step::End { stopped, text, .. } if self.began == Some((What::Goal, progress.task)) => {
                // What it came to is said after its end, where nothing is listened to any more.
                if self.end.is_none() && !text.is_empty() {
                    self.last_text = Some(text.to_string());
                }
                let stopped = stopped
                    .as_ref()
                    .and_then(|by| serde_json::to_value(by).ok());
                self.finish(End::Task {
                    phase: progress.phase,
                    stopped: stopped.and_then(|by| by.as_str().map(String::from)),
                });
            }
            _ => {}
        }
    }

    pub fn limit(&mut self) {
        self.finish(End::Limit);
    }

    pub fn session_ended(&mut self, error: Option<String>) {
        self.finish(End::Session(error.unwrap_or("the session ended".into())));
    }

    /// The report. `records` is what the session's records file holds.
    pub fn report(&self, records: &str) -> Map<String, Value> {
        let mut fields = Map::new();
        let ended = match &self.end {
            Some(End::Task {
                stopped: Some(by), ..
            }) => match by.as_str() {
                "takeover" => "user_took_over",
                "displays" => "displays_changed",
                "input_unseen" => "input_monitor_failed",
                "limit" => "task_limit",
                _ => "stopped",
            },
            Some(End::Task { phase, .. }) => match phase {
                Phase::Done => "done",
                Phase::Failed => "fail",
                _ => "stopped",
            },
            Some(End::Instant) => "instant",
            Some(End::Asked) => "asked",
            Some(End::Limit) => "limit",
            Some(End::Session(why)) => {
                fields.insert("error".into(), json!(why));
                "error"
            }
            None => "running",
        };
        let run = ra_core::past::run(records);
        if let Some(text) = run.text {
            fields.insert("task".into(), json!(text));
        }
        fields.insert("ended".into(), json!(ended));
        fields.insert("last_text".into(), json!(self.last_text));
        fields.insert("last_state".into(), json!(self.last_state));
        fields.insert("actions".into(), json!(run.actions));
        fields.insert("cost_usd".into(), json!(self.cost_usd));
        fields
    }
}
