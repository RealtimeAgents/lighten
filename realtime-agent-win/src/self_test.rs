//! `ra-desktop --self-test NAME`: what only a real desktop can show. Each test says first what
//! it does to the computer and for how long, and waits a moment in which Ctrl+C ends it. Nothing
//! of what is on the screen is kept or printed.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ra_desktop::web::beside;
use ra_protocol::{Button, Display, Point, Rect};
use ra_shell::executor::{Opener, Opening};
use ra_shell::person::Input;
use ra_shell::plan::{KeyMap, Step};
use ra_shell::poster::EventSink;
use ra_shell::reading::{Read, WindowReader};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LEFT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SetForegroundWindow, TranslateMessage, WHEEL_DELTA, WM_CHAR, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEWHEEL, WNDCLASSW, WS_CAPTION, WS_EX_TOPMOST, WS_VISIBLE,
};
use windows::core::w;

use crate::access::Reader;
use crate::app::{sound, trial};
use crate::desktop::{self, Window};
use crate::hooks::Hooks;
use crate::input::Mouse;
use crate::keyboard::Keyboard;
use crate::open::{self, Starter};
use crate::{capture, displays};

struct Test {
    name: &'static str,
    does: &'static str,
    seconds: u32,
    run: fn() -> Result<String, String>,
}

const TESTS: [Test; 10] = [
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
        name: "open",
        does: "opens Notepad by its name and leaves it open",
        seconds: 6,
        run: opened,
    },
    Test {
        name: "windows",
        does: "shows the app's card, its Stop button and the blue cursor on every display, and \
               then its text field; leave the mouse and the keyboard alone",
        seconds: 15,
        run: trial::windows,
    },
    Test {
        name: "keys",
        does: "takes the app's hot keys and waits for you to hold the talk key",
        seconds: 10,
        run: trial::hot_keys,
    },
    Test {
        name: "microphone",
        does: "opens the microphone, and says how loud it was; nothing of it is kept",
        seconds: 4,
        run: trial::microphone,
    },
    Test {
        name: "live-sound",
        does: "opens the microphone and the speakers as Live does, says a few sentences aloud \
               once or twice, and says how much of them the microphone still hears after the echo \
               is taken out; nothing of it is kept. Say nothing meanwhile, and leave the speakers \
               as loud as you have them",
        seconds: 45,
        run: sound::trial::run,
    },
    Test {
        name: "policy",
        does: "runs the program beside this one that a policy's code is in, ends it once and says \
               what Windows refuses it; it shows nothing",
        seconds: 5,
        run: policy,
    },
];

pub const NAMES: &str =
    "capture|controls|input|hooks|open|windows|keys|microphone|live-sound|policy";
const BEFORE: Duration = Duration::from_secs(5);

pub fn run(name: Option<&str>) -> ExitCode {
    let Some(test) = TESTS.iter().find(|test| Some(test.name) == name) else {
        eprintln!("ra-desktop --self-test {NAMES}");
        for Test {
            name,
            does,
            seconds,
            ..
        } in TESTS
        {
            eprintln!("  {name}: {does} (about {seconds} seconds)");
        }
        return ExitCode::from(2);
    };
    displays::aware();
    eprintln!(
        "In {} seconds this test {}. It takes about {} seconds. Ctrl+C stops it.",
        BEFORE.as_secs(),
        test.does,
        test.seconds
    );
    std::thread::sleep(BEFORE);
    match (test.run)() {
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
        let wanted = Rect {
            x: display.origin[0],
            y: display.origin[1],
            w: display.size[0],
            h: display.size[1],
        };
        if screen.place() != wanted {
            return Err(format!(
                "display {} is at {wanted:?} and its pictures at {:?}",
                display.id,
                screen.place()
            ));
        }
        let (mut count, mut oldest, mut black) = (0, Duration::ZERO, true);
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
            oldest = oldest.max(shot.age);
            let pixels = shot.picture.bgrx.as_chunks::<4>().0;
            let nothing = pixels.iter().all(|pixel| pixel[..3] == [0, 0, 0]);
            if nothing && count == 1 {
                return Err(format!(
                    "display {}: the first picture is black",
                    display.id
                ));
            }
            black &= nothing;
        }
        if count == 0 || black {
            return Err(format!(
                "display {}: {count} pictures, all black: {black}",
                display.id
            ));
        }
        lines.push(format!(
            "display {}: {count} pictures of {:?}, the oldest {} ms old",
            display.id,
            display.pixels,
            oldest.as_millis()
        ));
    }
    Ok(lines.join("\n"))
}

fn controls() -> Result<String, String> {
    let front = Window::front().ok_or("no window is in front")?;
    let mut what = Read::quick(front.pid(), front.0, Vec::new(), front.rect());
    what.time = Duration::from_secs(3);
    let begun = Instant::now();
    let table = Reader::new()
        .read(&what, &|| true)
        .map_err(|why| format!("the window was not read: {why:?}"))?;
    let took = begun.elapsed().as_millis();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for item in &table.items {
        *kinds.entry(format!("{:?}", item.role)).or_default() += 1;
    }
    let app = desktop::app_id(front.pid()).unwrap_or_default();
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
    Click([i32; 2]),
    Wheel(i32),
    Unit(u16),
    Left,
}

static GOT: Mutex<Option<Sender<Got>>> = Mutex::new(None);

unsafe extern "system" fn answers(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let got = match what {
        WM_LBUTTONDOWN => {
            let mut at = POINT {
                x: i32::from(l.0 as i16),
                y: i32::from((l.0 >> 16) as i16),
            };
            // SAFETY: it moves one point.
            let _ = unsafe { ClientToScreen(window, &mut at) };
            Some(Got::Click([at.x, at.y]))
        }
        WM_MOUSEWHEEL => Some(Got::Wheel(i32::from((w.0 >> 16) as i16))),
        WM_CHAR => Some(Got::Unit(w.0 as u16)),
        WM_KEYDOWN if w.0 == usize::from(VK_LEFT.0) => Some(Got::Left),
        _ => None,
    };
    if let (Some(got), Some(to)) = (got, GOT.lock().expect("no holder panics").as_ref()) {
        let _ = to.send(got);
    }
    // SAFETY: these are the arguments the system called with.
    unsafe { DefWindowProcW(window, what, w, l) }
}

/// Hands the window's messages out for a moment.
fn pump() {
    let end = Instant::now() + Duration::from_millis(150);
    while Instant::now() < end {
        let mut message = MSG::default();
        // SAFETY: the messages are those of this thread's own window.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

const TEXT: &str = "Aé中😀";

fn on_display(display: &Display, got: &Receiver<Got>) -> Result<(), String> {
    let [w, h] = [400, 300];
    let middle = [0, 1].map(|axis| (display.origin[axis] + display.size[axis] / 2.0) as i32);
    let [x, y] = [middle[0] - w / 2, middle[1] - h / 2];
    let (class, name) = (w!("ra-self-test"), w!("Lighten's own test"));
    let style = WS_CAPTION | WS_VISIBLE;
    // SAFETY: the class was registered by the caller; the window is this thread's own.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            name,
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            None,
            None,
        )
    };
    let window = window.map_err(|error| format!("no window was made: {}", error.message()))?;
    open::raise(window.into());
    pump();
    let found = in_window(window.into(), display, got);
    // SAFETY: it is this thread's own, and is closed once.
    let _ = unsafe { DestroyWindow(window) };
    pump();
    found
}

fn in_window(window: Window, display: &Display, got: &Receiver<Got>) -> Result<(), String> {
    if Window::front() != Some(window) {
        return Err("Windows did not bring the test's window to the front".into());
    }
    let place = window.rect();
    let mut mouse = Mouse::default();
    let mut wanted = Vec::new();
    let mut steps = Vec::new();
    // The middle and near two corners, below the title bar.
    for part in [[0.5, 0.5], [0.1, 0.4], [0.9, 0.9]] {
        let at: Point = [
            (place.x + place.w * part[0]).floor(),
            (place.y + place.h * part[1]).floor(),
        ];
        let button = Button::Left;
        steps.extend([
            Step::Move(at),
            Step::ButtonDown {
                button,
                at,
                click: 1,
            },
            Step::ButtonUp {
                button,
                at,
                click: 1,
            },
        ]);
        wanted.push(Got::Click(at.map(|part| part as i32)));
    }
    let at = ra_shell::place::middle(&place);
    steps.push(Step::Scroll { at, dx: 0, dy: 2 });
    wanted.push(Got::Wheel(-2 * WHEEL_DELTA as i32));
    let left = Keyboard.keys("left")?.remove(0);
    steps.extend([Step::KeyDown(left.clone()), Step::KeyUp(left)]);
    wanted.push(Got::Left);
    steps.push(Step::Text(TEXT.into()));
    wanted.extend(TEXT.encode_utf16().map(Got::Unit));
    for step in &steps {
        mouse.post(step)?;
        pump();
    }
    let came: Vec<Got> = got.try_iter().collect();
    match came == wanted {
        true => Ok(()),
        false => Err(format!(
            "display {}: the window was sent {came:?}, and not {wanted:?}",
            display.id
        )),
    }
}

fn posted() -> Result<String, String> {
    // SAFETY: the class names a function of this program's.
    unsafe {
        let module = GetModuleHandleW(None).map_err(|error| error.message())?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(answers),
            hInstance: module.into(),
            lpszClassName: w!("ra-self-test"),
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        });
    }
    let persons = Arc::new(Mutex::new(0));
    let counts = persons.clone();
    let hooks = Hooks::start(
        Box::new(move |_| *counts.lock().expect("no holder panics") += 1),
        Box::new(|_| {}),
    )?;
    let (to, got) = channel();
    *GOT.lock().expect("no holder panics") = Some(to);
    let (pointer, front) = (desktop::pointer(), Window::front());
    let all = displays::all();
    let found: Result<Vec<()>, String> = all
        .iter()
        .map(|display| on_display(display, &got))
        .collect();
    let _ = Mouse::default().post(&Step::Move(pointer));
    if let Some(front) = front {
        // SAFETY: a window that is gone is not found.
        let _ = unsafe { SetForegroundWindow(front.handle()) };
    }
    drop(hooks);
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

type Counts = Mutex<BTreeMap<&'static str, usize>>;

fn count(counts: &Counts, kind: &'static str) {
    let mut counts = counts.lock().expect("no holder panics");
    *counts.entry(kind).or_default() += 1;
}

fn heard() -> Result<String, String> {
    let counts: Arc<Counts> = Arc::default();
    let (adds, tells) = (counts.clone(), counts.clone());
    let hooks = Hooks::start(
        Box::new(move |input| {
            let kind = match input {
                Input::Move { .. } => "moves",
                Input::Button { .. } => "buttons",
                Input::Wheel => "wheel",
                Input::Key { .. } => "keys",
                Input::Posted(_) => "of other programs",
            };
            count(&adds, kind);
        }),
        Box::new(move |why| {
            if why.is_some() {
                count(&tells, "unseen");
            }
        }),
    )?;
    std::thread::sleep(Duration::from_secs(10));
    drop(hooks);
    let counts = counts.lock().expect("no holder panics");
    let lacks: Vec<&str> = ["moves", "buttons", "wheel", "keys"]
        .into_iter()
        .filter(|kind| !counts.contains_key(kind))
        .collect();
    match lacks.is_empty() && !counts.contains_key("unseen") {
        true => Ok(format!("{counts:?}")),
        false => Err(format!("{counts:?}; not seen: {lacks:?}")),
    }
}

fn opened() -> Result<String, String> {
    let begun = Instant::now();
    let app = Starter.open(&Opening {
        target: "Notepad",
        within: None,
        prefer: &[],
        window: None,
    })?;
    let took = begun.elapsed().as_millis();
    let front = Window::front().and_then(|front| desktop::app_id(front.pid()));
    match app.is_some() && app == front {
        true => Ok(format!("it was in front after {took} ms")),
        false => Err(format!(
            "{app:?} was opened and {front:?} is in front after {took} ms"
        )),
    }
}

/// The process that a policy runs in.
fn policy() -> Result<String, String> {
    let report = ra_core::policy_selftest(&beside("ra-policy-engine.exe")?);
    match report["ok"] == true {
        true => Ok(report.to_string()),
        false => Err(report.to_string()),
    }
}
