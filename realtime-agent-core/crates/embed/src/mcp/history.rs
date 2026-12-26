//! The user's earlier tasks as MCP has them, and with it the command in a terminal.

use std::path::Path;

use ra_core::past;
use serde_json::{Value, json};

/// The last `most` tasks of the records in `folder`, the newest first; `now` is the file of the session
/// under way.
pub(super) fn last(folder: &Path, now: &Path, most: usize) -> Vec<Value> {
    let told = |task: past::Task| {
        let mut told = json!({
            "task": task.id.task, "text": task.text, "started": task.started,
            "outcome": task.outcome, "records": folder.join(task.id.session),
        });
        if let Some(answer) = task.answer {
            told["answer"] = json!(answer);
            told["seconds"] = json!(task.seconds);
        }
        told
    };
    past::tasks(folder, Some(now))
        .take(most)
        .map(told)
        .collect()
}
