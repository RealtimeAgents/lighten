//! What the user says in a few words while Live is on is also written down on this computer, from
//! the pieces of the microphone Live holds. It is for what must not wait for Live's model, which
//! answers a second or more after the words: the core takes an utterance that is only "stop" as the
//! stop key. One that goes on for longer is no stop word, and the model hears everything anyway.
//! The Mac's `ShortUtterances.swift`.

use super::HEARD_RATE;

/// The longest utterance written down, counted from the sound kept before it: three seconds.
pub const LONGEST: usize = 3 * HEARD_RATE as usize;
/// The sound kept from before the user is heard to begin: the detector says so some 50 ms into a
/// voice, and a word's first consonant is no voice to it. 0.4 s.
pub const LEAD: usize = 2 * HEARD_RATE as usize / 5;

#[derive(Default)]
pub struct Utterances {
    lead: Vec<f32>,
    taking: Option<Vec<f32>>,
}

impl Utterances {
    /// The microphone's next piece.
    pub fn chunk(&mut self, pcm: &[u8]) {
        let (samples, _) = pcm.as_chunks::<2>();
        let samples = samples.iter().map(|two| i16::from_le_bytes(*two));
        let samples = samples.map(|one| f32::from(one) / 32768.0);
        self.lead.extend(samples);
        if let Some(taken) = &mut self.taking {
            let from = self.lead.len() - pcm.len() / 2;
            taken.extend_from_slice(&self.lead[from..]);
            if taken.len() > LONGEST {
                self.taking = None;
            }
        }
        let over = self.lead.len().saturating_sub(LEAD);
        self.lead.drain(..over);
    }

    /// The user started to speak, or stopped; the samples to write down once a short one is over.
    pub fn speaking(&mut self, speaking: bool) -> Option<Vec<f32>> {
        let taken = self.taking.take();
        self.taking = speaking.then(|| self.lead.clone());
        taken.filter(|_| !speaking)
    }

    /// What was being taken is dropped, and the sound kept from before it.
    pub fn end(&mut self) {
        *self = Self::default();
    }
}
