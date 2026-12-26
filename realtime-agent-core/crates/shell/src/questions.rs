//! The questions the gate and the core ask, one on the screen at a time. The Mac's
//! `Shell/Confirmations.swift`; the time a question has is kept here, where each shell's screen
//! would have to.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ra_core::broke;
use ra_embed::AnswerName;
use ra_protocol::Confirm;

/// Shows a question, or takes the one on the screen away.
pub type ShowQuestion = Box<dyn Fn(Option<&Confirm>) + Send + Sync>;
/// Hears each question's one answer, by its id.
pub type Answered = Box<dyn Fn(&str, AnswerName) + Send + Sync>;

/// How often the time of a question is looked at.
const LOOK: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    /// The one on the screen, with a number of its own: an id may be asked about again.
    asking: Option<(u64, String)>,
    waiting: VecDeque<(String, Confirm)>,
    asked: u64,
}

#[derive(Clone)]
pub struct Questions(Arc<Inner>);

struct Inner {
    state: Mutex<State>,
    show: ShowQuestion,
    answered: Answered,
}

impl Questions {
    pub fn new(show: ShowQuestion, answered: Answered) -> Self {
        Self(Arc::new(Inner {
            state: Mutex::default(),
            show,
            answered,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("no holder panics")
    }

    pub fn is_open(&self) -> bool {
        self.lock().asking.is_some()
    }

    pub fn ask(&self, id: &str, confirm: Confirm) {
        {
            let mut state = self.lock();
            if state.asking.is_some() {
                state.waiting.push_back((id.to_string(), confirm));
                return;
            }
            state.asked += 1;
            state.asking = Some((state.asked, id.to_string()));
            let (number, all) = (state.asked, Arc::downgrade(&self.0));
            let end = Instant::now() + Duration::from_millis(confirm.timeout_ms.into());
            // It has no hold on the session, and is gone soon after the answer: a question may have
            // hours.
            std::thread::spawn(broke::heard(move || {
                loop {
                    let left = end.saturating_duration_since(Instant::now());
                    std::thread::sleep(left.min(LOOK));
                    let Some(all) = all.upgrade().map(Self) else {
                        return;
                    };
                    let is_asked = |(asked, _): &(u64, String)| *asked == number;
                    if !all.lock().asking.as_ref().is_some_and(is_asked) {
                        return;
                    }
                    if left.is_zero() {
                        return all.end(Some(number), Some(AnswerName::TimedOut));
                    }
                }
            }));
        }
        (self.0.show)(Some(&confirm));
    }

    /// It is asked no more: its action will not run.
    pub fn take_back(&self, id: &str) {
        let on_screen = {
            let mut state = self.lock();
            state.waiting.retain(|(waiting, _)| waiting != id);
            state
                .asking
                .as_ref()
                .is_some_and(|(_, asking)| asking == id)
        };
        if on_screen {
            self.end(None, None);
        }
    }

    /// Takes the one on the screen away without an answer, and says which it was: the person does
    /// something else for it first, and whoever asked asks again.
    pub fn set_aside(&self) -> Option<String> {
        let id = self.lock().asking.as_ref().map(|(_, id)| id.clone())?;
        self.end(None, None);
        Some(id)
    }

    /// The person's answer to the one on the screen.
    pub fn answer(&self, yes: bool) {
        self.end(
            None,
            Some(match yes {
                true => AnswerName::Yes,
                false => AnswerName::No,
            }),
        );
    }

    /// Yes, and to all of its kind until the next task.
    pub fn agree_for_task(&self) {
        self.end(None, Some(AnswerName::YesForTask));
    }

    /// Ends the one on the screen, or only the one of this number.
    fn end(&self, only: Option<u64>, answer: Option<AnswerName>) {
        let (id, next) = {
            let mut state = self.lock();
            let ours = |(number, _): &mut (u64, String)| only.is_none_or(|only| only == *number);
            let Some((_, id)) = state.asking.take_if(ours) else {
                return;
            };
            (id, state.waiting.pop_front())
        };
        (self.0.show)(None);
        if let Some(answer) = answer {
            (self.0.answered)(&id, answer);
        }
        if let Some((id, confirm)) = next {
            self.ask(&id, confirm);
        }
    }
}
