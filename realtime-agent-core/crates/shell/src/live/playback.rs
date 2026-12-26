//! The model's voice on its way to the speakers: it comes in pieces, faster than it is spoken and
//! not evenly, and goes out as one stream. The Mac's `LivePlayback.swift`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

/// How much is queued before the first sound, so that the next piece being late makes no gap:
/// 60 ms.
const LEAD: usize = 1440;
/// A piece that never fills the lead is played once it has waited this long: 100 ms.
const LONGEST_WAIT: usize = 2400;
/// How much of the queue is still played, fading, after [`Playback::hush`]: 4 ms, or the stop
/// clicks.
const FADE: usize = 96;

/// Filled from one thread, emptied from the speakers'.
#[derive(Clone, Default)]
pub struct Playback(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    queue: VecDeque<f32>,
    playing: bool,
    /// The samples of silence given since something is queued that is not played yet.
    waited: usize,
    /// The loudest block given since it was last asked.
    loudest: f32,
}

impl Playback {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("no holder panics")
    }

    /// Queues samples of 16 bits, the low byte first.
    pub fn enqueue(&self, pcm: &[u8]) {
        let (samples, _) = pcm.as_chunks::<2>();
        let samples = samples.iter().map(|two| i16::from_le_bytes(*two));
        let samples = samples.map(|one| f32::from(one) / 32768.0);
        self.state().queue.extend(samples);
    }

    /// The next block for the speakers, each sample from -1 to 1.
    pub fn give(&self, out: &mut [f32]) {
        let mut state = self.state();
        if !state.playing {
            let queued = state.queue.len();
            if queued == 0 {
                state.waited = 0;
            } else if queued >= LEAD || state.waited >= LONGEST_WAIT {
                state.playing = true;
            } else {
                state.waited += out.len();
            }
        }
        let given = match state.playing {
            true => out.len().min(state.queue.len()),
            false => 0,
        };
        for (out, sample) in out.iter_mut().zip(state.queue.drain(..given)) {
            *out = sample;
        }
        out[given..].fill(0.0);
        if given > 0 {
            state.loudest = state.loudest.max(level(&out[..given]));
        }
        if state.playing && state.queue.is_empty() {
            // It ran dry: the next piece waits for its lead again.
            state.playing = false;
            state.waited = 0;
        }
    }

    /// Drops what is queued: all of it before the first sound, else all but what fades out.
    pub fn hush(&self) {
        let mut state = self.state();
        let keep = match state.playing {
            true => FADE.min(state.queue.len()),
            false => 0,
        };
        state.queue.truncate(keep);
        for (at, sample) in state.queue.iter_mut().enumerate() {
            *sample *= (keep - at) as f32 / keep as f32;
        }
    }

    /// The loudest block given since this was last asked; 0 when nothing was played.
    pub fn take_level(&self) -> f32 {
        std::mem::take(&mut self.state().loudest)
    }
}

/// How loud samples are, as their RMS from 0 to 1.
pub fn level(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|one| one * one).sum();
    (sum / samples.len() as f32).sqrt()
}
