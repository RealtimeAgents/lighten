//! The settings' history (docs/code/bridge.md, "History"): the tasks that the sessions' records
//! have ([`ra_core::past`]), in the form the page takes them in, and what the page does with them.

use std::path::{Path, PathBuf};

use ra_core::past::{self, Agent, Happened, Id, Step, Task};
use ra_words::say;
use serde_json::{Value, json};

use crate::bridge::{Answer, Refused};

/// Every task in `folder`, the newest first. `written` is the file the session that runs writes.
pub fn list(folder: &Path, written: Option<&Path>) -> Vec<Value> {
    past::tasks(folder, written).map(listed).collect()
}

/// One task with its steps.
pub fn task(folder: &Path, id: &str, written: Option<&Path>) -> Answer {
    let task = past::whole(folder, &named(id)?, written).ok_or_else(|| none(id))?;
    let answer = task.task.answer.as_ref().map(|answer| answer.shown());
    let steps: Vec<Value> = task.steps.into_iter().map(step).collect();
    let agents: Vec<Value> = task.agents.into_iter().map(agent).collect();
    Ok(json!({
        "answer": answer.filter(|answer| !answer.is_empty()),
        "task": listed(task.task), "steps": steps, "agents": agents,
    }))
}

fn listed(task: Task) -> Value {
    let mut told = json!({
        "id": task.id.to_string(), "text": task.text, "outcome": task.outcome,
        "started": task.started, "seconds": task.seconds, "cost_usd": task.cost_usd,
    });
    if let Some(tokens) = task.tokens {
        told["input_tokens"] = json!(tokens.input);
        told["output_tokens"] = json!(tokens.output);
    }
    if task.waited_s > 0.0 {
        told["waited_s"] = json!(task.waited_s);
    }
    if !task.models.is_empty() {
        told["models"] = json!(task.models);
    }
    if let Some(team) = task.team {
        told["team"] = json!({"name": team.name});
        if let Some(title) = team.title {
            told["team"]["title"] = json!(title);
        }
    }
    if let Some(rounds) = task.rounds {
        told["rounds"] = json!(rounds);
    }
    told
}

fn step(Step { at_s, what }: Step) -> Value {
    match what {
        Happened::Said(text) => json!({"kind": "said", "at_s": at_s, "text": text}),
        Happened::Question(text) => json!({"kind": "question", "at_s": at_s, "text": text}),
        Happened::User(text) => json!({"kind": "user", "at_s": at_s, "text": text}),
        Happened::Action(action) => {
            let mut told = json!({
                "kind": "action", "at_s": at_s, "action": action.id, "text": action.text,
                "line": action.line, "status": action.status, "reason": action.reason,
                "changed": action.changed, "effect": action.effect,
            });
            if action.by_end {
                told["by_end"] = json!(true);
            }
            told
        }
        Happened::Confirm(confirm) => {
            let mut told = json!({
                "kind": "confirm", "at_s": at_s, "text": confirm.text, "answer": confirm.answer,
                "by": confirm.by, "action": confirm.action,
            });
            if let Some(about) = confirm.about {
                told["about"] = about;
            }
            told
        }
        Happened::Policy(policy) => json!({
            "kind": "policy", "at_s": at_s, "event": policy.event, "revision": policy.revision,
            "version": policy.version, "was": policy.was, "means": policy.means,
            "detail": policy.detail, "score": policy.score,
        }),
    }
}

fn agent(agent: Agent) -> Value {
    let mut told = json!({
        "name": agent.name, "model": agent.model, "seconds": agent.ms.map(|ms| ms / 1000.0),
        "cost_usd": agent.cost_usd,
    });
    if let Some(title) = agent.title {
        told["title"] = json!(title);
    }
    told
}

fn none(id: &str) -> Refused {
    Refused::invalid(say!("page.no_task", id = id))
}

fn named(id: &str) -> Result<Id, Refused> {
    Id::read(id).ok_or_else(|| none(id))
}

/// The file and the number of the task called `id`.
fn place(folder: &Path, id: &str) -> Result<(PathBuf, u64), Refused> {
    let id = named(id)?;
    Ok((folder.join(id.session), id.task))
}

fn failed(why: std::io::Error) -> Refused {
    Refused::failed(why.to_string())
}

/// Removes all the records have of a task that is over, and the pictures beside them.
pub fn delete(folder: &Path, id: &str) -> Answer {
    let (log, task) = place(folder, id)?;
    ra_core::forget_task(&log, task).map_err(|why| match why.kind() {
        std::io::ErrorKind::ResourceBusy => Refused::failed(say!("page.task_runs")),
        _ => failed(why),
    })?;
    Ok(json!({}))
}

/// The same for all tasks but one under way.
pub fn clear(folder: &Path) -> Answer {
    ra_core::forget_tasks(folder).map_err(failed)?;
    Ok(json!({}))
}

/// All the records have of a task, as [`give`] writes it: with the words in `hide` blacked out.
pub fn text(folder: &Path, id: &str, hide: &str) -> Answer {
    let (log, task) = place(folder, id)?;
    let text = ra_core::task_records(&log, task, hide).map_err(failed)?;
    Ok(json!({"text": text}))
}

/// Writes the page's table of tasks into a file beside the records.
pub fn export(folder: &Path, table: &str) -> Result<PathBuf, Refused> {
    ra_core::write_table(folder, table).map_err(failed)
}

/// Writes that into a file that the user can give somebody.
pub fn give(folder: &Path, id: &str, hide: &str) -> Result<PathBuf, Refused> {
    let (log, task) = place(folder, id)?;
    ra_core::give_task(&log, task, hide).map_err(failed)
}
