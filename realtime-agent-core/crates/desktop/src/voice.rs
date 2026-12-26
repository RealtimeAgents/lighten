//! The talk key's work on a thread of its own: opening the microphone takes the system a while,
//! and the windows must not wait for it.

use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use ra_shell::listening::{Listening, Shut};
use ra_shell::speech::Speech;
use ra_shell::talk::{Heard, loudness};

use super::microphone;
use super::system::System;

#[derive(Debug, Clone, Copy)]
pub enum Ask {
    Begin,
    End,
    Cancel,
}

/// How often `loud` is told, while the microphone is open.
const EVERY: Duration = Duration::from_millis(80);

/// One line, so that an end never comes before its beginning. `heard` ends each beginning once;
/// `loud` hears how loud the microphone is ([`loudness`]).
pub fn start<S: System>(
    speech: Speech,
    heard: impl Fn(Heard) + Clone + Send + Sync + 'static,
    loud: impl Fn(f64) + Clone + Send + Sync + 'static,
) -> Sender<Ask> {
    let (line, asked) = channel();
    let writes = speech.clone();
    let listening = Listening::new(
        Box::new(move |mut take, lost| {
            let (loud, mut last) = (loud.clone(), None);
            let takes = move |samples: &[f32]| {
                let now = Instant::now();
                if last.is_none_or(|last| now.duration_since(last) >= EVERY) {
                    last = Some(now);
                    loud(loudness(samples));
                }
                take(samples);
            };
            microphone::open::<S>(Box::new(takes), lost)
        }),
        Box::new(move |samples| writes.write_down(samples)),
        Box::new(heard.clone()),
    );
    std::thread::spawn(move || {
        for ask in asked {
            match ask {
                Ask::Begin => {
                    let ready = speech.is_ready().map_err(Shut::from);
                    if let Err(shut) = ready.and_then(|()| listening.begin()) {
                        heard(shut.into());
                    }
                }
                Ask::End => listening.end(),
                Ask::Cancel => listening.cancel(),
            }
        }
    });
    line
}
