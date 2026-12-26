//! `ra-desktop --self-test NAME`: what only a real desktop can show. Each test says first what it
//! does to the computer and for how long, and waits a moment in which Ctrl+C ends it. Nothing of
//! what is on the screen is kept or printed.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ra_protocol::{Button, Display, Point, Rect};
use ra_shell::person::Input;
use ra_shell::plan::{KeyMap, Step};
use ra_shell::poster::EventSink;
use ra_shell::reading::{Read, WindowReader};
use x11rb::COPY_DEPTH_FROM_PARENT;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::access::Reader;
use crate::open;
use crate::x11::desktop::{self, Window};
use crate::x11::input::Mouse;
use crate::x11::keyboard::{Keyboard, Layout};
use crate::x11::person::Watch;
use crate::x11::{self, capture, displays, said};

struct Test {
    name: &'static str,
    does: &'static str,
    seconds: u32,
    run: fn() -> Result<String, String>,
}

const TESTS: [Test; 5] = [
    Test {
        name: "capture",
        does: "takes pictures of every display and counts them; none is kept",
        seconds: 5,
        run: pictures,
    },
    Test {
        name: "controls",
        does: "reads the controls of the window in front and says how many there are of each kind",
        seconds: 5,
        run: controls,
    },
    Test {
        name: "input",
        does: "shows a small white window on every display, clicks, turns the wheel and types in \
               it, and closes it; leave the mouse and the keyboard alone",
        seconds: 5,
        run: posted,
    },
    Test {
        name: "hooks",
        does: "counts your own use of the mouse and the keyboard, and not which keys: move the \
               mouse, click, turn the wheel and press a key",
        seconds: 10,
        run: heard,
    },
    Test {
        name: "policy",
        does: "runs the program beside this one that a policy's code is in, ends it once and says \
               what the system refuses it; it shows nothing",
        seconds: 5,
        run: policy,
    },
];

pub const NAMES: &str = "capture|controls|input|hooks|policy";
const BEFORE: Duration = Duration::from_secs(5);

pub fn run(name: Option<&str>) -> ExitCode {
    let Some(test) = TESTS.iter().find(|test| Some(test.name) == name) else {
        eprintln!("ra-desktop --self-test {NAMES}");
        for one in TESTS {
            eprintln!(
                "  {}: {} (about {} seconds)",
                one.name, one.does, one.seconds
            );
        }
        return ExitCode::from(2);
    };
    eprintln!(
        "In {} seconds this test {}. It takes about {} seconds. Ctrl+C stops it.",
        BEFORE.as_secs(),
        test.does,
        test.seconds
    );
    std::thread::sleep(BEFORE);
    match x11::open().map_err(String::from).and_then(|_| (test.run)()) {
        Ok(found) => {
            println!("{}: passed\n{found}", test.name);
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("{}: FAILED\n{why}", test.name);
            ExitCode::FAILURE
        }
    }
}

fn pictures() -> Result<String, String> {
    let all = displays::all();
    let mut lines = Vec::new();
    for display in &all {
        let mut screen = capture::open(display.id)?;
        let (mut count, mut slowest) = (0, Duration::ZERO);
        let end = Instant::now() + Duration::from_secs(4) / all.len() as u32;
        while Instant::now() < end {
            let Some(shot) = screen.next(Duration::from_millis(100))? else {
                continue;
            };
            if shot.picture.size != display.pixels {
                return Err(format!(
                    "display {} has {:?} pixels and its picture {:?}",
                    display.id, display.pixels, shot.picture.size
                ));
            }
            count += 1;
            slowest = slowest.max(shot.age);
            let pixels = shot.picture.bgrx.as_chunks::<4>().0;
            if count == 1 && pixels.iter().all(|pixel| pixel[..3] == [0, 0, 0]) {
                return Err(format!("display {}: the picture is black", display.id));
            }
        }
        lines.push(format!(
            "{}: {count} pictures of {:?}, taken in {} ms at most; windows are drawn together: {}",
            display.name.as_deref().unwrap_or_default(),
            display.pixels,
            slowest.as_millis(),
            capture::is_composited()
        ));
    }
    Ok(lines.join("\n"))
}

fn controls() -> Result<String, String> {
    let front = desktop::front().ok_or("no window is in front")?;
    let mut what = Read::quick(front.pid, front.window.0, Vec::new(), front.rect);
    what.time = Duration::from_secs(3);
    let reader = Reader::new();
    if !reader.is_there() {
        return Err("this desktop has no accessibility bus (at-spi2-core)".into());
    }
    let begun = Instant::now();
    let table = reader
        .read(&what, &|| true)
        .map_err(|why| format!("the window was not read: {}", why.in_words()))?;
    let took = begun.elapsed().as_millis();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for item in &table.items {
        *kinds.entry(format!("{:?}", item.role)).or_default() += 1;
    }
    let app = front.app_id().unwrap_or_default();
    match kinds.is_empty() {
        true => Err(format!("{app} showed no control in {took} ms")),
        false => Ok(format!(
            "{app}, {took} ms, whole: {}: {kinds:?}",
            !table.truncated
        )),
    }
}

/// What the test's own window was sent.
#[derive(Debug, PartialEq)]
enum Got {
    Click([i16; 2]),
    Wheel(u8),
    Letter(char),
    Left,
}

const TEXT: &str = "Aé中😀";

/// A white window of the test's own, on a connection of its own.
struct Own {
    x: RustConnection,
    window: u32,
}

impl Own {
    fn show(display: &Display) -> Result<Self, String> {
        let (x, number) = x11::connect()?;
        let screen = &x.setup().roots[number];
        let window = x.generate_id().map_err(said)?;
        let [w, h] = [400_u16, 300];
        let middle = [0, 1].map(|axis| display.origin[axis] + display.size[axis] / 2.0);
        let [left, top] = [
            middle[0] as i16 - w as i16 / 2,
            middle[1] as i16 - h as i16 / 2,
        ];
        let events = EventMask::BUTTON_PRESS | EventMask::KEY_PRESS;
        let about = CreateWindowAux::new()
            .background_pixel(screen.white_pixel)
            .event_mask(events);
        let (root, input) = (screen.root, WindowClass::INPUT_OUTPUT);
        let depth = COPY_DEPTH_FROM_PARENT;
        x.create_window(depth, window, root, left, top, w, h, 0, input, 0, &about)
            .map_err(said)?;
        let (name, text) = (AtomEnum::WM_NAME, AtomEnum::STRING);
        x.change_property8(PropMode::REPLACE, window, name, text, b"Lighten's own test")
            .map_err(said)?;
        x.map_window(window).map_err(said)?;
        x.sync().map_err(said)?;
        std::thread::sleep(Duration::from_millis(400));
        Ok(Self { x, window })
    }

    fn got(&self) -> Result<Vec<Got>, String> {
        std::thread::sleep(Duration::from_millis(200));
        let mut got = Vec::new();
        while let Some(event) = self.x.poll_for_event().map_err(said)? {
            match event {
                Event::ButtonPress(event) if event.detail == 1 => {
                    got.push(Got::Click([event.root_x, event.root_y]));
                }
                Event::ButtonPress(event) => got.push(Got::Wheel(event.detail)),
                Event::KeyPress(event) => {
                    let layout = Layout::now(&self.x).ok_or("no keyboard")?;
                    let name = layout.name_of(event.detail.into());
                    match name.as_str() {
                        "left" => got.push(Got::Left),
                        "shift" => {}
                        name => {
                            let letter = name.chars().next().unwrap_or_default();
                            // The name of a key is small, whatever is typed with it.
                            got.push(Got::Letter(match u16::from(event.state) & 1 {
                                1 => letter.to_uppercase().next().unwrap_or(letter),
                                _ => letter,
                            }));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(got)
    }
}

fn on_display(display: &Display) -> Result<(), String> {
    let own = Own::show(display)?;
    let window = Window(own.window);
    if !open::raise(window) {
        return Err("the window manager did not bring the test's window to the front".into());
    }
    let place = desktop::inner(window).ok_or("the test's window is gone")?;
    let mut mouse = Mouse::default();
    let (mut wanted, mut steps) = (Vec::new(), Vec::new());
    for part in [[0.5, 0.5], [0.1, 0.1], [0.9, 0.9]] {
        let at: Point = [
            (place.x + place.w * part[0]).floor(),
            (place.y + place.h * part[1]).floor(),
        ];
        let (button, click) = (Button::Left, 1);
        steps.extend([
            Step::Move(at),
            Step::ButtonDown { button, at, click },
            Step::ButtonUp { button, at, click },
        ]);
        wanted.push(Got::Click(at.map(|part| part as i16)));
    }
    let Rect { x, y, w, h } = place;
    let at = [x + w / 2.0, y + h / 2.0];
    steps.push(Step::Scroll { at, dx: 0, dy: 2 });
    wanted.extend([Got::Wheel(5), Got::Wheel(5)]);
    let left = Keyboard.keys("left")?.remove(0);
    steps.extend([Step::KeyDown(left.clone()), Step::KeyUp(left)]);
    wanted.push(Got::Left);
    steps.push(Step::Text(TEXT.into()));
    wanted.extend(TEXT.chars().map(Got::Letter));
    for step in &steps {
        mouse.post(step)?;
        std::thread::sleep(Duration::from_millis(20));
    }
    let came = own.got()?;
    match came == wanted {
        true => Ok(()),
        false => Err(format!(
            "display {}: the window was sent {came:?}, and not {wanted:?}",
            display.id
        )),
    }
}

fn posted() -> Result<String, String> {
    let persons = Arc::new(Mutex::new(0));
    let counts = persons.clone();
    let watch = Watch::start(
        Box::new(move |_| *counts.lock().expect("no holder panics") += 1),
        Box::new(|_| {}),
    )?;
    let (pointer, front) = (desktop::pointer(), Window::front());
    let all = displays::all();
    let found: Result<Vec<()>, String> = all.iter().map(on_display).collect();
    let _ = Mouse::default().post(&Step::Move(pointer));
    if let Some(front) = front {
        front.activate();
    }
    std::thread::sleep(Duration::from_millis(100));
    drop(watch);
    found?;
    match *persons.lock().expect("no holder panics") {
        0 => Ok(format!(
            "on {} displays every click came to its pixel, and none of it was taken for the user's",
            all.len()
        )),
        count => Err(format!(
            "{count} events were taken for the user's: either the mouse or the keyboard was used, \
             or this program's own are not told from them"
        )),
    }
}

fn heard() -> Result<String, String> {
    let counts: Arc<Mutex<BTreeMap<&'static str, usize>>> = Arc::default();
    let adds = counts.clone();
    let watch = Watch::start(
        Box::new(move |input| {
            let kind = match input {
                Input::Move { .. } => "moves",
                Input::Button { .. } => "buttons",
                Input::Wheel => "wheel",
                Input::Key { .. } => "keys",
                Input::Posted(_) => "of other programs",
            };
            let mut counts = adds.lock().expect("no holder panics");
            *counts.entry(kind).or_default() += 1;
        }),
        Box::new(|_| {}),
    )?;
    std::thread::sleep(Duration::from_secs(10));
    drop(watch);
    let counts = counts.lock().expect("no holder panics");
    let mut lacks = vec!["moves", "buttons", "wheel", "keys"];
    lacks.retain(|kind| !counts.contains_key(kind));
    match lacks.is_empty() {
        true => Ok(format!("{counts:?}")),
        false => Err(format!("{counts:?}; not seen: {lacks:?}")),
    }
}

/// The process that a policy runs in.
fn policy() -> Result<String, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let report = ra_core::policy_selftest(&program.with_file_name("ra-policy-engine"));
    match report["ok"] == true {
        true => Ok(report.to_string()),
        false => Err(report.to_string()),
    }
}
