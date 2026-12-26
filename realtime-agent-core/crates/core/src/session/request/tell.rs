//! What an agent is told: a mailbox for each, and one way into it, [`Session::tell`]. Whoever has
//! something to say says to whom, and need not know what kind of agent that is, when it hears,
//! or whether a request of its is out.
//!
//! - One that is asked reply by reply hears with its next request (`Session::compose`).
//! - A team that thinks hears with its next round, and has it before it from then on (`info.rs`).
//! - Live at work hears with the next it is told of its work, or in the answer of the call whose
//!   lines are being carried out (`live/work.rs`, `live/act.rs`). What it is told as the one that
//!   looks on it hears as soon as neither side speaks (`live/mod.rs`).
//! - A command-line agent hears at once, as words to its job, or once the user has said yes to them
//!   (`jobs.rs`).
//!
//! Whoever makes a request takes what there is to tell and a [`Token`] of it ([`Mail::take`]), and
//! gives the token back when the request has gone out ([`Mail::told`]). What came in between was not
//! in it and stays for the next; a token that is never given back told nothing, and all is still
//! there. When nothing comes of a request that went out, what it told goes in again
//! ([`Mail::not_told`]).

use std::time::Duration;

use tokio::time::Instant;

use crate::session::Session;

/// A note to the one that looks on goes this long after the one before it, or after the job it is
/// of began, with all that came since: a step every second or two would fill the model's context
/// and its turns.
const NOTE_EVERY: Duration = Duration::from_secs(4);

pub(in crate::session) enum Whom {
    /// The one that acts.
    Acts,
    Agent(usize),
    /// The command-line agent that does the work of this number.
    Job(u64),
    /// Everybody who looks on while others act: Live, as long as it is on.
    LooksOn,
}

/// A sentence for an agent. One from the session that can wait is made of its text alone.
#[derive(Default)]
pub(in crate::session) struct Note {
    pub(in crate::session) text: String,
    /// The other agent whose words they are.
    pub(in crate::session) from: Option<String>,
    /// It does not wait for what makes the agent look by itself.
    pub(in crate::session) at_once: bool,
    /// Live, where it looks on, says it to the user.
    pub(in crate::session) aloud: bool,
}

impl Note {
    pub(in crate::session) fn at_once(text: impl Into<Note>) -> Self {
        Self {
            at_once: true,
            ..text.into()
        }
    }
}

impl From<String> for Note {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

impl From<&str> for Note {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl Session {
    /// Tells `whom` something. Returns why it will not hear it, where that is known at once: only a
    /// command-line agent may refuse.
    pub(in crate::session) fn tell(&mut self, whom: Whom, note: impl Into<Note>) -> Option<String> {
        let note = note.into();
        let i = match whom {
            Whom::Acts => self.actor,
            Whom::Agent(i) => i,
            Whom::Job(work) => return self.cli_hears(work, note.text),
            Whom::LooksOn => {
                if let Some(live) = self.live_mode.looks_on() {
                    live.hears(note);
                }
                return None;
            }
        };
        let mind = &mut self.agents[i].mind;
        if note.at_once {
            mind.wakes();
        }
        mind.mail.comes(note.from, note.text);
        None
    }
}

// ---- an agent's own mailbox ----

/// What an agent is to be told and has not been.
#[derive(Default)]
pub(in crate::session) struct Mail {
    letters: Vec<Letter>,
    /// How many have come so far, which numbers them.
    came: u64,
    /// What was told with requests that nothing came of, as it was worded there.
    again: String,
}

struct Letter {
    number: u64,
    from: Option<String>,
    text: String,
}

/// What an agent is told with one request.
#[derive(Default)]
pub(in crate::session) struct Heard {
    /// It was told this before, and nothing came of it.
    pub(in crate::session) again: String,
    pub(in crate::session) notes: Vec<String>,
    /// The words of other agents, each with whose they are.
    pub(in crate::session) inbox: Vec<(String, String)>,
}

/// Which letters a request holds: those that had come when it was made. The default holds none.
#[derive(Debug, Default)]
pub(in crate::session) struct Token(u64);

impl Mail {
    fn comes(&mut self, from: Option<String>, text: String) {
        let number = self.came;
        self.came += 1;
        self.letters.push(Letter { number, from, text });
    }

    /// What a request that is made now tells. It stays here until its token is given back.
    pub(in crate::session) fn take(&self) -> (Heard, Token) {
        let mut heard = Heard {
            again: self.again.clone(),
            ..Heard::default()
        };
        for Letter { from, text, .. } in &self.letters {
            match from {
                Some(from) => heard.inbox.push((from.clone(), text.clone())),
                None => heard.notes.push(text.clone()),
            }
        }
        (heard, Token(self.came))
    }

    /// The request of this token has gone out.
    pub(in crate::session) fn told(&mut self, token: Token) {
        self.letters.retain(|letter| letter.number >= token.0);
        self.again.clear();
    }

    /// Nothing came of the request that went out last, which told the agent `words`. They go before
    /// what is new in the next one, as they stood: the agent's results and what the user said are
    /// among them.
    pub(in crate::session) fn not_told(&mut self, words: String) {
        self.again = words;
    }

    /// Takes out the session's notes that came after this token was taken.
    pub(in crate::session) fn since(&mut self, token: Token) -> Vec<String> {
        let new = |letter: &mut Letter| letter.number >= token.0 && letter.from.is_none();
        let new = self.letters.extract_if(.., new);
        new.map(|letter| letter.text).collect()
    }

    pub(in crate::session) fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    /// Whether another agent's words are among it.
    pub(in crate::session) fn has_words(&self) -> bool {
        self.letters.iter().any(|letter| letter.from.is_some())
    }

    /// The agent is not told `text` any more.
    pub(in crate::session) fn drops(&mut self, text: &str) {
        self.letters.retain(|letter| letter.text != text);
    }

    /// The agent is told nothing of what came until now.
    pub(in crate::session) fn drops_all(&mut self) {
        self.letters.clear();
    }

    /// Whoever has this mailbox hears what came to `other`.
    pub(in crate::session) fn takes_over(&mut self, other: &mut Mail) {
        for letter in other.letters.drain(..) {
            self.comes(letter.from, letter.text);
        }
    }
}

// ---- the one that looks on ----

/// What Live is to hear while it looks on.
pub(in crate::session) struct Onlooker {
    notes: Vec<String>,
    /// What it is to say to the user.
    says: Vec<String>,
    /// The notes do not wait for their time.
    at_once: bool,
    /// When the last of them went, or the job began that they are of.
    since: Instant,
}

impl Onlooker {
    pub(in crate::session) fn new(now: Instant) -> Self {
        Self {
            notes: Vec::new(),
            says: Vec::new(),
            at_once: false,
            since: now,
        }
    }

    fn hears(&mut self, note: Note) {
        self.at_once |= note.at_once;
        match note.aloud {
            true => self.says.push(note.text),
            false => self.notes.push(note.text),
        }
    }

    /// A job began that it is told the steps of.
    pub(in crate::session) fn job_begins(&mut self) {
        self.since = Instant::now();
    }

    /// It is not told the notes there are any more; what it is to say it still says.
    pub(in crate::session) fn drops_notes(&mut self) {
        self.notes.clear();
    }

    /// When it is to hear what there is; `None` when there is nothing.
    pub(in crate::session) fn due(&self, now: Instant) -> Option<Instant> {
        if self.notes.is_empty() && self.says.is_empty() {
            return None;
        }
        let waits = self.says.is_empty() && !self.at_once;
        Some(if waits { self.since + NOTE_EVERY } else { now })
    }

    /// Takes out the notes alone.
    pub(in crate::session) fn take_notes(&mut self, now: Instant) -> Vec<String> {
        self.at_once = false;
        self.since = now;
        std::mem::take(&mut self.notes)
    }

    /// Takes out what there is: the notes, and what it is to say.
    pub(in crate::session) fn take(&mut self, now: Instant) -> (Vec<String>, Vec<String>) {
        self.at_once = false;
        self.since = now;
        (
            std::mem::take(&mut self.notes),
            std::mem::take(&mut self.says),
        )
    }
}
