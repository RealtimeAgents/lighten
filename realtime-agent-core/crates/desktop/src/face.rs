//! What the core shows, handed over to the thread with the windows.

use std::sync::Arc;

use ra_core::{Progress, Standing};
use ra_embed::ShellCommand;
use ra_protocol::{Confirm, Show};
use ra_shell::session::Face;
use ra_words::Wording;

/// One thing of a session's for the screen.
#[derive(Debug)]
pub enum Shown {
    Display(u32),
    Show(Show),
    Question(Option<Confirm>),
    Step(Box<Progress>),
    Driver(Option<String>),
    Stands(Box<Standing>),
    /// One of the core's `live_*`.
    Live(ShellCommand),
    Ended(Option<Wording>),
}

pub struct Screen {
    pub tell: Arc<dyn Fn(Shown) + Send + Sync>,
    /// Whether the mouse is over a window of the app's own.
    pub has_pointer: fn() -> bool,
}

impl Face for Screen {
    fn display(&self, id: u32) {
        (self.tell)(Shown::Display(id));
    }

    fn show(&self, show: Show) {
        (self.tell)(Shown::Show(show));
    }

    fn question(&self, question: Option<&Confirm>) {
        (self.tell)(Shown::Question(question.cloned()));
    }

    fn step(&self, step: Progress) {
        (self.tell)(Shown::Step(Box::new(step)));
    }

    fn driver(&self, name: Option<String>) {
        (self.tell)(Shown::Driver(name));
    }

    fn stands(&self, standing: Standing) {
        (self.tell)(Shown::Stands(Box::new(standing)));
    }

    fn live(&self, command: ShellCommand) {
        (self.tell)(Shown::Live(command));
    }

    fn ended(&self, error: Option<Wording>) {
        (self.tell)(Shown::Ended(error));
    }

    fn has_pointer(&self) -> bool {
        (self.has_pointer)()
    }
}
