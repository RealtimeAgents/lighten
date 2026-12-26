//! The microphone's side of Live: its samples go in, the pieces to send and the changes of whether
//! the user speaks come out. The Mac's `LiveCapture.swift`, where the system takes the echo out.

use bytes::Bytes;
use ra_protocol::Micros;

use super::detector::Detector;
use super::echo::{Echo, whole};
use super::playback::Playback;
use super::{CHUNK, HEARD_RATE};

#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    /// Whole pieces of [`CHUNK`] samples.
    pub chunks: Vec<Bytes>,
    pub speaking: Vec<bool>,
}

pub struct Capture {
    /// Says how loud the app itself plays: the model's voice is not the user's.
    playback: Playback,
    /// None where the system takes the echo out.
    echo: Option<Echo>,
    waiting: Vec<i16>,
    detector: Detector,
    /// What is heard now gives no pieces: only the detector gets it, and nothing keeps it.
    muted: bool,
    /// When it was unmuted, until the first sound heard after that has come.
    unmuted_at: Option<Micros>,
}

fn time(samples: usize) -> Micros {
    samples as Micros * 1_000_000 / Micros::from(HEARD_RATE)
}

impl Capture {
    pub fn new(playback: Playback, echo: Option<Echo>, muted: bool) -> Self {
        Self {
            playback,
            detector: Detector::new(echo.is_some()),
            echo,
            waiting: Vec::new(),
            muted,
            unmuted_at: None,
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Mutes it, or unmutes it, at `at` on the clock of the samples' times. A piece begun before is
    /// not finished after.
    pub fn mute(&mut self, muted: bool, at: Micros) {
        if muted != self.muted {
            self.muted = muted;
            self.unmuted_at = (!muted).then_some(at);
            self.waiting.clear();
        }
    }

    /// What the speakers get next ([`Playback::give`]), in the order of time with what is heard.
    pub fn played(&mut self, samples: &[f32]) {
        if let Some(echo) = &mut self.echo {
            echo.played(samples);
        }
    }

    /// The next samples, one channel at [`HEARD_RATE`], the first of them heard at `at`. They come
    /// when the device has enough of them, so the first after `mute(false)` may hold what was heard
    /// before it: that part is in no piece, and the rest is not lost.
    pub fn captured(&mut self, samples: &[f32], at: Micros) -> Heard {
        let played = self.playback.take_level();
        let clean;
        let (samples, at) = match &mut self.echo {
            Some(echo) => {
                let late = time(echo.waiting() + Echo::LAG);
                clean = echo.heard(samples);
                (&*clean, at.saturating_sub(late))
            }
            None => (samples, at),
        };
        let speaking = self.detector.process(samples, played);
        let mut early = 0;
        if let Some(unmuted_at) = self.unmuted_at {
            early = samples
                .iter()
                .enumerate()
                .take_while(|(index, _)| at + time(*index) < unmuted_at)
                .count();
            if early < samples.len() {
                self.unmuted_at = None;
            }
        }
        let mut chunks = Vec::new();
        if !self.muted {
            let heard = samples[early..].iter();
            let heard: Vec<i16> = heard.map(|one| (one * 32768.0) as i16).collect();
            let pieces = whole(&mut self.waiting, &heard, CHUNK).into_iter();
            chunks
                .extend(pieces.map(|piece| piece.into_iter().flat_map(i16::to_le_bytes).collect()));
        }
        Heard { chunks, speaking }
    }
}
