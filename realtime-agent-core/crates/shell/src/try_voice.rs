//! The setup's "Say a few words" (`voice.try`, docs/code/bridge.md): the microphone is open,
//! how loud it is goes to the page as it comes, and at the end the words, where a recogniser is
//! there to write them. The Mac's `TryVoice.swift`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ra_words::say;
use serde_json::{Value, json};

use crate::bridge::{Answer, Refused, Request};
use crate::listening::{Listening, Open, Take, WriteDown};
use crate::talk::Heard;

/// Hears the data of each `voice.heard` event.
pub type Tell = Arc<dyn Fn(Value) + Send + Sync>;

/// Samples to one level: at 48 kHz 15 a second, enough for bars that move with the voice.
const PIECE: usize = 3200;

pub struct TryVoice {
    tell: Tell,
    open: Arc<Open>,
    write_down: Arc<WriteDown>,
    now: Mutex<Option<Listening>>,
    /// Counts what the page asked last: one that was stopped before it was open stays shut.
    asked: AtomicU64,
}

impl TryVoice {
    pub fn new(open: Open, write_down: WriteDown, tell: Tell) -> Self {
        Self {
            tell,
            open: Arc::new(open),
            write_down: Arc::new(write_down),
            now: Mutex::default(),
            asked: AtomicU64::new(0),
        }
    }

    /// `{"on": true, "words": true}` begins, once `ready` has what writes the words; `{"on": false}`
    /// ends it and has the words written. One that was ended while `ready` still waited opens no
    /// microphone, and is answered `{"stopped": true}`.
    pub fn answer(&self, request: &Request, ready: impl FnOnce() -> Result<(), Refused>) -> Answer {
        let set = |name: &str| request.params.get(name).and_then(Value::as_bool);
        let mine = self.asked.fetch_add(1, Ordering::AcqRel) + 1;
        if set("on") != Some(true) {
            if let Some(listening) = &*self.now.lock().expect("no holder panics") {
                listening.end();
            }
            return Ok(json!({}));
        }
        if set("words") == Some(true) {
            ready()?;
        }
        let mut now = self.now.lock().expect("no holder panics");
        if self.asked.load(Ordering::Acquire) != mine {
            return Ok(json!({"stopped": true}));
        }
        if let Some(before) = now.take() {
            before.cancel();
        }
        let listening = self.listening(set("words") == Some(true));
        let begun = listening.begin();
        begun.map_err(|shut| Refused::failed(shut.why))?;
        *now = Some(listening);
        Ok(json!({}))
    }

    /// The page is gone: the microphone is closed.
    pub fn stop(&self) {
        self.asked.fetch_add(1, Ordering::AcqRel);
        if let Some(listening) = self.now.lock().expect("no holder panics").take() {
            listening.cancel();
        }
    }

    fn listening(&self, words: bool) -> Listening {
        let (open, tell) = (self.open.clone(), self.tell.clone());
        let (write_down, told) = (self.write_down.clone(), self.tell.clone());
        Listening::new(
            Box::new(move |take, lost| open(levels(take, tell.clone()), lost)),
            Box::new(move |samples| match words {
                true => write_down(samples),
                false => Ok(String::new()),
            }),
            Box::new(move |heard| {
                let nothing = say!("voice.heard_nothing");
                told(match heard {
                    // It goes on with the microphone there is now, or with the words before.
                    Heard::Changed(_) | Heard::Refused(_) => return,
                    Heard::Words(text) => json!({"state": "words", "text": text}),
                    Heard::Text(text) => json!({"state": "text", "text": text}),
                    Heard::Nothing(why) if why.is_empty() || why == nothing => {
                        json!({"state": "nothing"})
                    }
                    Heard::Nothing(why) => json!({"state": "failed", "detail": why.shown()}),
                });
            }),
        )
    }
}

/// `take` with the samples' level told on the way.
fn levels(mut take: Take, tell: Tell) -> Take {
    let (mut squares, mut count) = (0.0, 0);
    Box::new(move |samples| {
        for sample in samples {
            squares += f64::from(*sample) * f64::from(*sample);
            count += 1;
            if count == PIECE {
                tell(json!({"state": "level", "level": level(squares / PIECE as f64)}));
                (squares, count) = (0.0, 0);
            }
        }
        take(samples);
    })
}

/// From 0 for 50 dB below full scale and quieter to 1 for full scale, as the Mac's `SoundLevel`.
fn level(mean_square: f64) -> f64 {
    ((10.0 * mean_square.log10() + 50.0) / 50.0).clamp(0.0, 1.0)
}
