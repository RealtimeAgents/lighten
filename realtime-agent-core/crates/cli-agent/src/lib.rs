//! Command-line agents the user has installed, such as those that write code: a job goes to one
//! in words, and what it does comes back as [`Event`]s.
//!
//! [`CliAgents`] and [`Job`] are all that the core knows of them. [`Acp`] is what starts a real
//! one: any program that speaks the Agent Client Protocol, and those the app knows and connects itself
//! ([`known`]).

mod acp;
mod asked;
#[cfg(windows)]
mod family_windows;
mod known;
pub mod process;

use std::path::PathBuf;

use ra_protocol::About;
use ra_words::Wording;
use serde::Deserialize;

pub use acp::Acp;
pub use asked::visible;
pub use known::{Known, is_there, known};

/// Where an agent works when neither its job nor the configuration says it: a folder in the user's own,
/// made when it is first needed.
pub const USUAL_FOLDER: &str = "~/Lighten";

/// A command-line agent as the user configured it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliAgent {
    /// What the model and the user call it.
    pub name: String,
    /// What starts it so that it speaks the Agent Client Protocol on its standard input and
    /// output, as typed in a terminal: a program, by its name or its path, and its arguments.
    /// Quotes and a backslash hold a space; no shell reads it. Of a kind that the app has a
    /// connector for, it is the agent's own program alone, as `claude`.
    pub command: String,
    /// Which of those the app knows it is ([`known::Known::id`]): that says how it is connected and
    /// what the next three do not say.
    #[serde(default)]
    pub kind: Option<String>,
    /// The folder it works in, from `/` or `~`, when a job names none. Empty: [`USUAL_FOLDER`].
    #[serde(default)]
    pub folder: String,
    /// What it is for, in words for the model.
    #[serde(default)]
    pub about: String,
    /// The mode it is put in before it gets its work, by the agent's own name for it, such as one
    /// in which it asks before it changes something. Empty, and of no known kind: the one it starts
    /// in, which its own settings say.
    #[serde(default)]
    pub mode: String,
    /// It is no command but this app's own agent in a browser of its own. No configuration says
    /// it here.
    #[serde(skip)]
    pub browser: bool,
}

impl CliAgent {
    /// The browser, called `name`.
    pub fn browser(name: &str) -> Self {
        Self {
            name: name.into(),
            command: String::new(),
            kind: None,
            folder: String::new(),
            about: String::new(),
            mode: String::new(),
            browser: true,
        }
    }

    /// One of those the app knows, as it is without a word of the user's.
    pub fn of(known: &Known) -> Self {
        Self {
            command: known.command.clone(),
            kind: Some(known.id.clone()),
            browser: false,
            ..Self::browser(&known.name)
        }
    }

    /// What the app knows of its kind.
    pub fn known(&self) -> Option<&'static Known> {
        let kind = self.kind.as_ref()?;
        known().iter().find(|known| known.id == *kind)
    }

    /// Where it works, unless its job says another folder.
    pub fn works_in(&self) -> &str {
        match self.folder.as_str() {
            "" => USUAL_FOLDER,
            folder => folder,
        }
    }

    /// What it is for: as the configuration says, else as is known of its kind.
    pub fn purpose(&self) -> &str {
        self.or_known(&self.about, |known| &known.about)
    }

    fn works_in_mode(&self) -> &str {
        self.or_known(&self.mode, |known| &known.mode)
    }

    fn or_known<'a>(
        &'a self,
        own: &'a str,
        of: impl Fn(&'static Known) -> &'static str,
    ) -> &'a str {
        match own.trim() {
            "" => self.known().map_or("", of),
            own => own,
        }
    }
}

/// What a job reports. The last one is [`Event::Done`], [`Event::Failed`] or
/// [`Event::Stopped`]; by then its process and all that it started are gone.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// It is ready and works in this mode of its own: the mode's name, and what the agent says of
    /// it. Not every agent has modes.
    Mode { name: String, about: String },
    /// What the agent says or does now, in its own words.
    Progress(String),
    /// Where it is now, in words for the user alone: from one that has them, in place of what
    /// [`Event::Progress`] says to the model that handed it the work.
    At(Wording),
    /// It goes on only with the user's yes or no ([`Job::answer`]) to this: `text` says all of
    /// what it wants to do.
    Asks {
        request: u64,
        text: Wording,
        /// The same as facts, where whoever asks knows them ([`ra_protocol::Confirm::about`]).
        about: Option<Box<About>>,
    },
    /// What it asked is to be answered no more: it takes another way, or cannot do it now.
    AsksNoMore { request: u64 },
    /// The file its own records go to.
    Records(PathBuf),
    /// What it says it has used so far, in all.
    Usage(Usage),
    /// It finished; its last words.
    Done(String),
    /// It could not be started, broke off, or gave up: why, in words for the user and the model.
    Failed(String),
    /// It was cancelled ([`Job::cancel`]).
    Stopped,
}

/// What an agent reports of its own use. Its bill goes to the user's login with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// The tokens in its context.
    pub context_tokens: u64,
    /// What the job has cost and in which unit, a currency or another such as credits; `None`
    /// when the agent does not say.
    pub cost: Option<(f64, String)>,
}

pub type Events = Box<dyn Fn(Event) + Send + Sync>;

/// What starts jobs.
pub trait CliAgents: Send + Sync {
    /// Hands `work` to `agent` and returns at once, on a tokio runtime; `events` gets what
    /// becomes of it.
    fn start(&self, agent: &CliAgent, work: &str, events: Events) -> Box<dyn Job>;
}

/// A job under way. Dropping it cancels it.
pub trait Job: Send {
    /// More words for it. It reads them when it is through with what it was told before.
    fn say(&self, text: &str);
    /// The user's word on what it asked for ([`Event::Asks`]), for this one time.
    fn answer(&self, request: u64, yes: bool);
    fn cancel(&self);
}
