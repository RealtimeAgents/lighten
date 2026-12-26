//! What the person does with the mouse and the keyboard, seen by low-level hooks: every event of
//! theirs in every program, before it reaches one, and none is held back. This program's own
//! events carry its mark and are left out.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use ra_core::broke;
use ra_shell::alone::Alone;
use ra_shell::here::{Heard, Unseen};
use ra_shell::person::{Down, Input, Raw};
use ra_words::{Wording, say};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLKHF_LOWER_IL_INJECTED, LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT,
    PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::desktop::Window;
use crate::input::{self, OWN};
use crate::keyboard;

pub struct Hooks {
    _alone: Alone,
    thread: u32,
    threads: Vec<JoinHandle<()>>,
}

impl Hooks {
    pub fn start(heard: Heard, unseen: Unseen) -> Result<Self, Wording> {
        // Those who are signed in at the same time have a desktop each.
        let mut session = 0;
        // SAFETY: it writes one number, of this very program.
        let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
        let alone = Alone::claim(&session.to_string())?;
        let (events, queue) = channel();
        let (ready, is_ready) = channel();
        let hooks = std::thread::spawn(broke::heard(move || watch(events, &ready)));
        let tells = std::thread::spawn(broke::heard(move || tell(&queue, &heard, &unseen)));
        let thread = is_ready.recv().expect("the thread says how it began")?;
        Ok(Self {
            _alone: alone,
            thread,
            threads: vec![hooks, tells],
        })
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: the thread has a queue since it said that it was ready.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        for thread in self.threads.drain(..) {
            // One that panicked has said so.
            let _ = thread.join();
        }
    }
}

struct Watch {
    events: Sender<Made>,
    /// The system's time of the last event that came by, this program's own too.
    last: u32,
}

/// An event, and whether another program made it.
type Made = (Raw, bool);

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

fn saw(at: u32, own: bool, posted: bool, raw: Option<Raw>) {
    WATCH.with_borrow_mut(|watch| {
        let Some(watch) = watch else { return };
        watch.last = at;
        if let Some(raw) = raw.filter(|_| !own) {
            // It fails only once nobody listens any more.
            let _ = watch.events.send((raw, posted));
        }
    });
}

unsafe extern "system" fn mouse(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code the system passes the event's structure, valid for this call.
        let event = unsafe { &*(about.0 as *const MSLLHOOKSTRUCT) };
        let raw = match what.0 as u32 {
            WM_MOUSEMOVE => Some(Raw::Move),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                Some(Raw::Button { down: true })
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
                Some(Raw::Button { down: false })
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Some(Raw::Wheel),
            _ => None,
        };
        let posted = event.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0;
        saw(event.time, event.dwExtraInfo == OWN, posted, raw);
    }
    // SAFETY: it hands on what came.
    unsafe { CallNextHookEx(None, code, what, about) }
}

unsafe extern "system" fn keys(code: i32, what: WPARAM, about: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: as above.
        let event = unsafe { &*(about.0 as *const KBDLLHOOKSTRUCT) };
        let raw = Raw::Key {
            code: event.vkCode as u16,
            down: [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&(what.0 as u32)),
        };
        let posted =
            event.flags.contains(LLKHF_INJECTED) || event.flags.contains(LLKHF_LOWER_IL_INJECTED);
        saw(event.time, event.dwExtraInfo == OWN, posted, Some(raw));
    }
    // SAFETY: it hands on what came.
    unsafe { CallNextHookEx(None, code, what, about) }
}

struct Set([HHOOK; 2]);

impl Set {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: both functions stay for as long as the program does.
        unsafe {
            let module = Some(GetModuleHandleW(None)?.into());
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0)?;
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), module, 0) {
                Ok(keys) => Ok(Self([mouse, keys])),
                Err(error) => {
                    let _ = UnhookWindowsHookEx(mouse);
                    Err(error)
                }
            }
        }
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        for hook in self.0 {
            // SAFETY: each was set, and is taken away once. The system may have taken it before.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }
}

/// Input of the person's that no hook saw for this long went unseen: the system takes a hook away
/// that was too slow, without a word, and shows none of what goes to an administrator's program.
const LATE_MS: u32 = 1_000;
const LOOK_MS: u32 = 1_000;
/// It is seen again once this many looks found nothing that was missed.
const QUIET_LOOKS: u32 = 3;

fn watch(events: Sender<Made>, ready: &Sender<Result<u32, Wording>>) {
    let set = match Set::new() {
        Ok(set) => set,
        Err(error) => {
            let why = say!("input.not_watched", why = error.message());
            let _ = ready.send(Err(why));
            return;
        }
    };
    let mut set = Some(set);
    let tells = events.clone();
    let last = last_input();
    WATCH.set(Some(Watch { events, last }));
    let mut looks = None::<u32>;
    // SAFETY: the timer and the messages are this thread's own; the first call that asks for a
    // message makes its queue, and the one below is made before the thread is said to be ready.
    unsafe {
        SetTimer(None, 0, LOOK_MS, None);
        let _ = ready.send(Ok(GetCurrentThreadId()));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message != WM_TIMER {
                continue;
            }
            let last = last_input();
            let missed = WATCH.with_borrow_mut(|watch| {
                let watch = watch.as_mut().expect("it was set above");
                let late = last.wrapping_sub(watch.last) as i32;
                let missed = late > LATE_MS as i32;
                if missed {
                    watch.last = last;
                }
                missed
            });
            if missed {
                set = None;
                set = Set::new().ok().or(set);
                if looks.replace(0).is_none() {
                    let _ = tells.send((Raw::Unseen(true), false));
                }
            } else if let Some(quiet) = looks {
                looks = Some(quiet + 1);
                if quiet + 1 == QUIET_LOOKS && set.is_some() {
                    looks = None;
                    let _ = tells.send((Raw::Unseen(false), false));
                }
            }
        }
    }
    drop(set);
    WATCH.set(None);
}

fn last_input() -> u32 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure says its size.
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

/// How long ago the mouse or the keyboard was last used.
pub fn idle() -> std::time::Duration {
    // SAFETY: it takes nothing.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    std::time::Duration::from_millis(now.wrapping_sub(last_input()).into())
}

fn tell(events: &Receiver<Made>, heard: &Heard, unseen: &Unseen) {
    let mut person = Down::default();
    for (raw, posted) in events {
        if let Raw::Unseen(is) = raw {
            unseen(
                is.then(|| match Window::front().is_some_and(input::outranks) {
                    true => say!("input.administrator"),
                    false => say!("input.unseen_a_while"),
                }),
            );
            continue;
        }
        // SAFETY: it reads one key's state.
        let is_down = |code: u16| unsafe { GetAsyncKeyState(code.into()) } < 0;
        if let Some(input) = person.after(raw, is_down, keyboard::name_of) {
            heard(match posted {
                true => Input::Posted(Box::new(input)),
                false => input,
            });
        }
    }
}
