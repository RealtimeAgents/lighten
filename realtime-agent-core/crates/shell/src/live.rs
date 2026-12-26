//! Live mode: the microphone stays open, the model listens, sees the screen, speaks and acts. The
//! session with the model is the core's; here is what a shell adds, but for its devices and its
//! windows: the microphone's sound in pieces ([`capture`]), whether the user speaks
//! ([`detector`]), the queue of the model's voice ([`playback`]), that voice taken out of what the
//! microphone hears ([`echo`]), and what turning Live on and off does ([`controller`]). The Mac's
//! `Sources/Live` and `Shell/LiveController.swift`, whose rules and numbers these are.

use bytes::Bytes;
use ra_words::Wording;

pub mod capture;
pub mod controller;
pub mod detector;
pub mod echo;
pub mod mark;
pub mod playback;
pub mod reopen;
pub mod utterances;

/// Samples a second of what the microphone gives.
pub const HEARD_RATE: u32 = 16_000;
/// Samples in one piece of it: 20 ms.
pub const CHUNK: usize = 320;
/// Samples a second of the model's voice.
pub const VOICE_RATE: u32 = 24_000;

/// What the microphone and the speakers tell.
#[derive(Debug, Clone, PartialEq)]
pub enum Sound {
    /// They are open: after [`Audio::start`], and again after `Reopening`. The pieces come from now
    /// on.
    Opened,
    /// They changed and are being opened again, which can take seconds: nothing comes until
    /// `Opened`, or `Failed`.
    Reopening,
    /// The next 20 ms from the microphone: [`CHUNK`] samples of 16 bits, the low byte first.
    Chunk(Bytes),
    /// The microphone is muted and works: what it just heard was thrown away.
    Unheard,
    /// The user started to speak, or stopped.
    Speaking(bool),
    /// Live goes on with the devices there are now, which are open; words for the user.
    Changed(Wording),
    /// They did not open, or have stopped by themselves, and give nothing more; why, in words for
    /// the user.
    Failed(Wording),
}

/// Takes what the microphone and the speakers tell, from whatever thread it comes.
pub type Tell = Box<dyn Fn(Sound) + Send + Sync>;

/// The microphone and the speakers while Live is on.
pub trait Audio {
    /// Begins to open them, and returns without waiting for them. The microphone begins unmuted.
    /// An error, in words for the user, when it is known at once that they will not open: nothing
    /// is told then.
    fn start(&mut self, tell: Tell) -> Result<(), Wording>;
    /// Closes them, and gives up an opening that is under way. What was queued is not played.
    fn stop(&mut self);
    /// What the microphone hears while it is muted is in no `Chunk`, however late the device gives
    /// it. It stays open, so that what is said right after is heard from its beginning, and it
    /// stays muted when the devices change.
    fn mute(&mut self, muted: bool);
    /// Queues a piece of the model's voice: samples of 16 bits at [`VOICE_RATE`].
    fn play(&mut self, pcm: &[u8]);
    /// Drops what is queued and not yet played.
    fn hush(&mut self);
}
