//! Teams, hands and rounds that somebody writes in a Python file, without Rust and without
//! building the app (docs/extend/python.md, `package/realtime_team.py`).
//!
//! The file runs in a process of its own, one for a session, started when the session is and not
//! in the middle of an action. To the session it is what one written in Rust is: here is a
//! [`ra_core::member::Member`], a [`ra_core::hand::Hand`] and a [`ra_core::round::Round`] whose
//! code is asked over there. So all that the session holds to stays with it: the hand and its
//! permits, of which the file's code gets a number; the budget; the time each step may take; and
//! a stop, a takeover or new words, at which the question to that code is dropped and nobody waits
//! for it. A step the file leaves alone is the base's, and the process is not asked.
//!
//! When its code raises something, hangs or its process ends, what it had under way ends with it,
//! the user is told in a sentence, and the task is paused until they say that it goes on.
//! A process that ended is started again by itself once in a session.

mod host;
mod live;
mod look;
mod member;
mod process;
mod steps;
mod think;
mod wire;

use std::sync::Arc;

use ra_core::AgentConfig;
use ra_core::classes::{Parameter, PartOf, Stated};
use ra_core::hand::Parts;
use ra_core::page::Section;
use ra_words::Wording;
use serde::Deserialize;
use serde_json::Value;

use host::Host;
use process::Process;
pub use process::{Interpreter, Source};

/// A team as its file declares it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Declared {
    pub id: String,
    pub version: u32,
    pub title: Wording,
    pub info: Wording,
    pub params: Vec<Parameter>,
    /// How Settings shows them; without it, one after the other.
    pub page: Option<Vec<Section>>,
    /// It states something of itself: [`stated`] asks what.
    pub config: bool,
    /// It says the next step itself, round after round. Otherwise it gives work to others.
    pub thinks: bool,
}

/// A part of a round, as its file declares it ([`ra_core::classes::Part`]).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeclaredPart {
    pub of: PartOf,
    pub id: String,
    pub title: Wording,
    pub info: Wording,
    pub params: Vec<Parameter>,
    pub page: Option<Vec<Section>>,
}

/// All that a file declares.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Found {
    pub teams: Vec<Declared>,
    pub parts: Vec<DeclaredPart>,
    /// The parts there are without any file of the user's.
    pub ready: Vec<DeclaredPart>,
}

/// Runs the file once, for the teams it declares. This waits. An error is for the user.
pub fn declared(interpreter: &Interpreter, source: &Source) -> Result<Vec<Declared>, String> {
    found(interpreter, source).map(|found| found.teams)
}

/// The same for all that it declares.
pub fn found(interpreter: &Interpreter, source: &Source) -> Result<Found, String> {
    let (_process, made) = Process::start(interpreter, source, &[], None, |_, _| {})?;
    let wrong = |error| format!("{}: {error}.", source.name());
    serde_json::from_value(made).map_err(wrong)
}

/// Runs the file once more, for what the team `id` states with these values, which are as for
/// [`Team::start`]. This waits. An error is for the user.
pub fn stated(
    interpreter: &Interpreter,
    source: &Source,
    id: &str,
    values: &Value,
    agents: &[AgentConfig],
) -> Result<Stated, String> {
    stated_with(interpreter, source, &[], id, values, agents)
}

/// The same for one that has teams of `others` among its values ([`Team::start_with`]).
pub fn stated_with(
    interpreter: &Interpreter,
    source: &Source,
    others: &[Source],
    id: &str,
    values: &Value,
    agents: &[AgentConfig],
) -> Result<Stated, String> {
    let of = Some(("config", host::team(id, values, agents)));
    let (_process, stated) = Process::start(interpreter, source, others, of, |_, _| {})?;
    let wrong = |error| format!("{}: {error}.", source.name());
    serde_json::from_value(stated).map_err(wrong)
}

/// A team of a file at work, for one session. Its process ends when neither this nor the session
/// has it any more.
pub struct Team {
    host: Arc<Host>,
    parts: Parts,
}

impl Team {
    /// Starts the process and makes the team `id` with `values`, those of its parameters by name,
    /// in which whoever does a part of the work is one of `agents` by its name.
    /// This waits: it is for before the session starts. An error is for the user.
    pub fn start(
        interpreter: &Interpreter,
        source: &Source,
        id: &str,
        values: &Value,
        agents: &[AgentConfig],
    ) -> Result<Self, String> {
        Self::start_with(interpreter, source, &[], id, values, agents)
    }

    /// The same for one with teams of `others`, further files, among its values: they run in its
    /// process.
    pub fn start_with(
        interpreter: &Interpreter,
        source: &Source,
        others: &[Source],
        id: &str,
        values: &Value,
        agents: &[AgentConfig],
    ) -> Result<Self, String> {
        let make = host::team(id, values, agents);
        let (host, parts) = Host::start(interpreter, source, others, id, make)?;
        Ok(Self { host, parts })
    }

    /// What the session works with: the team as the outermost member, by its id, when it has
    /// a `run`, and the hands, rounds and members it brings.
    pub fn parts(&self) -> Parts {
        self.parts.clone()
    }

    /// Returns once the file's code has nothing more to do about what came to it, with how many
    /// messages went to it and from it. For a test whose clock stands still meanwhile.
    pub async fn settled(&self) -> u64 {
        self.host.settled().await
    }
}
