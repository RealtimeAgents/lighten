//! From the screen to the core: a thread that takes the display's newest picture, reads the
//! controls that go with it, blacks out what no model may see and sends it. The Mac's
//! `Shell/FrameSender.swift`; there the system hands the pictures over, here they are fetched.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use ra_core::broke;
use ra_embed::ShellEvent;
use ra_protocol::{
    Changed, Display, Displays, ElementsWhen, FrameId, FrameStages, FrameStep, Frontmost, Geometry,
    MAX_ELEMENTS, MAX_WINDOW_ELEMENTS, Micros, PerceiveMode, Point, Rect, Status, StatusCode,
    WindowElements,
};
use ra_words::Wording;

use crate::change::{FrameChange, Picture};
use crate::elements::{Skip, Step, Table, WholeStep, step, target, whole_step};
use crate::executor::Core;
use crate::place::{Pixels, Shows, Size, fitted};
use crate::privacy::{Change, PasswordManagers, Privacy};
use crate::reading::{Read, Reading};

/// The display's picture at full resolution.
pub struct Shot {
    pub picture: Picture,
    /// How long ago it was on the screen.
    pub age: Duration,
    /// How many pictures there were since the last one, beside this.
    pub skipped: u32,
}

/// A display being watched. Made and used on the frames' own thread.
pub trait Screen {
    /// The part of the screen it shows.
    fn place(&self) -> Rect;
    /// The newest picture, waited for at most `wait`; `None` when nothing was drawn. An error says
    /// why it can be watched no more: it is opened anew.
    fn next(&mut self, wait: Duration) -> Result<Option<Shot>, Wording>;
}

/// The windows on the screen, as a frame looks at them.
pub trait Desk: Send + Sync {
    fn front(&self) -> Front;
    /// Where windows of these apps show on the screen.
    fn kept_out(&self, apps: &[String]) -> Vec<Rect>;
    /// The ids of the password managers that have a window on the screen.
    fn managers(&self, _: &PasswordManagers) -> Vec<String> {
        Vec::new()
    }
    fn displays(&self) -> Vec<Display>;
    fn pointer(&self) -> Point;
}

#[derive(Debug, Clone, Default)]
pub struct Front {
    pub window: Option<Frontmost>,
    /// Where that window is on the screen; none for the desktop itself, which is on every display.
    pub place: Option<Rect>,
    /// The front app's other windows above that one, the topmost last: its menus.
    pub above: Vec<u32>,
}

/// What the core asks of the frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub display: u32,
    pub max_image: Size,
    pub max_fps: f64,
    pub heartbeat: Duration,
    pub quality: f64,
    pub excluded: Vec<String>,
}

/// Opens the display of a number.
pub type OpenScreen = Box<dyn Fn(u32) -> Result<Box<dyn Screen>, Wording> + Send>;

pub struct Parts {
    pub open: OpenScreen,
    pub desk: Arc<dyn Desk>,
    /// Without it frames go without controls.
    pub reading: Option<Arc<Reading>>,
    pub managers: PasswordManagers,
    /// Hears the front window's controls whenever they were read.
    pub controls: Box<dyn Fn(Option<Table>) + Send + Sync>,
}

/// A frame that was sent, as far as it is still held.
#[derive(Clone)]
pub struct Held {
    pub geometry: Geometry,
    /// The picture at the display's full resolution when it is the newest, else as it was sent.
    pub picture: Option<Arc<Picture>>,
    /// What of the screen is black in it.
    pub masks: Vec<Rect>,
}

/// This many frames are known by their number, and this many of them with their picture.
const REMEMBERED: usize = 64;
const PICTURED: usize = 8;
/// A display that is gone is looked for this often.
const RETRY: Duration = Duration::from_millis(500);
/// The displays are looked at this often: the watched one may go on while another comes, goes or
/// becomes the main one.
const LOOK: Duration = Duration::from_secs(1);
/// With more than one display the window in front is looked at this often: one that went to another
/// display changes nothing on the watched one, whose next frame may be a while off.
const GLANCE: Duration = Duration::from_millis(250);
/// How long a change of the settings may wait.
const TICK: Duration = Duration::from_millis(50);
/// The first frame that shows no change comes this soon after one that did, so that what was read
/// while things moved is read again soon after they came to rest.
const REST: Duration = Duration::from_millis(300);

enum Order {
    Configure(Settings),
    Perceive {
        mode: PerceiveMode,
        max_fps: f64,
        elements: ElementsWhen,
    },
    Stop,
}

pub struct Frames {
    shared: Arc<Shared>,
    orders: Sender<Order>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    core: Arc<dyn Core>,
    parts: SharedParts,
    state: Mutex<State>,
}

struct SharedParts {
    desk: Arc<dyn Desk>,
    reading: Option<Arc<Reading>>,
    managers: PasswordManagers,
    controls: Box<dyn Fn(Option<Table>) + Send + Sync>,
}

/// Which windows a read is of: the front one and those above it.
#[derive(Debug, Clone, PartialEq)]
struct Key(Option<i64>, Vec<u32>);

impl Key {
    fn of(front: &Front) -> Self {
        let own = front.window.iter().flat_map(|front| &front.window);
        let own = own.map(|window| window.id);
        Self(
            front.window.as_ref().map(|front| front.pid),
            own.chain(front.above.iter().copied()).collect(),
        )
    }
}

struct State {
    mode: PerceiveMode,
    reads: ElementsWhen,
    /// How many frames were taken up, and the last of them that showed a change.
    taken: u64,
    last_change: u64,
    /// The newest read that ended: at which frame it began, of what, what it found.
    ended: Option<(u64, Key, Option<Table>)>,
    reading: bool,
    whole: Option<Whole>,
    reading_whole: bool,
    sent: VecDeque<(FrameId, Held)>,
    newest: Option<Arc<Picture>>,
    /// Where the core was told that the window in front is; never with one display.
    place: Option<Rect>,
    privacy: Privacy,
    /// The picture the core has is black.
    black: bool,
    /// The password managers with a window on the screen: left out of the picture, as the apps are
    /// that the user keeps out, while another app is in front.
    managers: Vec<String>,
}

/// A read of all of a window, beside the frames.
#[derive(Clone)]
struct Whole {
    began: u64,
    frame: FrameId,
    geometry: Geometry,
    read: Read,
    quick: Table,
    ended: bool,
    table: Option<Table>,
    rested_at: Instant,
}

impl Frames {
    /// Nothing is captured before the first [`Frames::configure`].
    pub fn start(core: Arc<dyn Core>, parts: Parts) -> Self {
        let shared = Arc::new(Shared {
            core,
            parts: SharedParts {
                desk: parts.desk,
                reading: parts.reading,
                managers: parts.managers,
                controls: parts.controls,
            },
            state: Mutex::new(State {
                mode: PerceiveMode::Normal,
                reads: ElementsWhen::OnChange,
                taken: 0,
                last_change: 0,
                ended: None,
                reading: false,
                whole: None,
                reading_whole: false,
                sent: VecDeque::new(),
                newest: None,
                place: None,
                privacy: Privacy::default(),
                black: false,
                managers: Vec::new(),
            }),
        });
        let (orders, queue) = channel();
        let watch = Watch {
            shared: shared.clone(),
            open: parts.open,
            next_id: 1,
            layout: 1,
            displays: shared.parts.desk.displays(),
            stopped: false,
            previous: None,
            skipped: 0,
        };
        let thread = std::thread::spawn(broke::heard(move || watch.run(&queue)));
        Self {
            shared,
            orders,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn configure(&self, settings: Settings) {
        // It fails only once the frames have stopped.
        let _ = self.orders.send(Order::Configure(settings));
    }

    pub fn perceive(&self, mode: PerceiveMode, max_fps: f64, elements: ElementsWhen) {
        let order = Order::Perceive {
            mode,
            max_fps,
            elements,
        };
        let _ = self.orders.send(order);
    }

    /// The frame of this number, while it is known.
    pub fn held(&self, id: FrameId) -> Option<Held> {
        let state = self.shared.lock();
        let newest = state.sent.back().map(|(newest, _)| *newest);
        let (_, held) = state.sent.iter().find(|(known, _)| *known == id)?;
        let mut held = held.clone();
        if newest == Some(id) && state.newest.is_some() {
            held.picture = state.newest.clone();
        }
        Some(held)
    }

    /// The newest picture at full resolution, and what is black in the newest frame.
    pub fn newest(&self) -> Option<Held> {
        let id = self.shared.lock().sent.back()?.0;
        self.held(id)
    }

    /// Whether the screen is hidden from the models now.
    pub fn hidden(&self) -> bool {
        self.shared.lock().privacy.is_hidden()
    }

    /// The password managers with a window on the screen, by their ids.
    pub fn managers(&self) -> Vec<String> {
        self.shared.lock().managers.clone()
    }

    pub fn stop(&self) {
        let _ = self.orders.send(Order::Stop);
        if let Some(thread) = self.thread.lock().expect("no holder panics").take() {
            // One that panicked has said so.
            let _ = thread.join();
        }
    }
}

/// The frames' thread.
struct Watch {
    shared: Arc<Shared>,
    open: OpenScreen,
    next_id: FrameId,
    layout: u64,
    displays: Vec<Display>,
    /// The core was told that there is no picture.
    stopped: bool,
    /// What was sent last, for what changed since: of which display and place, within what size.
    previous: Option<((u32, Rect, Size), Arc<Picture>)>,
    skipped: u32,
}

/// The settings with what a policy asks for on top.
struct Pace {
    settings: Settings,
    fps: Option<f64>,
}

impl Pace {
    fn between(&self) -> Duration {
        let fps = self.fps.unwrap_or(self.settings.max_fps);
        Duration::from_secs_f64(1.0 / fps.clamp(0.1, 120.0))
    }
}

impl Watch {
    fn run(mut self, orders: &Receiver<Order>) {
        let mut pace = loop {
            match orders.recv() {
                Ok(Order::Configure(settings)) => {
                    break Pace {
                        settings,
                        fps: None,
                    };
                }
                Ok(Order::Perceive { mode, elements, .. }) => self.perceives(mode, elements),
                Ok(Order::Stop) | Err(_) => return,
            }
        };
        let mut screen: Option<(u32, Box<dyn Screen>)> = None;
        let mut last_sent = Instant::now() - pace.settings.heartbeat;
        // The last frame showed a change: the next that shows none says that the screen came to rest.
        let mut last_changed = false;
        let mut wait = Duration::ZERO;
        let mut looked: Option<Instant> = None;
        let mut glanced = Instant::now();
        loop {
            // Sleeps what is left between two frames, and hears the core at once.
            match orders.recv_timeout(wait) {
                Ok(Order::Configure(settings)) => pace.settings = settings,
                Ok(Order::Perceive {
                    mode,
                    max_fps,
                    elements,
                }) => {
                    pace.fps = (mode == PerceiveMode::Motion).then_some(max_fps);
                    self.perceives(mode, elements);
                }
                Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let display = pace.settings.display;
            if looked.is_none_or(|looked| looked.elapsed() >= LOOK) {
                looked = Some(Instant::now());
                let parts = &self.shared.parts;
                let managers = parts.desk.managers(&parts.managers);
                self.shared.lock().managers = managers;
                // The watched one may have moved with the others.
                if self.layout_moved() {
                    screen = None;
                }
            }
            if self.displays.len() > 1 && glanced.elapsed() >= GLANCE {
                glanced = Instant::now();
                let place = self.shared.parts.desk.front().place;
                if place.is_some() && place != self.shared.lock().place {
                    // The next frame is due: it says so.
                    last_sent = glanced - pace.settings.heartbeat.max(pace.between());
                }
            }
            if screen.as_ref().is_none_or(|(open, _)| *open != display) {
                self.layout_moved();
                // Only the controls on the display that was watched were read.
                let mut state = self.shared.lock();
                (state.ended, state.whole) = (None, None);
                drop(state);
                // The system may allow a display to be watched only once at a time.
                drop(screen.take());
                match (self.open)(display) {
                    Ok(opened) => screen = Some((display, opened)),
                    Err(why) => {
                        self.lost(why);
                        wait = RETRY;
                        continue;
                    }
                }
            }
            let (_, watched) = screen.as_mut().expect("opened above");
            let due = (last_sent + pace.between()).saturating_duration_since(Instant::now());
            if !due.is_zero() {
                wait = due.min(TICK);
                continue;
            }
            wait = Duration::ZERO;
            let quiet = match last_changed {
                true => REST.min(pace.settings.heartbeat),
                false => pace.settings.heartbeat,
            };
            let left = (last_sent + quiet).saturating_duration_since(Instant::now());
            let place = watched.place();
            match watched.next(left.min(TICK)) {
                Ok(shot) => {
                    if self.stopped {
                        self.stopped = false;
                        self.status(
                            StatusCode::CaptureResumed,
                            "the screen is seen again".into(),
                        );
                    }
                    if let Some(changed) = self.take(shot, place, &pace.settings, left.is_zero()) {
                        last_sent = Instant::now();
                        last_changed = changed;
                    }
                }
                Err(why) => {
                    // A change of the displays, or the lock screen: most often it opens again at once.
                    drop(screen.take());
                    screen = match (self.open)(display) {
                        Ok(opened) => Some((display, opened)),
                        Err(_) => {
                            self.lost(why);
                            wait = RETRY;
                            None
                        }
                    };
                    self.layout_moved();
                }
            }
        }
    }

    fn perceives(&self, mode: PerceiveMode, elements: ElementsWhen) {
        let mut state = self.shared.lock();
        (state.mode, state.reads) = (mode, elements);
    }

    fn status(&self, code: StatusCode, detail: Wording) {
        self.shared.status(code, detail);
    }

    fn lost(&mut self, why: Wording) {
        if !self.stopped {
            self.stopped = true;
            self.status(StatusCode::CaptureStopped, why);
        }
    }

    /// Tells the core when the displays are not what they were; whether it did.
    fn layout_moved(&mut self) -> bool {
        let displays = self.shared.parts.desk.displays();
        // A name that the system tells only now is no change of theirs.
        let place = |one: &Display| (one.id, one.origin, one.size, one.pixels, one.main);
        if displays
            .iter()
            .map(place)
            .eq(self.displays.iter().map(place))
        {
            return false;
        }
        self.displays = displays.clone();
        self.layout += 1;
        self.previous = None;
        self.shared.lock().place = None;
        let event = ShellEvent::Displays(Displays {
            displays,
            layout: self.layout,
        });
        self.shared.core.send(event, Bytes::new());
        true
    }

    /// Sends the shot, or a heartbeat without one; whether what was sent, if anything, shows a change.
    fn take(
        &mut self,
        shot: Option<Shot>,
        place: Rect,
        settings: &Settings,
        due: bool,
    ) -> Option<bool> {
        let shared = self.shared.clone();
        let arrived_us = shared.core.now_us();
        let mut fresh = None;
        if let Some(shot) = shot {
            self.skipped += shot.skipped;
            let size = shot.picture.size;
            let mut full = shot.picture;
            // Read after the picture was taken; a window that moved since shows for one frame at
            // most where it was, and its place now is black already.
            let whole = Geometry {
                image: size,
                source: place,
                display: settings.display,
                layout: self.layout,
            };
            let kept_out = [settings.excluded.clone(), shared.lock().managers.clone()].concat();
            for rect in shared.parts.desk.kept_out(&kept_out) {
                if let Some(pixels) = whole.pixels_of(&rect) {
                    full.blacken(&pixels);
                }
            }
            let full = Arc::new(full);
            let small = match fitted(size, settings.max_image) {
                fitted if fitted == size => full.clone(),
                fitted => Arc::new(scaled(&full, fitted)),
            };
            let captured_us = arrived_us.saturating_sub(shot.age.as_micros() as Micros);
            fresh = Some((captured_us, full, small));
        }
        let of = (settings.display, place, settings.max_image);
        let previous = self.previous.take().filter(|(before, _)| *before == of);
        let (captured_us, picture, change) = match (fresh, previous) {
            (None, None) => return None,
            (None, Some((_, before))) => {
                if !due {
                    self.previous = Some((of, before));
                    return None;
                }
                (arrived_us, before, FrameChange::Nothing)
            }
            (Some((at, full, small)), previous) => {
                let change = match &previous {
                    Some((_, before)) => {
                        FrameChange::between(&[Pixels::all(small.size)], &small, before)
                    }
                    None => FrameChange::Everything,
                };
                if change == FrameChange::Nothing && !due {
                    self.previous = previous;
                    return None;
                }
                shared.lock().newest = Some(full);
                (at, small, change)
            }
        };
        self.previous = Some((of, picture.clone()));
        let geometry = Geometry {
            image: picture.size,
            source: place,
            display: settings.display,
            layout: self.layout,
        };
        let id = self.next_id;
        self.next_id += 1;
        let stages = FrameStages {
            arrived_us,
            taken_us: arrived_us,
            frontmost_us: arrived_us,
            elements_us: None,
            encoded_us: None,
            skipped: Vec::new(),
        };
        let skipped = std::mem::take(&mut self.skipped);
        let changed = change != FrameChange::Nothing;
        shared.send(Taken {
            id,
            captured_us,
            geometry,
            picture,
            change,
            skipped,
            stages,
            settings,
            several: self.displays.len() > 1,
        });
        Some(changed)
    }
}

struct Taken<'a> {
    id: FrameId,
    captured_us: Micros,
    geometry: Geometry,
    picture: Arc<Picture>,
    change: FrameChange,
    skipped: u32,
    stages: FrameStages,
    settings: &'a Settings,
    /// There is more than one display.
    several: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no holder panics")
    }

    fn status(&self, code: StatusCode, detail: Wording) {
        let event = ShellEvent::Status(Status {
            code,
            detail: Some(detail),
            permissions: None,
            allowed_apps: None,
        });
        self.core.send(event, Bytes::new());
    }

    fn send(self: &Arc<Self>, taken: Taken) {
        let Taken {
            id,
            captured_us,
            geometry,
            picture,
            change,
            skipped,
            mut stages,
            settings,
            several,
        } = taken;
        let front = self.parts.desk.front();
        if let Some(rect) = front.place.filter(|_| several) {
            let before = self.lock().place.replace(rect);
            if before != Some(rect) {
                self.core.send(ShellEvent::Front { rect }, Bytes::new());
            }
        }
        stages.frontmost_us = self.core.now_us();
        let left_out = front.window.as_ref().is_some_and(|front| {
            let id = front.bundle_id.as_ref();
            id.is_some_and(|id| settings.excluded.contains(id))
        });
        let reason = self.parts.managers.reason(front.window.as_ref());
        let (hidden, hides) = {
            let mut state = self.lock();
            // One that has just been opened is in front first.
            let manager = front.window.iter().filter(|_| reason.is_some());
            for id in manager.filter_map(|front| front.bundle_id.as_ref()) {
                if !state.managers.contains(id) {
                    state.managers.push(id.clone());
                }
            }
            state.privacy.look(reason, captured_us, self.core.now_us())
        };
        let changed = change != FrameChange::Nothing;
        if let Some(reading) = &self.parts.reading {
            self.read(reading, &front, &geometry, settings, changed, &mut stages);
        }
        let key = Key::of(&front);
        let (table, reads) = {
            let state = self.lock();
            let ended = state.ended.as_ref().filter(|(_, of, _)| *of == key);
            (ended.and_then(|(_, _, table)| table.clone()), state.reads)
        };
        let masks: Vec<Rect> = match hidden {
            true => vec![geometry.source],
            false => table
                .iter()
                .flat_map(|table| table.secure.clone())
                .collect(),
        };
        let shown_again = {
            let mut state = self.lock();
            let held = Held {
                geometry,
                picture: Some(picture.clone()),
                masks: masks.clone(),
            };
            state.sent.push_back((id, held));
            if state.sent.len() > REMEMBERED {
                state.sent.pop_front();
            }
            let old = state.sent.len().saturating_sub(PICTURED + 1);
            if state.sent.len() > PICTURED {
                state.sent[old].1.picture = None;
            }
            !hidden && state.black
        };
        // A frame that shows no change goes without its picture: the core has it already, but for
        // the first that shows the screen again, whose picture the core has only black.
        let mut jpeg = Bytes::new();
        if changed || shown_again {
            jpeg = encoded(&blackened(&picture, &geometry, &masks), settings.quality);
            stages.encoded_us = Some(self.core.now_us());
            self.lock().black = hidden;
        }
        // Before the frame, so that the core takes it as hidden or shown.
        match hides {
            Some(Change::Hidden(why)) => self.status(StatusCode::ScreenHidden, why),
            Some(Change::Shown) => {
                self.status(StatusCode::ScreenShown, "the screen is shown again".into());
            }
            None => {}
        }
        let mut told = front.window.clone();
        if (hidden || left_out)
            && let Some(window) = told.as_mut().and_then(|front| front.window.as_mut())
        {
            window.title = None;
        }
        let elements = table
            .as_ref()
            .filter(|_| reads != ElementsWhen::Off && !hidden);
        let event = ShellEvent::Frame {
            frame_id: id,
            captured_us,
            geometry,
            changed: match shown_again && !changed {
                true => Changed::Everything {},
                false => Changed::from(&change),
            },
            skipped,
            frontmost: told,
            pointer: geometry.in_image(self.parts.desk.pointer()),
            elements: elements.map(|table| table.in_image(&geometry, MAX_ELEMENTS)),
            stages: Some(Box::new(stages)),
        };
        self.core.send(event, jpeg);
        if let Some(reading) = &self.parts.reading {
            let table = table.filter(|_| !hidden);
            self.go_on(reading, id, geometry, &front, table);
        }
    }

    /// Reads the front window's controls for a frame, beside it, or not at all ([`step`]).
    fn read(
        self: &Arc<Self>,
        reading: &Arc<Reading>,
        front: &Front,
        geometry: &Geometry,
        settings: &Settings,
        changed: bool,
        stages: &mut FrameStages,
    ) {
        let key = Key::of(front);
        let (step, began, stale) = {
            let mut state = self.lock();
            state.taken += 1;
            if changed {
                state.last_change = state.taken;
            }
            let ended = state.ended.as_ref();
            let stale = ended.is_none_or(|(began, ..)| state.last_change > *began);
            let known = ended.is_some_and(|(_, of, _)| *of == key);
            let table = ended.and_then(|(_, _, table)| table.as_ref());
            // Read with a picture that had only just changed: a control that was on its way, as in a
            // menu that opens by growing, may have been said to be where it was then. The first frame
            // that shows the screen at rest reads once more.
            let early = !changed && ended.is_some_and(|(began, ..)| *began == state.last_change);
            let front = front.window.as_ref();
            let holds =
                known && table.is_some_and(|table| table.still_holds(front, stale || early));
            let step = step(state.mode, state.reads, known, holds, state.reading);
            if step == Step::ReadBeside {
                state.reading = true;
            }
            (step, state.taken, stale)
        };
        let what = target(front.window.as_ref(), reading.own(), &settings.excluded);
        let what = what
            .map(|(pid, window)| Read::quick(pid, window, front.above.clone(), geometry.source));
        match step {
            Step::Wait => {
                let found = what.and_then(|what| reading.read(what));
                self.ended(began, key, found);
                stages.elements_us = Some(self.core.now_us());
                return;
            }
            Step::ReadBeside => {
                let (shared, reading) = (self.clone(), reading.clone());
                std::thread::spawn(broke::heard(move || {
                    let found = what.and_then(|what| reading.read(what));
                    shared.lock().reading = false;
                    shared.ended(began, key, found);
                }));
            }
            Step::Keep => {}
        }
        if stale {
            stages.skipped = vec![FrameStep::Elements];
        }
    }

    fn ended(&self, began: u64, key: Key, found: Result<Table, Skip>) {
        let mut state = self.lock();
        if state
            .ended
            .as_ref()
            .is_some_and(|(newer, ..)| began < *newer)
        {
            return;
        }
        let table = found.ok();
        state.ended = Some((began, key, table.clone()));
        // A click in the background lands on a control of the table the model saw last.
        let whole = state.whole.as_ref().and_then(|whole| whole.table.as_ref());
        (self.parts.controls)(table.map(|table| table.completed(whole)));
    }

    /// Reads on the window of a frame that was sent, where its own read stopped at a limit.
    fn go_on(
        self: &Arc<Self>,
        reading: &Arc<Reading>,
        frame: FrameId,
        geometry: Geometry,
        front: &Front,
        table: Option<Table>,
    ) {
        let first = {
            let mut state = self.lock();
            let normal = state.mode == PerceiveMode::Normal && state.reads != ElementsWhen::Off;
            let read = table.filter(|_| normal);
            let last = state.whole.as_ref();
            let next = whole_step(
                read.as_ref(),
                last.map(|last| &last.quick),
                last.is_some_and(|last| !last.ended),
                last.is_some_and(|last| state.last_change > last.began),
                last.is_some_and(|last| Instant::now() >= last.rested_at),
            );
            match (next, read) {
                (WholeStep::Keep, _) => return,
                (WholeStep::Start, Some(quick)) => {
                    let above = front.above.clone();
                    let read = Read::quick(quick.pid, quick.window, above, geometry.source);
                    state.whole = Some(Whole {
                        began: state.taken,
                        frame,
                        geometry,
                        read: read.whole(),
                        quick,
                        ended: false,
                        table: last.and_then(|last| last.table.clone()),
                        rested_at: Instant::now(),
                    });
                }
                _ => state.whole = None,
            }
            // One at work, no longer the newest, stops, and then takes up the new one.
            if state.whole.is_none() || state.reading_whole {
                return;
            }
            state.reading_whole = true;
            state.whole.clone()
        };
        let (shared, reading) = (self.clone(), reading.clone());
        std::thread::spawn(broke::heard(move || shared.read_wholes(&reading, first)));
    }

    fn read_wholes(self: Arc<Self>, reading: &Reading, mut next: Option<Whole>) {
        while let Some(whole) = next {
            let began = Instant::now();
            let (shared, number) = (self.clone(), whole.began);
            let newest = move || {
                let state = shared.lock();
                state.whole.as_ref().map(|whole| whole.began) == Some(number)
            };
            let is_newest = newest.clone();
            let found = reading.read_whole(whole.read.clone(), move || !is_newest());
            let table = found.ok();
            next = {
                let mut state = self.lock();
                match &mut state.whole {
                    Some(newest) if newest.began == whole.began => {
                        newest.ended = true;
                        newest.table = table.clone();
                        newest.rested_at = Instant::now() + began.elapsed();
                        state.reading_whole = false;
                        // The executor finds a control the frames' own reads do not reach by it. Told
                        // with the lock held, so that a newer table never comes before this one.
                        let quick = state.ended.as_ref().and_then(|(_, _, table)| table.clone());
                        if let (Some(table), Some(quick)) = (&table, quick) {
                            (self.parts.controls)(Some(quick.completed(Some(table))));
                        }
                        None
                    }
                    Some(newer) => Some(newer.clone()),
                    None => {
                        state.reading_whole = false;
                        None
                    }
                }
            };
            if let Some(table) = table
                && newest()
            {
                let event = ShellEvent::Elements(WindowElements {
                    frame_id: whole.frame,
                    elements: table.in_image(&whole.geometry, MAX_WINDOW_ELEMENTS),
                });
                self.core.send(event, Bytes::new());
            }
        }
    }
}

/// The picture with these places of the screen black; the same one when there is none.
pub fn blackened(picture: &Arc<Picture>, geometry: &Geometry, masks: &[Rect]) -> Arc<Picture> {
    if masks.is_empty() {
        return picture.clone();
    }
    let at = Geometry {
        image: picture.size,
        ..*geometry
    };
    let mut black = (**picture).clone();
    for pixels in masks.iter().filter_map(|mask| at.pixels_of(mask)) {
        black.blacken(&pixels);
    }
    Arc::new(black)
}

/// Smaller, with every pixel of the large one in it.
pub fn scaled(picture: &Picture, size: Size) -> Picture {
    use fast_image_resize::images::{Image, ImageRef};
    use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    let [w, h] = picture.size;
    let from = ImageRef::new(w, h, &picture.bgrx, PixelType::U8x4).expect("four bytes a pixel");
    let mut to = Image::new(size[0], size[1], PixelType::U8x4);
    // The fourth byte says nothing: it is not multiplied in.
    let how = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Hamming))
        .use_alpha(false);
    (Resizer::new().resize(&from, &mut to, &how)).expect("both have four bytes a pixel");
    Picture {
        size,
        bgrx: to.into_vec(),
    }
}

pub fn encoded(picture: &Picture, quality: f64) -> Bytes {
    let mut jpeg = Vec::new();
    let [w, h] = picture.size.map(|side| side as u16);
    let quality = (quality * 100.0).round().clamp(1.0, 100.0) as u8;
    jpeg_encoder::Encoder::new(&mut jpeg, quality)
        .encode(&picture.bgrx, w, h, jpeg_encoder::ColorType::Bgra)
        .expect("a buffer takes all of it, and its size fits the format");
    jpeg.into()
}
