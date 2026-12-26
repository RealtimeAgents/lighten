//! While the user types a password, or a password manager is in front, the screen goes to no
//! model: the shell says so ([`StatusCode::ScreenHidden`]) and sends the frames' pictures all
//! black, without the window's title or its controls, until it says it shows the screen again
//! ([`StatusCode::ScreenShown`]). Meanwhile no agent is asked, Live is sent no frame, no frame is
//! kept for `recent` or for "this", no close-up is asked and the judge is not asked; the panel
//! says why. The masks of password fields alone miss a field the accessibility data does not show.
//!
//! [`StatusCode::ScreenHidden`]: ra_protocol::StatusCode::ScreenHidden
//! [`StatusCode::ScreenShown`]: ra_protocol::StatusCode::ScreenShown

use ra_words::{Wording, say};

use crate::session::Session;

impl Session {
    /// The shell hides the screen from the models from its next frame on, for `why`, or shows
    /// it again.
    pub(in crate::session) fn on_hiding(&mut self, hidden: bool, why: Option<Wording>) {
        if self.hiding == hidden {
            return;
        }
        self.hiding = hidden;
        let text = match (hidden, why.filter(|why| !why.trim().is_empty())) {
            (true, Some(why)) => say!("notice.screen_hidden_as", why = why),
            (true, None) => say!("notice.screen_hidden"),
            (false, _) => say!("notice.screen_shown"),
        };
        self.notice(text);
    }

    /// Whether the newest picture goes to no model: the shell hides the screen, or the picture
    /// is one it sent while it did (a frame without a picture of its own keeps the one before),
    /// or it is of a display that is looked at no more (`screens.rs`).
    pub(in crate::session) fn screen_hidden(&self) -> bool {
        self.hiding
            || self.screens.goes_over()
            || self.world.frame.as_ref().is_some_and(|frame| frame.hidden)
    }
}
