//! Reading a window's controls beside the frames: on three threads of their own, so that an app that
//! does not answer holds up no frame. The Mac's `Shell/ElementReader.swift`, but for the walk
//! through the system's tree, which is a shell's own ([`WindowReader`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::time::Duration;

use ra_protocol::{
    Frontmost, Geometry, LocateQuery, Located, MAX_ELEMENTS, MAX_WINDOW_ELEMENTS, Point, Rect,
    Surface,
};

use crate::elements::{Skip, Table};
use crate::place::Shows;

/// One read of a window.
#[derive(Debug, Clone)]
pub struct Read {
    pub pid: i64,
    pub window: u32,
    /// The app's windows above it, such as its menus, which are read with it.
    pub above: Vec<u32>,
    /// What the frame shows of the screen: a control outside is out of sight.
    pub visible: Rect,
    pub time: Duration,
    /// The most objects of the tree it looks at, and the most controls it lists.
    pub nodes: usize,
    pub controls: usize,
    /// Controls scrolled out of sight are listed too.
    pub out_of_sight: bool,
}

impl Read {
    /// For a frame, which waits for it.
    pub fn quick(pid: i64, window: u32, above: Vec<u32>, visible: Rect) -> Self {
        Self {
            pid,
            window,
            above,
            visible,
            time: Duration::from_millis(100),
            nodes: 4000,
            controls: MAX_ELEMENTS,
            out_of_sight: false,
        }
    }

    /// Of the whole window, beside the frames.
    pub fn whole(self) -> Self {
        Self {
            time: Duration::from_secs(1),
            nodes: 20_000,
            controls: MAX_WINDOW_ELEMENTS,
            ..self
        }
    }

    /// For a control of a name.
    fn search(self, out_of_sight: bool) -> Self {
        Self {
            time: Duration::from_millis(if out_of_sight { 800 } else { 150 }),
            nodes: 20_000,
            controls: 20_000,
            out_of_sight,
            ..self
        }
    }
}

/// What is at a point of the screen.
pub struct Spot {
    pub pid: i64,
    pub app_id: Option<String>,
    pub window: u32,
    pub control: Option<ra_protocol::Element>,
    pub surface: Option<Surface>,
    /// Its app and window, when that is an app's ordinary window beside the one in front.
    pub beside: Option<Frontmost>,
}

/// The system's accessibility, used on the thread it was made on.
pub trait WindowReader {
    /// `goes_on` is asked between objects: false ends the read where it is.
    fn read(&self, what: &Read, goes_on: &dyn Fn() -> bool) -> Result<Table, Skip>;
    fn at(&self, point: Point) -> Result<Spot, Skip>;
    fn app_id(&self, pid: i64) -> Option<String>;
}

type Job<T> = Box<dyn FnOnce(&T) + Send>;

/// A thread that has something of the system's which only the thread it was made on may use, and
/// asks it one question at a time: a question that hangs holds nobody up.
pub struct Beside<T: ?Sized> {
    jobs: Sender<Job<T>>,
    busy: Arc<AtomicBool>,
}

impl<T: ?Sized + 'static> Beside<T> {
    pub fn start(make: impl FnOnce() -> Box<T> + Send + 'static) -> Self {
        let (jobs, queue) = channel::<Job<T>>();
        std::thread::spawn(move || {
            let reader = make();
            for job in queue {
                job(&*reader);
            }
        });
        let busy = Arc::new(AtomicBool::new(false));
        Self { jobs, busy }
    }

    /// The job's answer, or `None` when it takes longer than `wait` or an earlier one still does.
    pub fn ask<A: Send + 'static>(
        &self,
        wait: Duration,
        job: impl FnOnce(&T) -> A + Send + 'static,
    ) -> Option<A> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return None;
        }
        let (answer, answered) = sync_channel(1);
        let at_work = self.busy.clone();
        let job: Job<T> = Box::new(move |reader| {
            let said = job(reader);
            // First: whoever has the answer may ask again at once.
            at_work.store(false, Ordering::Release);
            // Nobody waits any more for one that took too long.
            let _ = answer.send(said);
        });
        self.jobs.send(job).ok()?;
        answered.recv_timeout(wait).ok()
    }
}

/// Past its time a read ends with the request it is at, which has a limit of its own.
const GRACE: Duration = Duration::from_millis(400);

pub struct Reading {
    quick: Beside<dyn WindowReader>,
    whole: Beside<dyn WindowReader>,
    search: Beside<dyn WindowReader>,
    own: i64,
}

impl Reading {
    /// `make` is called on each of the threads. `own` is this program's process.
    pub fn start(
        make: impl Fn() -> Box<dyn WindowReader> + Send + Sync + 'static,
        own: i64,
    ) -> Self {
        let make = Arc::new(make);
        let thread = || {
            let make = make.clone();
            Beside::start(move || make())
        };
        Self {
            quick: thread(),
            whole: thread(),
            search: thread(),
            own,
        }
    }

    pub fn own(&self) -> i64 {
        self.own
    }

    pub fn read(&self, what: Read) -> Result<Table, Skip> {
        let wait = what.time + GRACE;
        (self.quick)
            .ask(wait, move |reader| reader.read(&what, &|| true))
            .unwrap_or(Err(Skip::Unreadable))
    }

    /// Gives way to the frames' own reads, and ends when `stopped` says so.
    pub fn read_whole(
        &self,
        what: Read,
        stopped: impl Fn() -> bool + Send + 'static,
    ) -> Result<Table, Skip> {
        let quick = self.quick.busy.clone();
        // It stands aside for as long as the frames' reads take.
        let wait = 3 * what.time + GRACE;
        let goes_on = move || {
            while quick.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            !stopped()
        };
        (self.whole)
            .ask(wait, move |reader| reader.read(&what, &goes_on))
            .unwrap_or(Err(Skip::Unreadable))
    }

    /// The controls `query` asks for, in the image pixels of a frame, without its request's id.
    pub fn locate(
        &self,
        query: LocateQuery,
        geometry: Geometry,
        excluded: Vec<String>,
    ) -> Result<Located, Skip> {
        let own = self.own;
        let kept_out = move |pid: i64, app: Option<String>| match app {
            _ if pid == own => Some(Skip::OwnApp),
            Some(app) if excluded.contains(&app) => Some(Skip::ExcludedApp),
            _ => None,
        };
        let look = move |reader: &(dyn WindowReader + 'static)| match query {
            LocateQuery::Point { at } => {
                let spot = reader.at(geometry.on_screen(at))?;
                if let Some(skip) = kept_out(spot.pid, spot.app_id) {
                    return Err(skip);
                }
                let controls = u32::from(spot.control.is_some());
                let table = Table {
                    pid: spot.pid,
                    window: spot.window,
                    items: spot.control.into_iter().collect(),
                    secure: Vec::new(),
                    truncated: false,
                };
                Ok((table, controls, spot.surface, spot.beside))
            }
            LocateQuery::Name {
                name,
                pid,
                window,
                out_of_sight,
            } => {
                if let Some(skip) = kept_out(pid, reader.app_id(pid)) {
                    return Err(skip);
                }
                let what = Read::quick(pid, window, Vec::new(), geometry.source);
                let table = reader.read(&what.search(out_of_sight), &|| true)?;
                let controls = table.items.len() as u32;
                Ok((table.bearing(&name), controls, None, None))
            }
        };
        let began = std::time::Instant::now();
        let (table, controls, surface, beside) = (self.search)
            .ask(Duration::from_secs(2), look)
            .unwrap_or(Err(Skip::Unreadable))?;
        let elements = table.in_image(&geometry, usize::MAX);
        Ok(Located {
            request_id: 0,
            elements: elements.items,
            surface,
            beside,
            controls,
            truncated: elements.truncated,
            elapsed_us: began.elapsed().as_micros() as u64,
        })
    }
}
