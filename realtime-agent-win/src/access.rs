//! The controls of other programs, through UI Automation: read for a frame ([`Reader`]), looked at
//! before an action ([`Eyes`]) and used without input events ([`Hands`]).

mod eyes;
mod hands;
mod reader;
mod roles;

use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationElementArray,
    IUIAutomationTreeWalker, TreeScope, TreeScope_Children, TreeScope_Element,
};
use windows::core::{Interface, Result};

pub use eyes::Eyes;
pub use hands::Hands;
pub use reader::Reader;
pub use roles::{Facts, Role, role, surface};

/// One request to a program waits this long for its answer.
const ANSWER_MS: u32 = 300;
/// What the system finds at a point is a control, or in one: at most so many levels up.
const LEVELS: usize = 6;

/// UI Automation, on the thread that asked for it.
struct Access {
    automation: IUIAutomation,
    controls: IUIAutomationCondition,
    walker: IUIAutomationTreeWalker,
    /// What is read of an object in one request; with its children in the second.
    alone: IUIAutomationCacheRequest,
    family: IUIAutomationCacheRequest,
}

/// The first requests of a process are made one after the other: made on several threads at once, as
/// a session's parts begin, all but one of them fail (Windows 11, 26300).
static FIRST: Mutex<()> = Mutex::new(());

impl Access {
    fn new() -> Result<Self> {
        let _first = FIRST.lock().expect("no holder panics");
        // SAFETY: a thread that has COM already keeps it as it is; the thread lives as long as
        // what is made here. The requests are finished before they are used.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let limits: IUIAutomation2 = automation.cast()?;
            limits.SetConnectionTimeout(ANSWER_MS)?;
            limits.SetTransactionTimeout(ANSWER_MS)?;
            // Giving a field the keyboard is asked for by its own name, never a side effect.
            limits.SetAutoSetFocus(false)?;
            let alone = automation.CreateCacheRequest()?;
            for property in Facts::PROPERTIES {
                alone.AddProperty(property)?;
            }
            let family = alone.Clone()?;
            family.SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
            Ok(Self {
                controls: automation.ControlViewCondition()?,
                walker: automation.ControlViewWalker()?,
                automation,
                alone,
                family,
            })
        }
    }

    /// What is at a place, and then what that is in, each with what is read of it.
    fn at(&self, point: ra_protocol::Point) -> impl Iterator<Item = (IUIAutomationElement, Facts)> {
        let at = POINT {
            x: point[0].floor() as i32,
            y: point[1].floor() as i32,
        };
        // SAFETY: these are requests that give an object or an error.
        let deepest = unsafe { self.automation.ElementFromPointBuildCache(at, &self.alone) }.ok();
        std::iter::successors(deepest, |one| unsafe {
            self.walker
                .GetParentElementBuildCache(one, &self.alone)
                .ok()
        })
        .take(LEVELS + 1)
        .map(|one| {
            let facts = Facts::of(&one);
            (one, facts)
        })
    }

    /// The control that is a window of its own.
    fn of(&self, window: HWND) -> Option<Facts> {
        // SAFETY: as above.
        let one = unsafe {
            self.automation
                .ElementFromHandleBuildCache(window, &self.alone)
        };
        one.ok().map(|one| Facts::of(&one))
    }

    fn focused(&self) -> Option<(IUIAutomationElement, Facts)> {
        // SAFETY: as above.
        let one = unsafe { self.automation.GetFocusedElementBuildCache(&self.alone) }.ok()?;
        let facts = Facts::of(&one);
        Some((one, facts))
    }
}

fn each(all: &IUIAutomationElementArray) -> impl Iterator<Item = IUIAutomationElement> {
    // SAFETY: the numbers are those the array says it has.
    let count = unsafe { all.Length() }.unwrap_or(0);
    (0..count).filter_map(|n| unsafe { all.GetElement(n) }.ok())
}
