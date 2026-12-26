//! A long text is typed while its model is still writing it: the action goes to the shell with
//! what there is of the text ([`ra_protocol::Act::more`]), and the rest follows as it comes
//! ([`TypeMore`]). It is one action all the way, checked, asked about, counted and judged as if
//! its line had come at once. Where the shell cannot, or something is to come between the line
//! and its action (a question, a review, a hand of the agent's own, a wait), the whole line is
//! waited for.

use ra_commands::{Command, Space, parse};
use ra_protocol::{Action, Cancel, CancelTarget, CoreMessage, TypeMore};
use tokio::time::Instant;

use crate::member::Did;
use crate::session::{Cut, CutShort, Flow, Run, Session, What};

/// The text a reply is writing and the shell is typing.
pub(in crate::session) struct Typing {
    action_id: String,
    /// How the reply goes on after its line.
    flow: Flow,
}

/// The text a line that types one types.
fn text_of(line: &str, space: &Space) -> String {
    match parse(line, space) {
        Ok(Some(Command::Act(Action::Type { text }))) => text,
        _ => unreachable!("`Lines::begun` gives no other line"),
    }
}

impl Session {
    /// Types what there is of the text that `run`, whose complete lines are all read, is writing
    /// now. Returns whether it left a line to read before that: the click on the control the text
    /// goes into.
    pub(in crate::session) fn type_on(&mut self, i: usize, run: &mut Run) -> bool {
        let Some(typing) = &run.typing else {
            return self.begins_typing(i, run);
        };
        if let Some(line) = run.lines.as_ref().and_then(|lines| lines.begun(0)) {
            let text = text_of(line, &run.call.space);
            self.text_follows(&typing.action_id, line, text, false);
        }
        false
    }

    fn begins_typing(&mut self, i: usize, run: &mut Run) -> bool {
        let least = self.config.type_while_writing as usize;
        let may = least > 0
            && self.types_more
            && !self.config.read_only()
            && run.acting
            && i == self.actor
            && self.has_right(i)
            && run
                .after_epoch
                .is_none_or(|epoch| self.world.epoch > epoch)
            && !self.at_most_actions()
            // What the whole line would wait for, or be refused for.
            && run.confirm.is_none()
            && run.answer.is_none()
            && run.awaited.is_none()
            && run.looks.is_empty()
            && !self.path(i).checked()
            && !self.password_field_about()
            && self.replaced.with(i).hand.is_none();
        let Some(lines) = run.lines.as_mut().filter(|_| may) else {
            return false;
        };
        let Some(line) = lines.begun(least).map(str::to_string) else {
            return false;
        };
        let now = Instant::now();
        if let Some(click) = lines.take_click() {
            run.backlog.push_back((click, now, Some(line)));
            return true;
        }
        let action = Action::Type {
            text: text_of(&line, &run.call.space),
        };
        // Refused, the whole line will be too, and say so.
        if let Ok(flow) = self.sends_beginning(i, run, &line, now, action)
            && let Some(What::Action(id)) = run.cmds.last().map(|cmd| &cmd.what)
        {
            run.typing = Some(Typing {
                action_id: id.clone(),
                flow,
            });
        }
        false
    }

    /// Sends what `text`, which `line` types, has beyond what was sent of it.
    fn text_follows(&mut self, action_id: &str, line: &str, text: String, last: bool) {
        let track = self.world.actions.get_mut(action_id).expect("it was sent");
        let Action::Type { text: sent } = &mut track.action else {
            unreachable!("only a text is typed while it is written")
        };
        let more = text[sent.len()..].to_string();
        if more.is_empty() && !last {
            return;
        }
        *sent = text;
        track.line = line.to_string();
        self.send(CoreMessage::TypeMore(TypeMore {
            action_id: action_id.to_string(),
            text: more,
            last,
        }));
    }

    /// The line whose text is being typed is complete, as `line`, which came at `at`.
    pub(in crate::session) fn typed_all(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
    ) -> Flow {
        let typing = run.typing.take().expect("the caller saw it");
        let text = text_of(line, &run.call.space);
        self.text_follows(&typing.action_id, line, text, true);
        let track = self.world.actions.get_mut(&typing.action_id);
        track.expect("it was sent").written = Some(at);
        self.text_stands(i, run, &typing.action_id);
        typing.flow
    }

    /// `run` is over in the middle of the text it was writing. What was typed of it stays, and
    /// the action and its line are what was typed; where the user cut in, or the right to act is
    /// gone, nothing more of it is typed.
    pub(in crate::session) fn breaks_off(&mut self, i: usize, run: &mut Run, typing: Typing) {
        let action_id = typing.action_id;
        let track = self.world.actions.get_mut(&action_id);
        let track = track.expect("it was sent");
        // Stopped at the shell, its receipt says how far it came.
        if track.fin.is_none() {
            track.cut_short = Some(CutShort::TakenBack);
            match run.stopped {
                // The whole reply is taken back, by who cut in (`interrupt`).
                Some(Cut::Steered | Cut::Taken) => {}
                Some(Cut::Lost | Cut::Over) => self.send(CoreMessage::Cancel(Cancel {
                    target: CancelTarget::Actions {
                        action_ids: vec![action_id.clone()],
                    },
                })),
                _ => {
                    track.cut_short = Some(CutShort::Reply);
                    self.send(CoreMessage::TypeMore(TypeMore {
                        action_id: action_id.clone(),
                        text: String::new(),
                        last: true,
                    }));
                }
            }
        }
        self.text_stands(i, run, &action_id);
    }

    /// No more of the text comes: what is told, looked for and typed next goes by all of it.
    fn text_stands(&mut self, i: usize, run: &mut Run, action_id: &str) {
        let track = self.world.actions.get_mut(action_id).expect("it was sent");
        let line = track.line.clone();
        *run.read.last_mut().expect("its line was read") = line.clone();
        run.cmds.last_mut().expect("its line was read").line = line.clone();
        self.agent_did(i, || Did::Sent(line));
    }
}
