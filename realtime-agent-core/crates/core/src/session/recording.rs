//! What goes into the session's records, beside what each part writes itself: one way for all of it
//! ([`Session::record`]), the shell's messages, and the parts that records of requests share.

use ra_protocol::{Elements, FrameId, ShellMessage, StatusCode};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::FromShell;
use crate::session::request::reading::Run;
use crate::session::whose::{Entry, Heard};
use crate::session::{Call, Session};

impl Session {
    /// Milliseconds on the core's clock, from the session's start. The shell's clock is another
    /// one: a record names the clock of each time and the two are never subtracted.
    pub(in crate::session) fn ms(&self, at: Instant) -> f64 {
        ((at - self.began).as_secs_f64() * 1e6).round() / 1e3
    }

    pub(in crate::session) fn record(&self, mut value: Value) {
        if value.get("core_ms").is_none() {
            value["core_ms"] = json!(self.ms(Instant::now()));
        }
        let what = match (value["kind"].as_str(), value["event"].as_str()) {
            (Some("outside"), Some("text")) => Entry::Words(Heard::Whole),
            (Some("outside"), Some("live_say")) => Entry::Live { by_user: true },
            (Some("speculation"), _) => Entry::Guess,
            (Some("live"), Some("delegate")) if value["job"].is_string() => Entry::Job,
            (Some("live"), Some("opens")) => Entry::Session,
            (Some("live"), _) => Entry::Live {
                by_user: value["who"] == "user",
            },
            _ => Entry::Own,
        };
        self.write(what, value);
    }

    /// The one way a record goes out: one that names no task says whose it is.
    pub(in crate::session) fn write(&self, what: Entry, mut record: Value) {
        let of = self.whose.line(what, record["task"].as_u64());
        of.put(&mut record);
        // How the screen stands, or what the core says of that: nothing that was done or said. An action is
        // done, also one that comes only after its task is over, as an instant command's may.
        let is_done = record["message"]["type"] == "act";
        let only_stands = what == Entry::Stands || record["kind"] == "core" && !is_done;
        match only_stands && of.saying.is_none() && self.is_nobody_at_work() {
            true => self.records.hold(record),
            false => self.records.write(record),
        }
    }

    /// Nobody does anything for the user: no task, nothing done by the way, no Live. What the screen shows
    /// then is not kept.
    pub(in crate::session) fn is_nobody_at_work(&self) -> bool {
        self.whose.is_nobody_at_work() && !self.live_is_on()
    }

    /// Writes down a message of the shell's. A table of the window's controls is not in it: a
    /// window has hundreds of them, five times a second. [`Session::record_controls`] writes
    /// those an action was decided or judged on.
    pub(in crate::session) fn record_shell(&self, from: &FromShell, now: Instant) {
        let mut message = json!(from.message);
        let table = match &from.message {
            ShellMessage::Frame(frame) => frame.elements.as_ref(),
            ShellMessage::Elements(read) => Some(&read.elements),
            _ => None,
        };
        let mut record = json!({
            "kind": "shell",
            "core_ms": self.ms(now),
            "sent_shell_us": from.sent_us,
        });
        if let (Some(table), Some(message)) = (table, message.as_object_mut()) {
            message.remove("elements");
            record["controls"] = json!({"listed": table.items.len(), "truncated": table.truncated});
        }
        record["message"] = message;
        let what = match &from.message {
            ShellMessage::UserText(_) => Entry::Words(Heard::Whole),
            ShellMessage::UserSpeech(speech) if !speech.speaking => Entry::Words(Heard::Over),
            ShellMessage::UserWords(_)
            | ShellMessage::UserSpeech(_)
            | ShellMessage::UserAudio(_) => Entry::Words(Heard::Part),
            ShellMessage::LiveHeard(_) => Entry::Live { by_user: true },
            ShellMessage::Frame(_)
            | ShellMessage::Elements(_)
            | ShellMessage::Displays(_)
            | ShellMessage::Front(_)
            | ShellMessage::Hotkey(_) => Entry::Stands,
            // Of the user's own doing: they said something, or turned Live on.
            ShellMessage::Status(status)
                if matches!(
                    status.code,
                    StatusCode::UtteranceTimes | StatusCode::LiveStopped
                ) =>
            {
                Entry::Seen
            }
            ShellMessage::Status(_) => Entry::Stands,
            _ => Entry::Seen,
        };
        self.write(what, record);
    }

    /// Writes down the controls of a frame an action was decided or judged on, once. `task` is what the
    /// action is of, 0 for none.
    pub(in crate::session) fn record_controls(
        &mut self,
        task: u64,
        frame_id: FrameId,
        elements: &Elements,
    ) {
        let these = Some((frame_id, elements.items.len()));
        if self.controls_of == these {
            return;
        }
        self.controls_of = these;
        let mut record = json!({"kind": "controls", "frame_id": frame_id, "elements": elements});
        if task != 0 {
            record["task"] = json!(task);
        }
        self.record(record);
    }

    /// What the record of a reply says beside what every record of a request does.
    pub(in crate::session) fn wrote(&self, run: &Run) -> Value {
        self.may_have_passwords(&run.text);
        let ms = |at: Option<Instant>| at.map(|at| self.ms(at));
        let mut more = json!({
            // The reviewers may have looked at a later frame since (`review.rs`).
            "basis_frame": run.basis,
            "first_byte_core_ms": ms(run.first_byte),
            "first_text_core_ms": ms(run.first_text),
            // What the model wrote, as far as it was read: no picture and no key is ever in a
            // reply.
            "text": ra_commands::memory::without(&run.text),
        });
        if run.text_cut {
            more["text_cut"] = json!(true);
        }
        if run.won {
            more["race"] = json!("won");
        }
        more
    }

    /// The same of one that is read no further than now.
    pub(in crate::session) fn read_until(&self, run: &Run, now: Instant) -> Value {
        let mut more = self.wrote(run);
        more["read_until_core_ms"] = json!(self.ms(now));
        more
    }

    /// What a model record says of any request: a hedge's names the request it backs up.
    pub(in crate::session) fn call_record(
        &self,
        i: usize,
        call: &Call,
        basis: impl Into<Option<FrameId>>,
    ) -> Value {
        let mut record = json!({
            "kind": "model",
            "agent": self.agents[i].config.name,
            "model": call.model,
            "reply_id": call.reply_id,
            "task": call.task,
            "basis_frame": basis.into(),
            "sent_core_ms": call.sent.map(|at| self.ms(at)),
        });
        if let Some(primary) = &call.hedge_of {
            record["hedge_of"] = json!(primary);
        }
        if call.speculative {
            record["speculative"] = json!(true);
        }
        if let Some(frame) = call.before {
            record["before_frame"] = json!(frame);
        }
        record
    }
}

pub(in crate::session) fn error_record(error: &ra_model::Error) -> Value {
    json!({
        "kind": format!("{:?}", error.kind).to_lowercase(),
        "detail": error.detail,
        "status": error.status,
    })
}
