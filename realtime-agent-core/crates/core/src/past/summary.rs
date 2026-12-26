//! The tasks of a session as a list has them, kept beside its records as `session-TIME-tasks.json`: whoever
//! lists tasks reads each session's records once, and not again until they have another size or another
//! time of change. One that is missing, does not read or is of another form is made anew. A session that is
//! being written has none: its records are read each time.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::{Task, is_live, tasks_of};
use crate::records::summary_of;

/// Another one whenever [`Task`] or what is read into it changes.
const FORM: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Summary {
    form: u32,
    of: Stands,
    /// The oldest first.
    tasks: Vec<Task>,
}

/// How a file stands: it has not changed while this is the same.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stands {
    bytes: u64,
    /// In nanoseconds since 1970.
    changed: u64,
}

impl Stands {
    fn of(file: &Path) -> Option<Self> {
        let meta = file.metadata().ok()?;
        let changed = meta.modified().ok()?;
        let changed = changed.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        Some(Self {
            bytes: meta.len(),
            changed: u64::try_from(changed.as_nanos()).ok()?,
        })
    }
}

/// The tasks of the session that began at `began` and whose records are in `log`, as [`tasks_of`] has them;
/// none where the records are gone. `written` is the file that the caller's own session writes.
pub(super) fn tasks(log: &Path, began: f64, written: Option<&Path>) -> Option<Vec<Task>> {
    if let Some(tasks) = kept(log, Stands::of(log)?) {
        return Some(tasks);
    }
    // One after the other: whoever comes while records are read finds their summary then.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let of = Stands::of(log)?;
    if let Some(tasks) = kept(log, of) {
        return Some(tasks);
    }
    let live = is_live(log, written);
    let text = std::fs::read_to_string(log).ok()?;
    let session = log.file_name()?.to_str()?;
    let tasks = tasks_of(session, began, &text);
    if live {
        return Some(tasks);
    }
    let summary = Summary {
        form: FORM,
        of,
        tasks,
    };
    // Where it cannot be written the records are read again next time.
    if let (Some(file), Ok(told)) = (summary_of(log), serde_json::to_vec(&summary)) {
        let _ = std::fs::write(file, told);
    }
    Some(summary.tasks)
}

fn kept(log: &Path, of: Stands) -> Option<Vec<Task>> {
    let told = std::fs::read(summary_of(log)?).ok()?;
    let summary: Summary = serde_json::from_slice(&told).ok()?;
    (summary.form == FORM && summary.of == of).then_some(summary.tasks)
}
