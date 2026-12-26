//! What a client outside the shell says to the task it gave ([`crate::Outside::Say`]).
//!
//! It steers the task, and answers what the task asks in words. It is not the user's word: it lifts
//! no stop, takes back no refusal of theirs, does not answer whether a policy is written, lets no
//! paused task go on, does not end what they do at the machine, and is nothing they want remembered.

use crate::Said;
use crate::instant::stops;
use crate::session::{Session, TaskState};

impl Session {
    /// The task under way.
    pub(in crate::session) fn under_way(&self) -> Option<u64> {
        let task = self.task.as_ref();
        task.filter(|task| task.state != TaskState::Ended)
            .map(|task| task.id)
    }

    /// `text` from `client` for the task `task`, and for no other.
    pub(in crate::session) fn client_says(
        &mut self,
        client: &str,
        task: u64,
        text: String,
    ) -> Said {
        if self.under_way() != Some(task) {
            return Said::Over;
        }
        if self.paused() {
            self.keep_for_later(text);
            return Said::Kept;
        }
        if stops(&text, &self.config.instant) {
            self.stop_for(client);
        } else if !self.instant(&text, None) {
            if let Some(guess) = self.speculation.take() {
                self.drop_speculation(guess, None, "a client said something");
            }
            self.works_said(&text);
            let state = self.task.as_ref().expect("it is under way").state;
            self.steered(state, &text);
        }
        Said::Told
    }
}
