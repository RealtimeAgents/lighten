//! What the person does with the mouse and the keyboard, as XInput 2 tells of it before it goes to
//! any window: every event, whoever has the keyboard, and none is held back. What a program posted
//! comes from the server's own test devices; this program's own are known ([`super::input`]) and
//! left out, another's are the person's: they may sit at another computer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use ra_core::broke;
use ra_shell::alone::Alone;
use ra_shell::here::{Heard, Unseen};
use ra_shell::person::{Down, Input, Raw};
use ra_words::{Wording, say};
use x11rb::connection::Connection;
use x11rb::protocol::Event as News;
use x11rb::protocol::screensaver::ConnectionExt as _;
use x11rb::protocol::xinput::{
    ConnectionExt as _, Device, EventMask, RawButtonPressEvent, XIDeviceInfo, XIEventMask,
};
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, KeyButMask, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::capture::poll;
use super::input::{Event, is_own};
use super::keyboard::Layout;
use super::{connect, desktop, said, server};

/// Hears the person until it is dropped.
pub struct Watch {
    _alone: Alone,
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(heard: Heard, unseen: Unseen) -> Result<Self, Wording> {
        let alone = Alone::claim(&std::env::var("DISPLAY").unwrap_or_default())?;
        let listener = Listener::new()?;
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        let listens = move || listener.run(&ends, &heard, &unseen);
        let thread = std::thread::spawn(broke::heard(listens));
        Ok(Self {
            _alone: alone,
            over,
            thread: Some(thread),
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            // One that panicked has said so.
            let _ = thread.join();
        }
    }
}

/// Whoever owns this selection acts on this screen: the server knows one owner, and none any more
/// once its program is gone, however it went. So window managers and tools that draw windows together
/// keep to one of a kind (ICCCM, "manager selections").
const ACTS: &[u8] = b"_REALTIME_AGENT_ACTS";

/// Takes the right to act on the screen: two sessions at one mouse would fight over it, and one
/// key would answer the questions of both.
fn take(connection: &RustConnection, root: u32) -> Result<u32, Wording> {
    let acts = connection.intern_atom(false, ACTS).map_err(said)?;
    let acts = acts.reply().map_err(said)?.atom;
    let window = connection.generate_id().map_err(said)?;
    let about = CreateWindowAux::new();
    connection
        .create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &about,
        )
        .map_err(said)?;
    // Nobody else comes between the question and the answer to it.
    connection.grab_server().map_err(said)?;
    let owner = connection.get_selection_owner(acts).map_err(said)?.reply();
    let is_free = owner.as_ref().is_ok_and(|got| got.owner == x11rb::NONE);
    if is_free {
        let _ = connection.set_selection_owner(window, acts, x11rb::CURRENT_TIME);
    }
    connection.ungrab_server().map_err(said)?;
    connection.sync().map_err(said)?;
    match is_free {
        true => Ok(acts),
        false => Err(say!("input.other_acts_screen")),
    }
}

struct Listener {
    connection: RustConnection,
    /// What is owned while this one listens.
    acts: u32,
    /// The devices through which programs post.
    posting: Vec<u16>,
}

/// How soon the thread notices that it is to end.
const TICK: Duration = Duration::from_millis(200);

impl Listener {
    fn new() -> Result<Self, Wording> {
        let (connection, screen) = connect()?;
        let root = connection.setup().roots[screen].root;
        let acts = take(&connection, root)?;
        let version = connection.xinput_xi_query_version(2, 2).map_err(said)?;
        version.reply().map_err(said)?;
        let all = connection
            .xinput_xi_query_device(Device::ALL)
            .map_err(said)?;
        let all = all.reply().map_err(said)?.infos;
        let posts = |device: &&XIDeviceInfo| {
            let name = String::from_utf8_lossy(&device.name);
            name.contains("XTEST")
        };
        let posting = all
            .iter()
            .filter(posts)
            .map(|device| device.deviceid)
            .collect();
        let events = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_KEY_RELEASE
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE
            | XIEventMask::RAW_MOTION;
        let mask = EventMask {
            deviceid: Device::ALL_MASTER.into(),
            mask: vec![events],
        };
        let asked = connection.xinput_xi_select_events(root, &[mask]);
        asked.map_err(said)?.check().map_err(said)?;
        Ok(Self {
            connection,
            acts,
            posting,
        })
    }

    fn run(&self, over: &AtomicBool, heard: &Heard, unseen: &Unseen) {
        self.listen(over, heard, unseen);
        // The next session of this program begins right after: it finds the screen free.
        let none = x11rb::NONE;
        let _ = self
            .connection
            .set_selection_owner(none, self.acts, x11rb::CURRENT_TIME);
        let _ = self.connection.sync();
    }

    fn listen(&self, over: &AtomicBool, heard: &Heard, unseen: &Unseen) {
        let mut person = Down::default();
        // While a window manager holds a click back, to raise the window first, the server may not
        // tell of the button's coming up. A move then would be taken for a drag.
        let buttons = KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3;
        let mut pressed = 0;
        while !over.load(Ordering::Acquire) {
            match self.connection.poll_for_event() {
                Ok(Some(event)) => {
                    let raw = self.raw(&event);
                    match raw.map(|(raw, _)| raw) {
                        Some(Raw::Button { down: true }) => pressed += 1,
                        Some(Raw::Button { down: false }) => pressed -= 1,
                        Some(Raw::Move) if pressed > 0 && !desktop::holds(buttons) => {
                            for _ in 0..std::mem::take(&mut pressed) {
                                let up = Raw::Button { down: false };
                                person.after(up, |code| self.is_down(code), name_of);
                            }
                        }
                        _ => {}
                    }
                    let input = raw.and_then(|(raw, posted)| {
                        let input = person.after(raw, |code| self.is_down(code), name_of)?;
                        Some(if posted {
                            Input::Posted(Box::new(input))
                        } else {
                            input
                        })
                    });
                    if let Some(input) = input {
                        heard(input);
                    }
                }
                Ok(None) => poll(&self.connection, TICK),
                Err(error) => {
                    let why = format!("the X server does not answer any more: {error}");
                    unseen(Some(why.into()));
                    return;
                }
            }
        }
    }

    /// What happened, and whether another program made it; none for what is this one's own.
    fn raw(&self, event: &News) -> Option<(Raw, bool)> {
        let button = |event: &RawButtonPressEvent, down| {
            // The wheel is four more buttons, 4 to 7, each turned one step by a press.
            let number = event.detail as u8;
            let raw = match (number, down) {
                (4..=7, true) => Some(Raw::Wheel),
                (4..=7, false) => None,
                _ => Some(Raw::Button { down }),
            };
            (event.sourceid, Event::Button { number, down }, raw)
        };
        let (from, event, raw) = match event {
            News::XinputRawMotion(event) => (event.sourceid, Event::Move, Some(Raw::Move)),
            News::XinputRawButtonPress(event) => button(event, true),
            News::XinputRawButtonRelease(event) => button(event, false),
            News::XinputRawKeyPress(event) => key(event.sourceid, event.detail, true),
            News::XinputRawKeyRelease(event) => key(event.sourceid, event.detail, false),
            _ => return None,
        };
        let posted = self.posting.contains(&from);
        let own = posted && is_own(event);
        raw.filter(|_| !own).map(|raw| (raw, posted))
    }

    fn is_down(&self, code: u16) -> bool {
        let keys = self.connection.query_keymap().ok();
        let keys = keys.and_then(|asked| asked.reply().ok());
        let byte = usize::from(code / 8);
        // Where the server does not say, a key is as it was heard of.
        keys.and_then(|keys| keys.keys.get(byte).copied())
            .is_none_or(|bits| bits & (1 << (code % 8)) != 0)
    }
}

fn key(from: u16, code: u32, down: bool) -> (u16, Event, Option<Raw>) {
    // The server has no key past 255.
    let code = code as u8;
    let raw = Raw::Key {
        code: code.into(),
        down,
    };
    (from, Event::Key { code, down }, Some(raw))
}

fn name_of(code: u16) -> String {
    let layout = Layout::now(&server().connection);
    layout.map_or_else(|| format!("key {code}"), |layout| layout.name_of(code))
}

/// How long ago the mouse or the keyboard was last used.
pub fn idle() -> Duration {
    let x = server();
    let asked = x.connection.screensaver_query_info(x.root).ok();
    let known = asked.and_then(|asked| asked.reply().ok());
    known.map_or(Duration::MAX, |known| {
        Duration::from_millis(known.ms_since_user_input.into())
    })
}
