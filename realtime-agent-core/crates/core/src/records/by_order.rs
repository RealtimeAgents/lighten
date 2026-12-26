//! Whose each line is in records whose lines do not say it themselves (`told.rs`): told from their order.

use serde_json::Value;

use super::told::{Line, Told};

/// A line is of the task it names, or else of the one that began last; none before the first. What the
/// user said to begin a task stands before its start, as it was heard and whole, with what was guessed
/// from it and what was remembered for it: that is the new one's, whatever else stands between. So does
/// what was said to Live since the task before, where Live handed the new one over; as that may be about
/// the task before as well, it goes with both.
pub(super) fn read(text: &str) -> Told {
    let mut told = Told {
        lines: Vec::new(),
        begun: Vec::new(),
        open: None,
    };
    // The lines since the last start that may be the next task's, and which are the user's whole words.
    let mut heard: Vec<(usize, bool)> = Vec::new();
    // The talk with Live since the last task was over, from the user's first words on, and the job it
    // handed over then.
    let mut talk: Vec<usize> = Vec::new();
    let mut handed: Option<(usize, String)> = None;
    let mut last_task: Option<u64> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let here = at..at + line.len();
        at = here.end;
        let mut of = told.begun.last().copied();
        // Few of the lines say more than that: only those are read as JSON.
        let says = [
            "\"task\"",
            "\"user.",
            "\"outside\"",
            "\"speculati",
            "\"memory\"",
            "\"live\"",
            "\"live.heard\"",
        ];
        let says = says.iter().any(|word| line.contains(word));
        let record: Value =
            (says.then(|| serde_json::from_str(line).ok()).flatten()).unwrap_or_default();
        let number = record["task"].as_u64();
        let event = |event: &str| record["kind"] == "task" && record["event"] == event;
        if event("start")
            && let Some(number) = number
        {
            for (line, _) in heard.drain(..) {
                told.lines[line].of = Some(number);
            }
            told.begun.push(number);
            if record["what"] != "operation" {
                let handed = handed
                    .take()
                    .filter(|(_, job)| record["text"] == job.as_str());
                if let Some((job, _)) = handed {
                    for line in &talk {
                        let line = &mut told.lines[*line];
                        line.also = line.of.replace(number);
                    }
                    told.lines[job].of = Some(number);
                    told.lines[job].also = None;
                }
                talk.clear();
                told.open = Some(number);
                last_task = Some(number);
            }
            of = Some(number);
        } else if event("end") && number == told.open {
            told.open = None;
        } else if event("user") {
            // They were for the task under way.
            heard.clear();
        } else {
            let is = |kind: &str, event: &str| record["kind"] == kind && record["event"] == event;
            let from_user = record["message"]["type"].as_str().unwrap_or_default();
            let words = from_user == "user.text" || is("outside", "text");
            if words && let Some(last) = heard.iter().rposition(|(_, whole)| *whole) {
                // Nothing began with the last ones.
                heard.drain(..=last);
            }
            // One that has the whole words too was judged when the task had begun.
            let guess = record["kind"] == "speculation" && record["text"].is_null();
            if words || from_user.starts_with("user.") || guess || is("memory", "told") {
                heard.push((told.lines.len(), words));
            }
            of = number.filter(|of| told.begun.contains(of)).or(of);
            if record["kind"] == "live" || from_user == "live.heard" {
                // What Live does by itself in between is an operation, and what is said is not of that.
                of = last_task;
                let user = is("live", "words") && record["who"] == "user";
                if told.open.is_none() && (user || from_user == "live.heard" || !talk.is_empty()) {
                    talk.push(told.lines.len());
                }
                if is("live", "delegate")
                    && let Some(job) = record["job"].as_str()
                {
                    handed = Some((told.lines.len(), job.to_string()));
                }
            }
        }
        told.lines.push(Line {
            at: here,
            of,
            also: None,
        });
    }
    told
}
