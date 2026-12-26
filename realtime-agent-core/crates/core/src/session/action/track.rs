//! An action that was sent, until all is known of it: the gate's receipt ([`Session::on_receipt`]), what is
//! different on the screen since, and its line in the records.

use ra_commands::acts_on;
use ra_protocol::{
    Action, Confirm, FrameId, Geometry, Guard, Micros, Progress, Reason, Receipt, ReceiptStatus,
    Settled, Times, Way,
};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use crate::progress::Step;
use crate::session::action::effect::Effect;
use crate::session::request::reading::{Cut, What};
use crate::session::{Session, action};
use crate::{TaskPhase, prompt};

/// A change of at least this share of the screen, in places that were not changing already, makes
/// the reply being written stale: about 110x110 pixels of the 1024x576 picture of a 16:9 display.
/// A caret, a clock, a spinner or a notification banner (about 1%) stays under it; a dialog, a
/// sheet, a new window or a page load goes over. Only the tiles that changed count, not the box
/// around them all.
pub(in crate::session) const LARGE_CHANGE: f64 = 0.02;

/// One action, from the line it came from to the screen at rest.
pub(in crate::session) struct Track {
    /// The number of the task it is of: what becomes of it counts for that one and is a step of
    /// that one. 0 for what the Live agent does on its own.
    pub(in crate::session) task: u64,
    pub(in crate::session) agent: usize,
    pub(in crate::session) reply_id: String,
    pub(in crate::session) line: String,
    pub(in crate::session) in_pixels: String,
    pub(in crate::session) stamps: Stamps,
    pub(in crate::session) fin: Option<Final>,
    pub(in crate::session) times: Option<Times>,
    pub(in crate::session) settled: Option<Settled>,
    /// How the shell carried it out.
    pub(in crate::session) way: Option<Way>,
    pub(in crate::session) action: Action,
    /// The user is asked about it before it is done, or was (`stands.rs`).
    pub(in crate::session) asked: bool,
    /// A policy's consequential one, whose transaction says what becomes of it.
    pub(in crate::session) guarded: bool,
    /// What it was on, and what is different since once that is known (`looks.rs`); none for an
    /// action that shows nothing by itself.
    pub(in crate::session) look: Option<action::effect::Look>,
    pub(in crate::session) effect: Option<Effect>,
    /// When its last receipt arrived.
    pub(in crate::session) resolved: Option<Instant>,
    pub(in crate::session) recorded: bool,
    /// What becomes of it is a step of the task the user follows: an action of a model's, or a
    /// consequential one of a policy's.
    pub(in crate::session) steps: bool,
    /// Where its point came from.
    pub(in crate::session) located: Option<crate::locate::Found>,
    /// The process in front when it was sent.
    pub(in crate::session) front: Option<i64>,
    pub(in crate::session) by_steps: Option<Box<action::looks::BySteps>>,
    /// When the line of a text that was typed while it was written was complete (`typing.rs`).
    pub(in crate::session) written: Option<Instant>,
    /// No more of that text came.
    pub(in crate::session) cut_short: Option<CutShort>,
}

/// Why the text of a `type` is not whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum CutShort {
    /// Its reply was over in the middle of it. What had come of it is typed.
    Reply,
    /// It was taken back while it was typed. The shell says how far it came.
    TakenBack,
}

/// An action on its way to the gate, from wherever it came.
pub(in crate::session) struct Dispatch {
    /// The number of the task it is of, as [`Track::task`].
    pub(in crate::session) task: u64,
    pub(in crate::session) agent: usize,
    pub(in crate::session) action_id: String,
    /// The model reply it came from, which the gate ends with the first of its actions that does
    /// not run; `None` for an action that stands alone.
    pub(in crate::session) reply: Option<String>,
    /// It stands apart from the others of the round it came from, `reply_id`: `reply` is its own.
    pub(in crate::session) apart: bool,
    /// What the records call where it came from.
    pub(in crate::session) reply_id: String,
    pub(in crate::session) line: String,
    /// The same with its points in pixels, however its model writes them.
    pub(in crate::session) in_pixels: String,
    pub(in crate::session) stamps: Stamps,
    pub(in crate::session) action: Action,
    pub(in crate::session) confirm: Option<Confirm>,
    pub(in crate::session) guard: Option<Guard>,
    pub(in crate::session) steps: bool,
    /// The front window as the basis frame showed it, to tell what is different there after it.
    pub(in crate::session) screen: Option<action::effect::Screen>,
    /// Where its point came from (`locate.rs`); `None` for an action without a point.
    pub(in crate::session) located: Option<crate::locate::Found>,
    /// A text whose rest is still being written.
    pub(in crate::session) more: bool,
    /// It is done though its place has changed.
    pub(in crate::session) anyway: bool,
}

impl Track {
    /// Whether something about it is still to come.
    pub(in crate::session) fn open(&self) -> bool {
        self.fin.is_none() || self.unsettled() || self.looking()
    }

    /// Whether it ran and the screen is not at rest after it.
    pub(in crate::session) fn unsettled(&self) -> bool {
        self.settled.is_none()
            && (self.fin.as_ref()).is_some_and(|fin| fin.status == ReceiptStatus::Applied)
    }

    /// What became of it, in words for the model.
    pub(in crate::session) fn told(&self) -> String {
        let outcome = self.outcome();
        let more = match (self.cut_short, &outcome) {
            (Some(CutShort::Reply), _) => prompt::BROKE_OFF,
            (Some(CutShort::TakenBack), None) => prompt::TAKEN_BACK,
            _ => "",
        };
        outcome.unwrap_or_else(|| "no result yet".into()) + more
    }

    /// The same without what its reply left out of it, once its last receipt has come.
    pub(in crate::session) fn outcome(&self) -> Option<String> {
        let fin = self.fin.as_ref()?;
        let said = (fin.detail.as_deref()).filter(|_| fin.status == ReceiptStatus::Applied);
        let ran = |words| prompt::with_detail(words, said);
        if self.watched() {
            return Some(ran(prompt::since(self.since(), self.way.as_ref())));
        }
        Some(match (fin.status, &self.action, fin.progress) {
            (ReceiptStatus::Applied, ..) => ran(prompt::applied(
                self.times.as_ref(),
                self.settled.as_ref(),
                self.way.as_ref(),
            )),
            // A shell that does not say how far it came counts nothing.
            (ReceiptStatus::Interrupted, Action::Type { text }, Some(progress))
                if progress.of > 0 =>
            {
                prompt::typed_until(text, progress, fin.reason, fin.detail.as_deref())
            }
            _ => prompt::outcome(
                fin.status,
                fin.reason,
                fin.detail.as_deref(),
                fin.progress,
                self.times.as_ref(),
                self.settled.as_ref(),
                self.way.as_ref(),
            ),
        })
    }
}

pub(in crate::session) struct Final {
    pub(in crate::session) status: ReceiptStatus,
    pub(in crate::session) reason: Option<Reason>,
    pub(in crate::session) detail: Option<String>,
    pub(in crate::session) progress: Option<Progress>,
    /// As [`Session::by_the_end`].
    pub(in crate::session) by_end: bool,
}

/// The core's side of an action's path. The shell's side is in its receipt and `settled`.
pub(in crate::session) struct Stamps {
    pub(in crate::session) frame_id: FrameId,
    pub(in crate::session) frame_captured_us: Micros,
    pub(in crate::session) frame_sent_us: Micros,
    pub(in crate::session) frame_received: Instant,
    pub(in crate::session) request_sent: Option<Instant>,
    pub(in crate::session) first_byte: Option<Instant>,
    pub(in crate::session) first_text: Option<Instant>,
    pub(in crate::session) line: Instant,
    pub(in crate::session) act_sent: Instant,
}

impl Session {
    pub(in crate::session) fn on_receipt(&mut self, receipt: Receipt, now: Instant) {
        let Some(track) = self.world.actions.get(&receipt.action_id) else {
            return;
        };
        let by_end = self.by_the_end(track.task, receipt.status);
        let track = self.world.actions.get_mut(&receipt.action_id);
        let track = track.expect("seen above");
        self.world.held = receipt.held;
        track.times = Some(receipt.times);
        if receipt.way.is_some() {
            track.way = receipt.way;
        }
        if receipt.status == ReceiptStatus::Queued {
            return;
        }
        track.fin = Some(Final {
            status: receipt.status,
            reason: receipt.reason,
            detail: receipt.detail.clone(),
            progress: receipt.progress,
            by_end,
        });
        track.resolved = Some(now);
        self.typed_into(&receipt.action_id);
        self.memory_sources();
        let track = &self.world.actions[&receipt.action_id];
        let (agent, reply_id, way) = (track.agent, track.reply_id.clone(), track.way.clone());
        if let Action::Open { .. } = track.action {
            let done_us = (receipt.status == ReceiptStatus::Applied)
                .then_some(receipt.times.inject_end_us)
                .flatten();
            self.works_opened(done_us, way.as_ref().and_then(|way| way.opened.as_deref()));
        }
        let track = &self.world.actions[&receipt.action_id];
        let of = track.task;
        if track.steps {
            let result = Step::Result {
                action_id: receipt.action_id.clone(),
                status: receipt.status,
                reason: receipt.reason,
                detail: receipt.detail.clone(),
                way,
                by_end,
            };
            self.step(of, result);
        }
        self.tell_late(&receipt.action_id);
        // An applied action is recorded when its screen has come to rest, which the shell may
        // have said already.
        self.record_action(&receipt.action_id);
        let tries_again = self.rules().tries_again;
        if let Some(task) = self.task.as_mut().filter(|task| task.id == of) {
            if receipt.status == ReceiptStatus::Failed
                && receipt.reason == Some(Reason::InjectionFailed)
            {
                task.refused_inputs += 1;
                let most = self.config.retry.in_a_row;
                // A persistent task asks ever later instead ([`Session::weigh`]).
                if task.refused_inputs >= most && !tries_again {
                    let detail = self.world.actions[&receipt.action_id]
                        .fin
                        .as_ref()
                        .and_then(|fin| fin.detail.clone())
                        .map_or_else(|| say!("text.no_reason"), Wording::from);
                    let why = say!("end.input_refused", times = most, why = detail);
                    self.end_task(TaskPhase::Failed, why);
                    return;
                }
            } else if receipt.status == ReceiptStatus::Applied {
                task.refused_inputs = 0;
                let track = &self.world.actions[&receipt.action_id];
                if track.steps && !matches!(track.action, Action::Wait { .. }) {
                    task.did(&track.in_pixels, self.config.earlier_tasks.steps);
                }
            }
        }
        if receipt.status == ReceiptStatus::Applied {
            self.carried_out(&receipt.action_id);
            return;
        }
        // Nothing follows an action that was not run: the shell drops the reply's later ones,
        // and the model has to look again.
        let reading = self.agents[agent]
            .mind
            .run
            .as_ref()
            // The line a control was brought into view for says itself that it is not run.
            .is_some_and(|run| run.call.reply_id == reply_id && run.revealing.is_none());
        if reading && self.goes_on_without(agent, &receipt.action_id) {
            // The rest of the round goes on without it.
        } else if reading {
            self.stop_run(agent, Cut::NotRun);
        } else if self.agents[agent].config.thinks() {
            self.thought_in_vain(agent, &reply_id);
        }
    }

    /// Drops the actions nothing refers to any more: recorded, and of no agent's latest reply.
    pub(in crate::session) fn forget_old_actions(&mut self) {
        let mut kept: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let minds = self.agents.iter().map(|agent| &agent.mind);
        for mind in minds.chain(self.policy.set_aside()) {
            kept.extend(mind.unresolved.iter().map(String::as_str));
            kept.extend(mind.thought.open_actions().map(String::as_str));
            if let Some(last) = &mind.last {
                kept.extend(last.cmds.iter().filter_map(|cmd| match &cmd.what {
                    What::Action(id) => Some(id.as_str()),
                    _ => None,
                }));
            }
        }
        self.world
            .actions
            .retain(|id, track| !track.recorded || kept.contains(id.as_str()));
    }

    /// Writes an action's whole path once nothing more about it is to come.
    pub(in crate::session) fn record_action(&mut self, id: &str) {
        self.record_action_now(id, false);
    }

    /// Writes what is known of every action not written yet: the task or the session is over,
    /// and nothing more will come.
    pub(in crate::session) fn record_actions_left(&mut self) {
        let left: Vec<String> = self.world.actions.keys().cloned().collect();
        for id in left {
            self.record_action_now(&id, true);
        }
    }

    fn record_action_now(&mut self, id: &str, as_it_is: bool) {
        let Some(track) = self.world.actions.get_mut(id) else {
            return;
        };
        if track.recorded || (track.open() && !as_it_is) {
            return;
        }
        track.recorded = true;
        let of = track.task;
        // The screen it came to rest on is the newest frame.
        let judged = match &self.world.frame {
            Some(frame) if track.settled.is_some() => {
                Some((frame.meta.frame_id, frame.meta.fresh_elements().cloned()))
            }
            _ => None,
        };
        if let Some((frame_id, table)) = &judged {
            self.records.keep(*frame_id, format!("{id}-judged"));
            if let Some(table) = table {
                self.record_controls(of, *frame_id, table);
            }
        }
        let track = &self.world.actions[id];
        let ms = |at: Option<Instant>| at.map(|at| self.ms(at));
        let stamps = &track.stamps;
        let times = track.times.as_ref();
        let settled = track.settled.as_ref();
        let mut record = json!({
            "kind": "action",
            "action_id": id,
            "reply_id": track.reply_id,
            "agent": self.agents[track.agent].config.name,
            "line": track.line,
            "description": acts_on(&track.line),
            "status": track.fin.as_ref().map(|fin| fin.status),
            "reason": track.fin.as_ref().and_then(|fin| fin.reason),
            "frame_id": stamps.frame_id,
            "frame_captured_shell_us": stamps.frame_captured_us,
            "frame_sent_shell_us": stamps.frame_sent_us,
            "frame_received_core_ms": self.ms(stamps.frame_received),
            "request_sent_core_ms": ms(stamps.request_sent),
            "first_byte_core_ms": ms(stamps.first_byte),
            "first_text_core_ms": ms(stamps.first_text),
            "line_core_ms": self.ms(stamps.line),
            "act_sent_core_ms": self.ms(stamps.act_sent),
            "received_shell_us": times.map(|times| times.received_us),
            "checked_shell_us": times.and_then(|times| times.checked_us),
            "inject_start_shell_us": times.and_then(|times| times.inject_start_us),
            "inject_end_shell_us": times.and_then(|times| times.inject_end_us),
            "first_change_shell_us": settled.and_then(|settled| settled.first_change_us),
            "settled_shell_us": settled.map(|settled| settled.settled_us),
            "settled_timed_out": settled.map(|settled| settled.timed_out),
            "way": track.way,
            "effect": track.effect,
            "judged_frame": judged.map(|(frame_id, _)| frame_id),
            "located": track.located,
            // From the action's first event to its last; done through Accessibility, from the
            // call to the end of the read-back.
            "acted_ms": times.and_then(|times| Some(
                times.inject_end_us?.saturating_sub(times.inject_start_us?) as f64 / 1000.0
            )),
        });
        if track.fin.as_ref().is_some_and(|fin| fin.by_end) {
            record["by_end"] = json!(true);
        }
        // Typed while it was written: `line_core_ms` is when it began.
        if let Some(written) = track.written {
            record["written_core_ms"] = json!(self.ms(written));
        }
        if track.cut_short == Some(CutShort::Reply) {
            record["broke_off"] = json!(true);
        }
        // It may be written when another task begins, or while something is done beside it.
        if of != 0 {
            record["task"] = json!(of);
        }
        self.record(record);
    }
}

/// What the progress card is told of an action besides its line: the protocol's name of its
/// kind, and where it lands on the desktop, in global points, from the basis frame's pixels as
/// the shell converts them.
pub(in crate::session) fn on_screen(
    action: &Action,
    geometry: Geometry,
) -> (String, Vec<[f64; 2]>) {
    let kind = action.kind().to_string();
    let Geometry { image, source, .. } = geometry;
    let to_desktop = |[x, y]: [f64; 2]| {
        [
            source.x + x * source.w / f64::from(image[0]),
            source.y + y * source.h / f64::from(image[1]),
        ]
    };
    let points = match action {
        Action::Click { at, .. }
        | Action::MouseDown { at, .. }
        | Action::MouseUp { at, .. }
        | Action::Scroll { at, .. } => at.iter().copied().map(to_desktop).collect(),
        Action::Move { to } => vec![to_desktop(*to)],
        Action::Drag { from, to, .. } => from.iter().chain([to]).copied().map(to_desktop).collect(),
        _ => Vec::new(),
    };
    (kind, points)
}
