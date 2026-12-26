//! Whether the user is speaking, told on this computer, 10 ms at a time. The Mac's app works with it
//! through the library.
//!
//! The user has started when a voice is heard for 50 of the last 80 ms. A voice is a sound that
//! stands out of the room's noise, repeats itself as a voice's pitch does (70 to 400 Hz) and holds
//! its loudness: a key's click is too short and dies away at once, a fan does not repeat. A word
//! that begins with a hiss (s, f, sh) is therefore heard by its first vowel. The user has stopped
//! when no voice was heard for half a second.
//!
//! What the microphone gets of the model's voice must not count: most of it is taken out before
//! ([`super::echo`], or the system), and this takes care of the rest. It learns how loud that voice
//! comes back at most, compared with how loud it is played, and while it plays (and for a third of
//! a second after) only a sound clearly louder than that is looked at. So the user breaks in by
//! speaking louder than what is left of it.

use std::collections::VecDeque;

use super::HEARD_RATE;
use super::playback::level;

/// Samples in the 10 ms it decides by.
const HOP: usize = 160;
/// Samples the pitch is looked for in: 32 ms, two periods of the lowest voice and more.
const WINDOW: usize = 512;
/// The pitch's periods, in samples: 400 Hz down to 70 Hz.
const LAGS: std::ops::RangeInclusive<usize> = 40..=228;
/// How alike the sound and itself one period later must be, from 0 to 1.
const ALIKE: f32 = 0.5;
/// A sound this far over the room's noise stands out of it, in decibels.
const OVER_NOISE_DB: f32 = 10.0;
/// Nothing quieter is a voice, in decibels of full scale.
const QUIETEST_DB: f32 = -55.0;
/// A voice holds within this of the loudest it has been since it began, in decibels: a knock on the
/// desk, though it rings at a voice's pitch, has fallen further 30 ms on.
const HOLDS_DB: f32 = 6.0;
/// The hops looked back over for the start, and how many of them must be a voice.
const START_HOPS: usize = 8;
const START_VOICED: usize = 5;
/// The hops without a voice that end it: half a second.
const END_HOPS: usize = 50;
/// The hops the room's noise is the quietest of: two seconds.
const NOISE_HOPS: usize = 200;
/// The hops the model's voice still counts as playing after its last sound: what the speakers and
/// the room take to give it back.
const PLAYED_HOPS: usize = 32;
/// Playback quieter than this is none.
const PLAYED_FLOOR: f32 = 0.003;
/// The hops of its playing that are only learnt from, at the beginning: half a second where the
/// system has taken the echo out, a whole one where the app does. The app's canceller needs that
/// long to find how late the sound comes back, which over the air to a loudspeaker is a third of a
/// second, and until then the voice is there as loud as it is.
const LEARN_HOPS: [usize; 2] = [50, 100];
/// How much louder than the echo at its loudest a sound must be to be the user's.
const OVER_ECHO: f32 = 2.0;

pub struct Detector {
    speaking: bool,
    waiting: Vec<f32>,
    /// The loudest playback told since the last hop.
    played_waiting: f32,
    /// The last [`WINDOW`] samples, with what is above a voice's pitch filtered out.
    low: VecDeque<f32>,
    /// The high pass's last sample in and its last one out.
    high_pass: [f32; 2],
    low_pass: Biquad,
    levels_db: [f32; NOISE_HOPS],
    hops: usize,
    voiced: VecDeque<bool>,
    since_voiced: usize,
    /// The loudest hop since the sound that is on now began.
    loudest_db: Option<f32>,
    played: [f32; PLAYED_HOPS],
    /// How loud the model's voice comes back at most, as a share of how loud it is played.
    echo: f32,
    /// The hops still to learn from.
    to_learn: usize,
}

impl Detector {
    /// `cancels`: it is the app that takes the model's voice out of what it is given.
    pub fn new(cancels: bool) -> Self {
        Self {
            speaking: false,
            waiting: Vec::new(),
            played_waiting: 0.0,
            low: [0.0; WINDOW].into(),
            high_pass: [0.0; 2],
            low_pass: Biquad::low_pass(900.0, f64::from(HEARD_RATE)),
            levels_db: [QUIETEST_DB; NOISE_HOPS],
            hops: 0,
            voiced: [false; START_HOPS].into(),
            since_voiced: 0,
            loudest_db: None,
            played: [0.0; PLAYED_HOPS],
            echo: 0.0,
            to_learn: LEARN_HOPS[usize::from(cancels)],
        }
    }

    /// Takes the microphone's next samples. `played` is how loud the app itself has been playing
    /// since the last call ([`super::playback::Playback::take_level`]). Each change, in order: true
    /// when the user started to speak, false when they stopped.
    pub fn process(&mut self, samples: &[f32], played: f32) -> Vec<bool> {
        self.waiting.extend_from_slice(samples);
        // Kept until there are samples enough to decide on: a microphone may give less than a hop.
        self.played_waiting = self.played_waiting.max(played);
        let waiting = std::mem::take(&mut self.waiting);
        let (hops, rest) = waiting.as_chunks::<HOP>();
        self.waiting = rest.to_vec();
        let played = self.played_waiting;
        if !hops.is_empty() {
            self.played_waiting = 0.0;
        }
        let changes = hops.iter().filter_map(|hop| self.take(hop, played));
        changes.collect()
    }

    /// One hop; the change it made, if any.
    fn take(&mut self, hop: &[f32; HOP], played: f32) -> Option<bool> {
        // Without what is below a voice: the rumble of a desk, the hum of the mains' first tone.
        let mut filtered = [0.0; HOP];
        for (out, sample) in filtered.iter_mut().zip(hop) {
            let [last_in, last_out] = self.high_pass;
            *out = 0.954 * (last_out + sample - last_in);
            self.high_pass = [*sample, *out];
        }
        let loud = level(&filtered);
        let loud_db = 20.0 * loud.max(1e-6).log10();
        self.low.drain(..HOP);
        for sample in filtered {
            let sample = self.low_pass.step(sample);
            self.low.push_back(sample);
        }

        self.played[self.hops % PLAYED_HOPS] = played;
        let played = self
            .played
            .iter()
            .fold(0.0, |most: f32, one| most.max(*one));
        let mut over_echo = true;
        if played > PLAYED_FLOOR {
            let share = loud / played;
            if self.to_learn > 0 {
                // Nothing is known yet of how the voice sounds in this microphone: all of it is
                // the model's.
                self.to_learn -= 1;
                self.echo = self.echo.max(share);
                over_echo = false;
            } else {
                over_echo = loud > self.echo * played * OVER_ECHO;
                // Up within a second when it comes back louder (the volume was turned up), too
                // slowly for the user's first words to raise it much before they are heard, and
                // not at all once they are; down by half in five seconds of its playing.
                if !self.speaking {
                    self.echo = match share > self.echo {
                        true => self.echo + (share - self.echo) * 0.01,
                        false => self.echo * 0.9986,
                    };
                }
            }
        } else {
            // The room's noise is told only while the model is silent.
            self.levels_db[self.hops % NOISE_HOPS] = loud_db;
        }
        self.hops += 1;

        let noise_db = self.levels_db.iter().fold(f32::MAX, |a, b| a.min(*b));
        let floor = (noise_db + OVER_NOISE_DB).max(QUIETEST_DB);
        let stands_out = loud_db > floor && over_echo;
        self.loudest_db =
            stands_out.then(|| self.loudest_db.map_or(loud_db, |most| most.max(loud_db)));
        let is_voice = stands_out && self.repeats();
        // To start, a voice must also hold its loudness; once started it may trail off.
        let holds = self
            .loudest_db
            .is_some_and(|loudest| loud_db > loudest - HOLDS_DB);
        self.voiced.pop_front();
        self.voiced.push_back(is_voice && holds);
        self.since_voiced = match is_voice {
            true => 0,
            false => self.since_voiced + 1,
        };

        let voiced = self.voiced.iter().filter(|one| **one).count();
        if !self.speaking && voiced >= START_VOICED {
            self.speaking = true;
            return Some(true);
        }
        if self.speaking && self.since_voiced >= END_HOPS {
            self.speaking = false;
            self.voiced = [false; START_HOPS].into();
            return Some(false);
        }
        None
    }

    /// Whether the last 32 ms are alike themselves one period later, for some period of a voice.
    fn repeats(&mut self) -> bool {
        let samples = &*self.low.make_contiguous();
        LAGS.into_iter().any(|lag| {
            let (first, second) = (&samples[..WINDOW - lag], &samples[lag..]);
            let scale = (dot(first, first) * dot(second, second)).sqrt();
            scale > 0.0 && dot(first, second) / scale > ALIKE
        })
    }
}

/// The sum of the products, in eight sums side by side, which the processor makes at once.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a, a_rest) = a.as_chunks::<8>();
    let (b, b_rest) = b.as_chunks::<8>();
    let mut sums = [0.0; 8];
    for (a, b) in a.iter().zip(b) {
        for (sum, (a, b)) in sums.iter_mut().zip(a.iter().zip(b)) {
            *sum += a * b;
        }
    }
    let rest = a_rest.iter().zip(b_rest).map(|(a, b)| a * b);
    sums.into_iter().chain(rest).sum()
}

/// A second-order filter, one sample at a time.
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    /// A low pass with no peak at its corner (Butterworth).
    fn low_pass(hz: f64, rate: f64) -> Self {
        let w = std::f64::consts::TAU * hz / rate;
        let alpha = w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let side = ((1.0 - w.cos()) / 2.0 / a0) as f32;
        Self {
            b: [side, 2.0 * side, side],
            a: [(-2.0 * w.cos() / a0) as f32, ((1.0 - alpha) / a0) as f32],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}
