//! Posting a plan's steps one by one, with a question before each and a record of what is down.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ra_protocol::{Action, Micros, Point};

use crate::plan::{Held, Plan, Step, release};

/// Where a poster's events go: the system, or in a test a recorder.
pub trait EventSink: Send {
    /// An action begins: what is read and posted from here to the next beginning is its.
    fn begins(&mut self, _: &Action) {}
    /// Where the pointer is now.
    fn pointer(&self) -> Point;
    /// How long this step has to wait still, before it is posted: asked again after a moment, and as
    /// often as it takes. A stop ends such a wait, which it could not while the event is posted.
    fn not_yet(&mut self, _: &Step) -> Option<Duration> {
        None
    }
    /// Posts the event of one step that is not a wait. An error says why the system refused it.
    fn post(&mut self, step: &Step) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ending {
    /// Every step was done.
    Finished,
    /// It was told to stop, or everything was let go of, part of the way.
    Interrupted,
    /// The system refused an event; the text says which and why.
    Failed(String),
}

/// What became of a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Posted {
    pub ending: Ending,
    /// When its first and its last event were posted; `None` when it posted none.
    pub first_us: Option<Micros>,
    pub last_us: Option<Micros>,
    /// The steps done, waits included. A wait that was cut short is not done.
    pub done: u64,
    pub of: u64,
}

/// A wait asks whether to go on this often.
const WAIT_SLICE: Duration = Duration::from_millis(2);

/// Posts plans and knows which keys and buttons its events have left down. `S` is what the
/// question before each event reads; it changes between events only ([`Poster::between`]), so
/// once a change is made, no event is posted on an answer that is no longer true.
pub struct Poster<S> {
    state: Mutex<State<S>>,
    now: Box<dyn Fn() -> Micros + Send + Sync>,
}

struct State<S> {
    sink: Box<dyn EventSink>,
    down: Held,
    /// Counts the calls of [`Poster::release_all`]: a plan that started before one posts nothing
    /// after it.
    releases: u64,
    user: S,
}

impl<S> Poster<S> {
    pub fn new(
        sink: Box<dyn EventSink>,
        now: impl Fn() -> Micros + Send + Sync + 'static,
        user: S,
    ) -> Self {
        Self {
            state: Mutex::new(State {
                sink,
                down: Held::default(),
                releases: 0,
                user,
            }),
            now: Box::new(now),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<S>> {
        // Also after a panic, such as one while an event was posted: what is down has to come up.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn held(&self) -> Held {
        self.lock().down.clone()
    }

    /// See [`EventSink::begins`].
    pub fn begins(&self, action: &Action) {
        self.lock().sink.begins(action);
    }

    pub fn pointer(&self) -> Point {
        self.lock().sink.pointer()
    }

    /// Runs `change` at a moment when no event is being posted. It is how the right to post is
    /// taken away: once this has returned, a plan that `goes_on` now stops posts nothing more.
    pub fn between<T>(&self, change: impl FnOnce(&mut S) -> T) -> T {
        change(&mut self.lock().user)
    }

    /// Posts the plan's steps in order and returns when they are done or it has stopped.
    /// `goes_on` is asked before every event and every few milliseconds of a wait; at the first
    /// false nothing more is posted.
    pub fn post(&self, plan: &Plan, goes_on: impl Fn(&S) -> bool) -> Posted {
        self.post_judged(plan, goes_on, |_| None)
    }

    /// The same with a word on each step just before it: how the plan ends there, if it does.
    pub fn post_judged(
        &self,
        plan: &Plan,
        goes_on: impl Fn(&S) -> bool,
        mut before: impl FnMut(&Step) -> Option<Ending>,
    ) -> Posted {
        let started = self.lock().releases;
        let mut result = Posted {
            ending: Ending::Finished,
            first_us: None,
            last_us: None,
            done: 0,
            of: plan.count(),
        };
        let may = |state: &State<S>| goes_on(&state.user) && state.releases == started;
        for index in 0..plan.count() {
            let step = plan.step(index);
            if let Step::Wait { ms } = step {
                let end = Instant::now() + Duration::from_millis(ms.into());
                loop {
                    if !may(&self.lock()) {
                        result.ending = Ending::Interrupted;
                        return result;
                    }
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    std::thread::sleep(left.min(WAIT_SLICE));
                }
            } else {
                if let Some(ending) = before(&step) {
                    result.ending = ending;
                    return result;
                }
                // Asked and posted under the one lock that `release_all` and `between` take.
                let mut state = loop {
                    let mut state = self.lock();
                    if !may(&state) {
                        result.ending = Ending::Interrupted;
                        return result;
                    }
                    let Some(left) = state.sink.not_yet(&step) else {
                        break state;
                    };
                    drop(state);
                    std::thread::sleep(left.min(WAIT_SLICE));
                };
                if let Err(why) = state.sink.post(&step) {
                    result.ending = Ending::Failed(format!("{}: {why}", said(&step)));
                    return result;
                }
                state.down.note(&step);
                let posted = (self.now)();
                result.first_us.get_or_insert(posted);
                result.last_us = Some(posted);
            }
            result.done += 1;
        }
        result
    }

    /// Lets go of every key and button that is down, the buttons where the pointer is now, and
    /// ends the plan being posted, if there is one. What the system refused to let go of stays in
    /// [`Poster::held`].
    pub fn release_all(&self) {
        let mut state = self.lock();
        state.releases += 1;
        let pointer = state.sink.pointer();
        for step in release(&state.down, pointer).steps {
            if state.sink.post(&step).is_ok() {
                state.down.note(&step);
            }
        }
    }
}

/// An event in a few words, for the detail of one that was refused.
fn said(step: &Step) -> &'static str {
    match step {
        Step::Move(_) => "moving the pointer",
        Step::Drag(..) => "dragging",
        Step::ButtonDown { .. } => "pressing a mouse button",
        Step::ButtonUp { .. } => "letting go of a mouse button",
        Step::Scroll { .. } => "turning the wheel",
        Step::KeyDown(_) | Step::SystemKey(_) => "pressing a key",
        Step::KeyUp(_) => "letting go of a key",
        Step::Text(_) => "typing",
        Step::Wait { .. } => "waiting",
    }
}
