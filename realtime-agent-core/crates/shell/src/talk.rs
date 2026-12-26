//! The talk key: held while speaking, or pressed once to begin and once to end. The Mac's
//! `Shell/TalkKey.swift` works with it through the library.

use ra_embed::ShellEvent;
use ra_protocol::{Micros, UserWords};
use ra_words::Wording;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// It listens only while the key is down.
    Hold,
    /// A press begins, the next one ends.
    Tap,
    /// Both: a press that lasts is a hold.
    #[default]
    HoldOrTap,
}

impl Mode {
    /// As the configuration's `voice.talk` writes it.
    pub fn read(text: &str) -> Option<Self> {
        match text {
            "hold" => Some(Self::Hold),
            "tap" => Some(Self::Tap),
            "hold_or_tap" => Some(Self::HoldOrTap),
            _ => None,
        }
    }
}

/// A press this long is a hold.
pub const HOLD_US: Micros = 300_000;

/// What was pressed to talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Key,
    /// The figure's Talk bubble.
    Bubble,
    /// The figure itself, held still: a hold from its start.
    Figure,
    /// The talk button of a paired phone, which says itself when it is let go.
    Phone,
}

impl By {
    /// Letting go ends it however short it was, in every mode.
    fn is_held(self) -> bool {
        matches!(self, Self::Figure | Self::Phone)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Begin,
    End,
    /// Live is on and hears the user: its microphone is muted. A recording beside it would have one
    /// sentence written down twice.
    Mute,
    /// Live is on and muted: it hears the user again.
    Unmute,
}

#[derive(Debug, Default)]
pub struct Presses {
    mode: Mode,
    listening: bool,
    /// The press that began listening, or that unmuted Live, where letting go of it may end that.
    press: Option<Press>,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    by: By,
    at: Micros,
    live: bool,
}

impl Presses {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// While it listens any press ends it: the release of the one before may never have come.
    /// `live_muted` is none while Live is off, else whether its microphone is muted: a press mutes
    /// it then and the next unmutes it, though it still ends what was listening before Live came on.
    pub fn down(&mut self, by: By, at: Micros, live_muted: Option<bool>) -> Option<Change> {
        self.press = None;
        if std::mem::take(&mut self.listening) {
            return Some(Change::End);
        }
        let live = match live_muted {
            // The figure is held to speak, and Live hears that already.
            Some(false) => return (by != By::Figure).then_some(Change::Mute),
            Some(true) => true,
            None => false,
        };
        let may_hold = self.mode != Mode::Tap || by.is_held();
        self.press = may_hold.then_some(Press { by, at, live });
        self.listening = !live;
        Some(if live { Change::Unmute } else { Change::Begin })
    }

    /// Held, Live was unmuted for as long as that; a tap unmutes it until the next press, in the
    /// mode of holds alone too, which would else have no way to it.
    pub fn up(&mut self, by: By, at: Micros) -> Option<Change> {
        let press = self.press.take_if(|press| press.by == by)?;
        if press.live {
            return is_long(&press, at).then_some(Change::Mute);
        }
        if !self.listening || !self.is_hold(&press, at) {
            return None;
        }
        self.listening = false;
        Some(Change::End)
    }

    /// Listening ended by itself, or never began.
    pub fn ended(&mut self) {
        self.listening = false;
    }

    /// Whether letting go now would end it, which the sign on the screen says.
    pub fn holding(&self, at: Micros) -> bool {
        let press = self.press.filter(|press| !press.live);
        self.listening && press.is_some_and(|press| self.is_hold(&press, at))
    }

    fn is_hold(&self, press: &Press, at: Micros) -> bool {
        self.mode == Mode::Hold || is_long(press, at)
    }
}

fn is_long(press: &Press, at: Micros) -> bool {
    press.by.is_held() || at.saturating_sub(press.at) >= HOLD_US
}

/// How loud a piece of sound is, for what moves with the voice: 0 for silence, [`QUIET`] and quieter,
/// 1 for the loudest there is.
pub fn loudness(samples: &[f32]) -> f64 {
    let sum: f64 = samples.iter().map(|one| f64::from(*one).powi(2)).sum();
    let power = sum / samples.len().max(1) as f64;
    (1.0 - 10.0 * power.log10() / QUIET).clamp(0.0, 1.0)
}

/// In decibels.
const QUIET: f64 = -50.0;

/// What became of listening.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The words so far, while the person speaks.
    Words(String),
    /// The microphone changed and listening goes on, and what the person is told about it.
    Changed(Wording),
    Text(String),
    /// There is no text, and what the person is told about it.
    Nothing(Wording),
    /// A press while the last words are still being written down began nothing and ended nothing: those
    /// words still come, and count or not as they did before it.
    Refused(Wording),
}

/// An utterance for the core: one start, one end.
#[derive(Debug, Default)]
pub struct Utterance {
    open: bool,
}

impl Utterance {
    /// The agent pauses at the press, not once the microphone is open, which can take a while.
    pub fn pressed(&mut self) -> Option<ShellEvent> {
        (!std::mem::replace(&mut self.open, true)).then_some(ShellEvent::UtteranceStarted {})
    }

    pub fn heard(&mut self, heard: &Heard) -> Option<ShellEvent> {
        match heard {
            Heard::Words(text) => self
                .open
                .then(|| ShellEvent::UserWords(UserWords { text: text.clone() })),
            Heard::Changed(_) | Heard::Refused(_) => None,
            Heard::Text(text) => {
                self.open = false;
                Some(ShellEvent::UtteranceEnded {
                    text: Some(text.clone()),
                })
            }
            Heard::Nothing(_) => {
                std::mem::take(&mut self.open).then_some(ShellEvent::UtteranceEnded { text: None })
            }
        }
    }
}
