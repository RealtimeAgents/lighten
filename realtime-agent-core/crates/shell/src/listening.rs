//! One utterance from the press of the talk key to its text: the microphone is open while the user
//! speaks, and what it heard is written down once they are done. The Mac's `VoiceInput.swift`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ra_words::{Wording, say};
use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};

use crate::talk::Heard;

/// Samples a second, as the speech models take them.
const RATE: u32 = 16_000;
/// A press shorter than this was a slip.
const SHORTEST: Duration = Duration::from_millis(200);
/// A microphone that gives nothing for so long is not there, or is not let.
const NO_SOUND: Duration = Duration::from_secs(2);

/// An open microphone. Dropped, it is closed, and nothing comes from it any more.
pub trait Sound: Send {
    fn rate(&self) -> u32;
}

/// Takes one channel's samples, each from -1 to 1.
pub type Take = Box<dyn FnMut(&[f32]) + Send>;
/// Told when the microphone is gone, or is no longer the one that the system's settings choose.
pub type Lost = Box<dyn FnMut() + Send>;
/// Opens the microphone that the system's settings choose now.
pub type Open = Box<dyn Fn(Take, Lost) -> Result<Box<dyn Sound>, Wording> + Send + Sync>;
/// What was said in one channel of [`RATE`] samples a second; empty for nothing.
pub type WriteDown = Box<dyn Fn(&[f32]) -> Result<String, Wording> + Send + Sync>;

/// Why the microphone was not opened.
#[derive(Debug)]
pub struct Shut {
    pub why: Wording,
    /// The last words are still being written down.
    writing: bool,
}

impl From<Wording> for Shut {
    fn from(why: Wording) -> Self {
        let writing = false;
        Self { why, writing }
    }
}

impl From<Shut> for Heard {
    fn from(shut: Shut) -> Self {
        match shut.writing {
            true => Self::Refused(shut.why),
            false => Self::Nothing(shut.why),
        }
    }
}

#[derive(Clone)]
pub struct Listening(Arc<Inner>);

struct Inner {
    open: Open,
    write_down: WriteDown,
    heard: Box<dyn Fn(Heard) + Send + Sync>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Counts the microphones that were opened: what belongs to one before is dropped.
    number: u64,
    now: Now,
}

#[derive(Default)]
enum Now {
    #[default]
    Idle,
    Open(Utterance),
    Writing,
}

struct Utterance {
    since: Instant,
    /// What was said into the microphones before this one, at [`RATE`]; none where nothing was.
    before: Vec<f32>,
    microphone: Microphone,
}

struct Microphone {
    sound: Box<dyn Sound>,
    samples: Arc<Mutex<Vec<f32>>>,
    lost: Arc<AtomicBool>,
}

impl Microphone {
    /// Closes it: everything that it heard, at [`RATE`].
    fn close(self) -> Result<Vec<f32>, Wording> {
        let rate = self.sound.rate();
        drop(self.sound);
        at_rate(
            std::mem::take(&mut *self.samples.lock().expect("no holder panics")),
            rate,
        )
    }
}

impl Listening {
    pub fn new(open: Open, write_down: WriteDown, heard: Box<dyn Fn(Heard) + Send + Sync>) -> Self {
        Self(Arc::new(Inner {
            open,
            write_down,
            heard,
            state: Mutex::default(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("no holder panics")
    }

    /// Opens the microphone. With an error nothing began, and nothing more is heard of it.
    pub fn begin(&self) -> Result<(), Shut> {
        let mut state = self.state();
        match state.now {
            Now::Idle => {}
            Now::Open(_) => return Ok(()),
            Now::Writing => {
                return Err(Shut {
                    why: say!("voice.still_writing"),
                    writing: true,
                });
            }
        }
        let microphone = self.open(&mut state)?;
        state.now = Now::Open(Utterance {
            since: Instant::now(),
            before: Vec::new(),
            microphone,
        });
        Ok(())
    }

    fn open(&self, state: &mut State) -> Result<Microphone, Wording> {
        state.number += 1;
        let number = state.number;
        let samples: Arc<Mutex<Vec<f32>>> = Arc::default();
        let takes = samples.clone();
        let take = move |some: &[f32]| {
            takes
                .lock()
                .expect("no holder panics")
                .extend_from_slice(some);
        };
        let lost: Arc<AtomicBool> = Arc::default();
        let (is_lost, all) = (lost.clone(), self.clone());
        let loses = move || {
            // Told on the microphone's own thread, which closing it waits for.
            if !is_lost.swap(true, Ordering::AcqRel) {
                let all = all.clone();
                std::thread::spawn(move || all.changed(number));
            }
        };
        let sound = (self.0.open)(Box::new(take), Box::new(loses))?;
        let (all, heard) = (self.clone(), samples.clone());
        std::thread::spawn(move || {
            std::thread::sleep(NO_SOUND);
            // Written down by now, what was heard is there no more.
            let listens = {
                let state = all.state();
                state.number == number && matches!(state.now, Now::Open(_))
            };
            if listens && heard.lock().expect("no holder panics").is_empty() {
                all.over(number, Heard::Nothing(say!("voice.no_sound")));
            }
        });
        Ok(Microphone {
            sound,
            samples,
            lost,
        })
    }

    /// The microphone of that number was lost: the utterance goes on with the one there is now, or it is
    /// over, for what was said before is not all that the user wanted to say.
    fn changed(&self, number: u64) {
        let mut state = self.state();
        if state.number != number || !matches!(state.now, Now::Open(_)) {
            return;
        }
        let Now::Open(Utterance {
            since,
            mut before,
            microphone,
        }) = std::mem::take(&mut state.now)
        else {
            unreachable!("it was looked at above")
        };
        let mut said = false;
        let opened = microphone.close().and_then(|samples| {
            said = !samples.is_empty();
            before.extend(samples);
            self.open(&mut state)
        });
        let heard = match opened {
            Ok(microphone) => {
                state.now = Now::Open(Utterance {
                    since,
                    before,
                    microphone,
                });
                // Headphones change as their microphone is opened: then nothing was lost.
                said.then(|| Heard::Changed(say!("sound.changed_talk")))
            }
            Err(why) => Some(Heard::Nothing(say!("sound.changed_talk_failed", why = why))),
        };
        drop(state);
        if let Some(heard) = heard {
            (self.0.heard)(heard);
        }
    }

    /// Ends the utterance with that number while it listens or is written down.
    fn over(&self, number: u64, heard: Heard) {
        let mut state = self.state();
        if state.number != number || matches!(state.now, Now::Idle) {
            return;
        }
        let was = std::mem::take(&mut state.now);
        drop(state);
        // A microphone is closed with no lock held: the system may first give what it still has.
        drop(was);
        (self.0.heard)(heard);
    }

    /// The user is done: what was heard is written down.
    pub fn end(&self) {
        let mut state = self.state();
        let number = state.number;
        if !matches!(state.now, Now::Open(_)) {
            return;
        }
        let was = std::mem::replace(&mut state.now, Now::Writing);
        drop(state);
        let Now::Open(Utterance {
            since,
            before,
            microphone,
        }) = was
        else {
            unreachable!("it was looked at above")
        };
        let lost = microphone.lost.load(Ordering::Acquire);
        let said = microphone.close();
        if since.elapsed() < SHORTEST {
            return self.over(number, Heard::Nothing(Wording::default()));
        }
        let all = self.clone();
        std::thread::spawn(move || {
            let text = said.and_then(|said| {
                if lost {
                    return Err(say!("sound.changed_say_again"));
                }
                if said.is_empty() && !before.is_empty() {
                    return Err(say!("sound.changed_nothing_came"));
                }
                let samples = [before, said].concat();
                match samples.iter().all(|sample| *sample == 0.0) {
                    true => Ok(String::new()),
                    false => (all.0.write_down)(&samples),
                }
            });
            let heard = match text {
                Ok(text) if text.is_empty() => Heard::Nothing(say!("voice.heard_nothing")),
                Ok(text) => Heard::Text(text),
                Err(why) => Heard::Nothing(why),
            };
            all.over(number, heard);
        });
    }

    /// Escape: what was said is dropped.
    pub fn cancel(&self) {
        let number = self.state().number;
        self.over(number, Heard::Nothing(Wording::default()));
    }
}

fn at_rate(samples: Vec<f32>, rate: u32) -> Result<Vec<f32>, Wording> {
    if rate == RATE || samples.is_empty() {
        return Ok(samples);
    }
    let said = |why: String| say!("voice.not_converted", why = why);
    let length = samples.len();
    let sound = InterleavedOwned::new_from(samples, 1, length).map_err(|e| said(e.to_string()))?;
    let made = Fft::<f32>::new(rate as usize, RATE as usize, 1024, 1, FixedSync::Input);
    let mut resampler = made.map_err(|error| said(error.to_string()))?;
    let made = resampler.process_all(&sound, length, None);
    Ok(made.map_err(|error| said(error.to_string()))?.take_data())
}
