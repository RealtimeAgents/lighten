//! A password typed for the user is in no file ([`ra_model::Passwords`]). A text that is typed
//! while the front window lists a password field is hidden from the moment its model writes it, and
//! shown again when the shell says that it went elsewhere ([`ra_protocol::Way::passwords`]).

use ra_protocol::{Action, ElementRole, Platform};
use ra_words::Wording;

use crate::progress::Step;
use crate::session::Session;

impl Session {
    /// Whether a text typed now may go into a password field. While one has the keyboard the
    /// shell hides the screen, and lists nothing.
    pub(in crate::session) fn password_field_about(&self) -> bool {
        let listed = (self.world.frame.as_ref()).and_then(|frame| frame.meta.elements.as_ref());
        self.screen_hidden()
            || listed.is_some_and(|listed| {
                (listed.items.iter()).any(|item| item.role == ElementRole::PasswordField)
            })
    }

    /// `action` is about to be sent.
    pub(in crate::session) fn may_be_password(&self, action: &Action) {
        if let Action::Type { text } = action
            && self.password_field_about()
        {
            self.records.passwords().may_be(text);
        }
    }

    /// A model wrote these commands, which are about to be written down.
    pub(in crate::session) fn may_have_passwords(&self, commands: &str) {
        if self.password_field_about() {
            self.records.passwords().may_be_in(commands);
            for line in commands.lines().filter(|line| self.spells(line)) {
                self.records.passwords().may_be(line.trim());
            }
        }
    }

    /// Whether `line` presses a sign in a page that has a password field: one spelled key by key would
    /// be in each of them. Such a line is refused, and hidden.
    pub(in crate::session) fn spells(&self, line: &str) -> bool {
        self.platform == Platform::Page
            && self.password_field_about()
            && ra_commands::presses_a_sign(line)
    }

    /// The last receipt of an action is there.
    pub(in crate::session) fn typed_into(&self, action_id: &str) {
        let track = &self.world.actions[action_id];
        if let Action::Type { text } = &track.action {
            let passwords = track.way.as_ref().and_then(|way| way.passwords.as_deref());
            self.records.settled(text, passwords);
        }
    }

    /// A step as it is told: who follows a task may keep what is told of it, a phone or a terminal.
    pub(in crate::session) fn without_passwords(&self, mut step: Step) -> Step {
        let Some(hides) = self.records.passwords().now() else {
            return step;
        };
        let hide = |text: &mut String| *text = hides.text(text).into_owned();
        let hide_said =
            |said: &mut Wording| *said = said.map(&|text| hides.text(text).into_owned());
        match &mut step {
            Step::Action {
                line, description, ..
            } => {
                hide(line);
                description.iter_mut().for_each(hide);
            }
            Step::Result {
                detail: Some(detail),
                ..
            } => hide(detail),
            Step::Confirm { text, about, .. } => {
                hide_said(text);
                let sends = about.iter_mut().filter_map(|about| about.sends.as_mut());
                sends.for_each(hide);
            }
            Step::Start { text, .. }
            | Step::User { text }
            | Step::Effect { text, .. }
            | Step::Ask { text }
            | Step::Remember { text, .. }
            | Step::Job { text, .. } => hide(text),
            Step::Say { text, .. } | Step::Pause { text, .. } | Step::End { text, .. } => {
                hide_said(text);
            }
            _ => {}
        }
        step
    }
}
