//! What is shown of Live. The Mac's `LiveMark` and `LiveActionNote` of `Overlay/Live.swift`.

use ra_protocol::{LivePhase, Reason, ReceiptStatus};
use ra_words::{Wording, say};

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub state: LivePhase,
    /// Why Live stopped, in words for the user: with `Error`.
    pub reason: Option<Wording>,
    /// This computer hears the user speaking now.
    pub hearing: bool,
    /// The user muted the microphone: Live is on and hears nothing.
    pub muted: bool,
    /// What Live has cost since it was turned on; none until the model reports it.
    pub cost_usd: Option<f64>,
}

impl Default for Mark {
    fn default() -> Self {
        Self::of(LivePhase::Off)
    }
}

impl Mark {
    pub fn of(state: LivePhase) -> Self {
        Self {
            state,
            reason: None,
            hearing: false,
            muted: false,
            cost_usd: None,
        }
    }

    pub fn failed(reason: Wording) -> Self {
        Self {
            reason: Some(reason),
            ..Self::of(LivePhase::Error)
        }
    }

    /// The microphone is open, unless it is muted, and the screen is sent.
    pub fn is_on(&self) -> bool {
        !matches!(self.state, LivePhase::Off | LivePhase::Error)
    }

    /// The state in words.
    pub fn words(&self) -> Wording {
        let words = match self.state {
            LivePhase::Off => return say!("live_is.off"),
            LivePhase::Error => return say!("live_is.stopped"),
            LivePhase::Listening if self.muted => return say!("live_is.muted"),
            LivePhase::Listening if self.hearing => return say!("live_is.hearing"),
            LivePhase::Listening => return say!("live_is.listening"),
            LivePhase::Connecting => say!("live_is.connecting"),
            LivePhase::Speaking => say!("live_is.speaking"),
            LivePhase::Acting => say!("live_is.working"),
        };
        match self.muted {
            true => say!("live_is.and_muted", what = words),
            false => words,
        }
    }
}

/// What became of a command of Live's, for the user to see: Live has no task whose steps would say it.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// The command as the model wrote it: `(Send) click 494 213`.
    pub line: String,
    pub status: ReceiptStatus,
    /// The gate's reason, when the gate did not run it.
    pub reason: Option<Reason>,
    /// Why the core refused it before the gate, in words for the user; when it ran, that the screen
    /// does not show that it worked.
    pub detail: Option<Wording>,
}
