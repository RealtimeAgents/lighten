//! What the speakers play, taken out of what the microphone hears, where the system does not do it:
//! WebRTC's echo canceller (AEC3), as the crate `sonora` has it in Rust. It finds by itself how
//! late the sound comes back, half a second at most, and follows it when that changes.

use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

use super::{HEARD_RATE, VOICE_RATE};

const PLAYED: StreamConfig = StreamConfig::new(VOICE_RATE, 1);
const HEARD: StreamConfig = StreamConfig::new(HEARD_RATE, 1);

pub struct Echo {
    canceller: AudioProcessing,
    /// Less than the 10 ms it works by, until there is more.
    played: Vec<f32>,
    heard: Vec<f32>,
}

impl Default for Echo {
    fn default() -> Self {
        let config = Config {
            echo_canceller: Some(EchoCanceller::default()),
            ..Config::default()
        };
        let canceller = AudioProcessing::builder()
            .config(config)
            .render_config(PLAYED)
            .capture_config(HEARD)
            .build();
        Self {
            canceller,
            played: Vec::new(),
            heard: Vec::new(),
        }
    }
}

impl Echo {
    /// The samples it gives back are this much later than the ones it was given last (8 ms).
    pub const LAG: usize = 128;

    /// What the speakers get next, their silence too.
    pub fn played(&mut self, samples: &[f32]) {
        let mut unused = vec![0.0; PLAYED.num_frames()];
        for frame in whole(&mut self.played, samples, unused.len()) {
            let done = self
                .canceller
                .process_render_f32(&[&frame], &mut [&mut unused]);
            done.expect("a frame has the size it was told");
        }
    }

    /// What the microphone heard next; gives it back without the echo, as far as there are whole
    /// 10 ms of it.
    pub fn heard(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut clean = Vec::new();
        for frame in whole(&mut self.heard, samples, HEARD.num_frames()) {
            let from = clean.len();
            clean.resize(from + frame.len(), 0.0);
            let done = self
                .canceller
                .process_capture_f32(&[&frame], &mut [&mut clean[from..]]);
            done.expect("a frame has the size it was told");
        }
        clean
    }

    /// The samples of the microphone's that wait for the rest of their 10 ms.
    pub fn waiting(&self) -> usize {
        self.heard.len()
    }
}

/// The whole pieces of `size` that there are now; the rest waits.
pub(super) fn whole<T: Copy>(waiting: &mut Vec<T>, more: &[T], size: usize) -> Vec<Vec<T>> {
    waiting.extend_from_slice(more);
    let pieces = waiting.chunks_exact(size);
    let pieces: Vec<Vec<T>> = pieces.map(<[T]>::to_vec).collect();
    waiting.drain(..pieces.len() * size);
    pieces
}
