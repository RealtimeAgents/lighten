//! What Live asks of the app ([`ra_shell::live::controller::Host`]), on the thread with the windows.

use std::cell::RefCell;
use std::sync::Arc;

use ra_protocol::Micros;
use ra_shell::live::Audio;
use ra_shell::live::controller::{Host, Lack, Prepared, Shows};
use ra_shell::pages::Talks;
use ra_words::{Wording, say};
use serde_json::{Value, json};

use super::services::Services;
use super::{Tell, Told};

/// The microphone and the speakers of a computer.
pub trait Ears: Send + Sync {
    /// What is not there for Live to hear, in words for the user.
    fn lacks(&self) -> Option<Wording>;
    /// Where the user chooses them, in words.
    fn settings(&self) -> Wording;
    /// Without `aloud` nothing is played.
    fn open(&self, aloud: bool) -> Box<dyn Audio>;
    /// A clock that stands still while the computer sleeps.
    fn awake(&self) -> Micros;
}

/// One session's.
pub struct Around {
    pub tell: Tell,
    /// The session's.
    pub number: u64,
    pub services: Arc<Services>,
    pub ears: Arc<dyn Ears>,
    pub talks: Talks,
    /// Why the core would not turn it on, as it said last.
    pub why_not: RefCell<Option<Wording>>,
}

impl Around {
    /// Why Live cannot be turned on now, and the page of Settings that has to do with it.
    pub fn lack(&self) -> Option<Lack> {
        let voice = |words| Lack {
            words,
            page: "voice",
        };
        let why = self.why_not.borrow().clone().map(voice);
        why.or_else(|| self.missing(true))
    }

    fn has_key(&self, talks: &Talks) -> bool {
        let key = talks.key.as_ref();
        key.is_none_or(|key| self.services.pages.has_key(key))
    }

    /// Who Live talks with when it is turned on now: as this session has it, or, while the key for
    /// that is not there, as one that starts now would.
    fn talks(&self) -> Talks {
        let now = (!self.has_key(&self.talks)).then(|| self.services.pages.talks().ok());
        now.flatten().unwrap_or_else(|| self.talks.clone())
    }

    fn no_key(&self) -> Option<Lack> {
        let talks = self.talks();
        (!self.has_key(&talks)).then(|| Lack {
            words: say!("live.needs_key", voices = talks.voices),
            page: "models",
        })
    }

    /// What the first-time sheet names: `live.ready`.
    pub fn sheet(&self) -> Value {
        let mut sheet = self.talks().sheet;
        sheet["idle_minutes"] = json!(self.talks.idle_off_s.unwrap_or(300.0) / 60.0);
        sheet
    }
}

impl Host for Around {
    fn show(&self, shows: Shows) {
        (self.tell)(Told::LiveShows(self.number, shows));
    }

    fn why_not(&self) -> Option<Wording> {
        self.why_not.borrow().clone()
    }

    fn missing(&self, devices: bool) -> Option<Lack> {
        let deaf = || {
            let words = self.ears.lacks().filter(|_| devices)?;
            Some(Lack {
                words,
                page: "voice",
            })
        };
        self.no_key().or_else(deaf)
    }

    fn open_settings(&self, page: &'static str) {
        (self.tell)(Told::Settings(page));
    }

    fn consented(&self) -> bool {
        self.services.pages.agreed_to(&self.talks().who)
    }

    fn keep_consent(&self) {
        // At once: a session that starts now reads it. Not kept, the sheet asks again next time.
        let _ = self.services.pages.agree_to(&self.talks().who);
    }

    fn ask_consent(&self) {
        (self.tell)(Told::AskLive(self.number));
    }

    fn prepare(&self) -> Prepared {
        if self.talks().model != self.talks.model {
            (self.tell)(Told::StartLive);
            return Prepared::Restarting;
        }
        if self.talks.idle_off_s.is_some() {
            return Prepared::Ready;
        }
        match self.services.pages.add_live() {
            Ok(()) => {
                (self.tell)(Told::StartLive);
                Prepared::Restarting
            }
            Err(refused) => Prepared::Failed(say!("live.not_added", why = refused.message)),
        }
    }

    fn way(&self, attempt: u64) -> ra_shell::live::Tell {
        let (tell, number) = (self.tell.clone(), self.number);
        Box::new(move |sound| tell(Told::LiveHears(number, attempt, sound)))
    }

    fn write_down(&self, samples: Vec<f32>) {
        let speech = self.services.speech.clone();
        if speech.is_ready().is_err() {
            return;
        }
        let (tell, number) = (self.tell.clone(), self.number);
        std::thread::spawn(move || {
            // Nothing to tell when it fails: the model hears the user too.
            if let Ok(text) = speech.write_down(&samples) {
                tell(Told::LiveWrote(number, text));
            }
        });
    }

    fn now_us(&self) -> Micros {
        self.ears.awake()
    }

    fn sound_settings(&self) -> Wording {
        self.ears.settings()
    }
}
