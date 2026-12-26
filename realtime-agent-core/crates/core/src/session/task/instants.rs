//! Instant commands in a session ([`crate::instant`]): the phrase's action is sent as soon as
//! the acting agent holds the right to act, as an action of no model reply (`alone.rs`), so the gate
//! checks it like any other and a reply under way is neither dropped with it nor cut by it.

use std::collections::VecDeque;

use ra_commands::{Command, Points, Space, parse};
use ra_protocol::{Cancel, CancelTarget, CoreMessage, Epoch, ReceiptStatus};
use ra_words::say;
use serde_json::json;
use tokio::time::Instant;

use super::breaks::Break;
use super::operations::By;
use crate::instant::{Does, find};
use crate::session::action::alone::{self, Alone};
use crate::session::request::tell::Whom;
use crate::session::{Session, Stamps, TaskState};
use crate::{StoppedBy, TaskPhase};

#[derive(Default)]
pub(in crate::session) struct Instants {
    /// Matched, waiting for the right to act and a frame.
    pending: VecDeque<Pending>,
    /// Sent and not over yet: the action's id and what was shown for it.
    sent: Vec<(String, String)>,
    count: u64,
}

struct Pending {
    /// The task it is part of, or the operation that it is.
    task: u64,
    show: String,
    line: String,
    matched: Instant,
    /// It is sent under an epoch after this one: the shell voids the epoch the user's words
    /// arrived under while an agent holds the right, and an action sent under it is refused.
    after_epoch: Option<Epoch>,
}

impl Instants {
    /// Whether one waits for the right to act.
    pub(in crate::session) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether one waits, or its action is not over.
    pub(in crate::session) fn busy(&self) -> bool {
        !self.pending.is_empty() || !self.sent.is_empty()
    }
}

impl Session {
    /// Takes the user's text as an instant command if it is one; returns whether it was. Words
    /// said to a question of the agent's are its answer, whatever they are, unless they stop;
    /// so are words said to a paused task, which its model reads (`pause_talk.rs`).
    /// `voided` is the epoch the shell voids for these words, when it does.
    pub(in crate::session) fn instant(&mut self, text: &str, voided: Option<Epoch>) -> bool {
        let Some(command) = find(text, &self.config.instant).cloned() else {
            return false;
        };
        let under_way = (self.task.as_ref()).filter(|task| task.state != TaskState::Ended);
        let answers = under_way.is_some_and(|task| {
            matches!(
                task.state,
                TaskState::WaitingUser | TaskState::Paused { .. }
            )
        });
        if answers && !matches!(command.does, Does::Stop) {
            return false;
        }
        let under_way = under_way.map(|task| task.id);
        self.record(json!({"kind": "instant", "text": text, "show": command.show}));
        match command.on(self.platform) {
            Does::Line(_) if self.config.requires_proposal() => {
                // Send the request through the working agent and its normal review path.
                return false;
            }
            Does::Line(line) => {
                let task = under_way.unwrap_or_else(|| self.operates(By::User, text));
                self.notice(command.show.clone().into());
                self.instants.pending.push_back(Pending {
                    task,
                    show: command.show,
                    line,
                    matched: Instant::now(),
                    after_epoch: voided,
                });
            }
            Does::Stop => self.stop_by_word(),
            Does::GoOn => unreachable!("it is looked for apart"),
        }
        true
    }

    /// What the stop key does, asked for in words: the shell is told to take back every action
    /// not over, the task under way ends as stopped and the right to act is given up.
    pub(in crate::session) fn stop_by_word(&mut self) {
        self.break_off(Break::Stop {
            silent: true,
            gate: None,
        });
        let under_way = self
            .task
            .as_ref()
            .is_some_and(|task| task.state != TaskState::Ended);
        self.stop_task(StoppedBy::User);
        if !under_way {
            self.notice(say!("notice.stopped"));
        }
    }

    /// What `client`, outside the shell, stops: as the stop key, but the task under way ends as
    /// stopped by the client, and the shell is not told to refuse agents after. Returns that
    /// task.
    pub(in crate::session) fn stop_for(&mut self, client: &str) -> Option<u64> {
        let broke = self.break_off(Break::Stop {
            silent: true,
            gate: None,
        });
        let under_way = self
            .task
            .as_ref()
            .filter(|task| task.state != TaskState::Ended)
            .map(|task| task.id);
        let text = match client {
            ra_protocol::mcp::TERMINAL => say!("end.terminal"),
            client => say!("end.client", client = client),
        };
        let by = StoppedBy::Client;
        self.operation_ends_as(TaskPhase::Stopped(by), text.clone());
        if under_way.is_some() {
            self.end_task(TaskPhase::Stopped(by), text);
        } else if broke.instant {
            self.notice(say!("notice.stopped"));
        }
        under_way
    }

    /// Instant commands and the actions that are not over, when work is broken off.
    pub(super) fn instants_break(&mut self, by: Break<'_>) {
        match by {
            Break::Stop { .. } => self.take_back(),
            // What is on its way goes on, but for the actions of the reply that is cut (`interrupt`).
            Break::Words | Break::Heard { .. } | Break::Begins => {}
            // The right to act goes back with it (`right_break`), and the gate drops what it has. A
            // command said before waits for it.
            Break::Pause | Break::Halt | Break::Ends | Break::Ended | Break::Told => {}
            Break::Left => {}
        }
    }

    /// Instant commands waiting for the right to act are dropped, and the shell is told to take
    /// back every action not over. By itself for the working agent's job that Live stops: Live goes on.
    pub(in crate::session) fn take_back(&mut self) {
        self.instants.pending.clear();
        let mut open: Vec<String> = self
            .world
            .actions
            .iter()
            .filter(|(_, track)| track.fin.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        if !open.is_empty() {
            open.sort();
            self.send(CoreMessage::Cancel(Cancel {
                target: CancelTarget::Actions { action_ids: open },
            }));
        }
    }

    /// The shell will not give the right to act until the user presses the start key: what
    /// waits for it would run long after it was said, so it is dropped.
    pub(in crate::session) fn instants_stopped(&mut self) {
        for pending in std::mem::take(&mut self.instants.pending) {
            self.notice(say!("notice.start_first", what = pending.show));
        }
    }

    /// Sends what can be sent, and says what became of what was sent.
    pub(in crate::session) fn advance_instants(&mut self) {
        self.instants_over();
        if self.has_right(self.actor)
            && !self.screens.goes_over()
            && let Some(frame) = &self.world.frame
        {
            let geometry = frame.meta.geometry;
            let image = geometry.image;
            let [x, y] = frame
                .meta
                .pointer
                .unwrap_or([f64::from(image[0] / 2), f64::from(image[1] / 2)]);
            let space = Space {
                points: Points::Pixels,
                image,
                from: [0.0; 2],
            };
            let (basis, captured_us, sent_us, received) = (
                frame.meta.frame_id,
                frame.meta.captured_us,
                frame.sent_us,
                frame.received,
            );
            let epoch = self.world.epoch;
            while let Some(pending) = self
                .instants
                .pending
                .pop_front_if(|pending| pending.after_epoch.is_none_or(|voided| epoch > voided))
            {
                let line = pending.line.replace("X Y", &format!("{x} {y}"));
                let action = match parse(&line, &space) {
                    Ok(Some(Command::Act(action))) => action,
                    Ok(_) => unreachable!("every line of the table is an action"),
                    // The pointer comes from the shell, which may put it off its own frame.
                    Err(error) => {
                        self.notice(say!(
                            "notice.not_done_as",
                            what = pending.show,
                            why = error.0
                        ));
                        continue;
                    }
                };
                self.instants.count += 1;
                let alone = Alone {
                    by: alone::By::Instant,
                    task: pending.task,
                    agent: self.actor,
                    // The user's own words do not take back what they said before. What does drops
                    // those that wait (`take_back`).
                    work: self.work,
                    id: None,
                    reply_id: format!("instant-{}", self.instants.count),
                    line,
                    action,
                    confirm: None,
                    guard: None,
                    stamps: Stamps {
                        frame_id: basis,
                        frame_captured_us: captured_us,
                        frame_sent_us: sent_us,
                        frame_received: received,
                        request_sent: None,
                        first_byte: None,
                        first_text: None,
                        line: pending.matched,
                        act_sent: Instant::now(),
                    },
                    geometry,
                    // In a task the model hears of it, and the user has seen what they said.
                    step: (self.operation_of(pending.task)).map(|_| pending.show.clone()),
                };
                let Ok(action_id) = self.goes_alone(alone, |_, _| Ok(None)) else {
                    unreachable!("the right to act is held");
                };
                self.instants.sent.push((action_id, pending.show));
            }
        }
    }

    /// Whether the action of one is on its way.
    pub(in crate::session) fn instants_act(&self) -> bool {
        let mut sent = self.instants.sent.iter();
        sent.any(|(id, _)| self.is_on_its_way(id))
    }

    /// Whether one of the operation `id` still waits to be sent.
    pub(super) fn instants_wait(&self, id: u64) -> bool {
        self.instants.pending.iter().any(|one| one.task == id)
    }

    /// Whether one of the operation `id` waits, or its action is not over.
    pub(super) fn instants_of(&self, id: u64) -> bool {
        let mut sent = self.instants.sent.iter();
        let actions = &self.world.actions;
        self.instants_wait(id)
            || sent.any(|(sent, _)| actions.get(sent).is_some_and(|track| track.task == id))
    }

    /// The sent ones about which nothing more is to come: the user hears of one that did not
    /// run, and the acting agent of a task of every one, with its next request.
    fn instants_over(&mut self) {
        let mut k = 0;
        while k < self.instants.sent.len() {
            let (id, show) = &self.instants.sent[k];
            let Some(track) = self.world.actions.get(id) else {
                // A new task began and forgot it.
                self.instants.sent.remove(k);
                continue;
            };
            let Some(fin) = track.fin.as_ref().filter(|_| !track.open()) else {
                k += 1;
                continue;
            };
            let show = show.clone();
            let outcome = track.outcome().expect("its last receipt has come");
            let note = format!(
                "On the user's word, without asking you: `{}` -> {outcome}",
                track.line
            );
            let failed = (fin.status != ReceiptStatus::Applied).then(|| match &fin.detail {
                Some(why) => say!("notice.not_done_as", what = show, why = why),
                None => say!("notice.not_done", what = show),
            });
            self.instants.sent.remove(k);
            if let Some(text) = failed {
                self.notice(text);
            }
            if self
                .task
                .as_ref()
                .is_some_and(|task| task.state != TaskState::Ended)
            {
                self.tell(Whom::Acts, note);
            }
        }
    }
}
