//! Actions done on the control itself, without the pointer.

use std::time::Duration;

use ra_protocol::{Element, ElementRole, Point, Rect};
use ra_shell::controls::{Call, Controls, Miss, Value};
use ra_shell::elements::{Table, in_sight, near};
use ra_shell::reading::Read;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Expanded, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationScrollItemPattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTextPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ToggleState_Off, ToggleState_On, UIA_E_TIMEOUT, UIA_ExpandCollapsePatternId,
    UIA_InvokePatternId, UIA_ScrollItemPatternId, UIA_SelectionItemPatternId, UIA_TextPatternId,
    UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::core::Result;

use super::{Access, role};
use crate::desktop::Window;
use crate::displays;

/// Made and used on the executor's thread.
pub struct Hands(Option<Access>);

impl Hands {
    pub fn new() -> Self {
        Self(Access::new().ok())
    }
}

impl Default for Hands {
    fn default() -> Self {
        Self::new()
    }
}

/// As much of a field's text as is read back.
const TEXT: i32 = 100_000;

/// The text a control holds, where it says so.
pub(super) fn text(one: &IUIAutomationElement) -> Option<String> {
    // SAFETY: as below.
    unsafe {
        if let Ok(value) = one.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        {
            return Some(String::from_utf16_lossy(&value.CurrentValue().ok()?));
        }
        let text = one.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId);
        let all = text.ok()?.DocumentRange().ok()?.GetText(TEXT).ok()?;
        Some(String::from_utf16_lossy(&all))
    }
}

fn call(done: Result<()>) -> Call {
    match done {
        Ok(()) => Call::Done,
        Err(error) if error.code().0 as u32 == UIA_E_TIMEOUT => Call::NoAnswer,
        Err(error) => Call::Refused(error.message()),
    }
}

// SAFETY of the calls below: each is one request to the control's program, which gives an answer
// or an error; a control that is gone gives an error.
impl Controls for Hands {
    type One = IUIAutomationElement;

    fn find(
        &self,
        listed: &Element,
        pid: i64,
        point: Point,
    ) -> std::result::Result<Self::One, Miss> {
        let access = self.0.as_ref().ok_or(Miss::NoAnswer)?;
        // A page inside an app may belong to another program than the window it is in.
        if Window::at(point).next().map(Window::pid) != Some(pid) {
            return Err(Miss::Other("another window is over it now".into()));
        }
        let mut there = false;
        for (one, facts) in access.at(point) {
            there = true;
            let same = facts.rect.is_some_and(|rect| near(&rect, &listed.rect));
            if role(&facts) == Some(listed.role) && same {
                return Ok(one);
            }
        }
        Err(match there {
            true => Miss::Other("another control is at the point now".into()),
            false => Miss::NoAnswer,
        })
    }

    fn value(&self, one: &Self::One) -> Option<Value> {
        unsafe {
            if let Ok(toggle) =
                one.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                return Some(match toggle.CurrentToggleState().ok()? {
                    ToggleState_On => Value::On(true),
                    ToggleState_Off => Value::On(false),
                    _ => Value::Mixed,
                });
            }
            if let Ok(item) = one.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            ) {
                return Some(Value::On(item.CurrentIsSelected().ok()?.as_bool()));
            }
            if let Some(text) = text(one) {
                return Some(Value::Text(text));
            }
            let expands = one
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .ok()?;
            let state = expands.CurrentExpandCollapseState().ok()?;
            Some(Value::On(state == ExpandCollapseState_Expanded))
        }
    }

    fn press(&self, one: &Self::One) -> Call {
        unsafe {
            // A radio button and a tab are chosen, a box is switched, and the rest is invoked;
            // what offers two of these does with the first what a click does.
            if let Ok(item) = one.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            ) {
                return call(item.Select());
            }
            if let Ok(toggle) =
                one.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                return call(toggle.Toggle());
            }
            if let Ok(button) =
                one.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            {
                return call(button.Invoke());
            }
            if let Ok(menu) = one.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                let is_open = menu.CurrentExpandCollapseState() == Ok(ExpandCollapseState_Expanded);
                return call(match is_open {
                    true => menu.Collapse(),
                    false => menu.Expand(),
                });
            }
        }
        Call::Refused("it offers no way to be pressed".into())
    }

    fn focus(&self, one: &Self::One) -> Call {
        call(unsafe { one.SetFocus() })
    }

    fn has_keyboard(&self, one: &Self::One) -> bool {
        unsafe { one.CurrentHasKeyboardFocus() }.is_ok_and(|has| has.as_bool())
    }

    fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
        table: &Table,
        visible: &Rect,
    ) -> std::result::Result<Self::One, Miss> {
        let access = self.0.as_ref().ok_or(Miss::NoAnswer)?;
        let mut what = Read::quick(table.pid, table.window, Vec::new(), *visible);
        (what.time, what.nodes) = (Duration::from_millis(800), 20_000);
        (what.controls, what.out_of_sight) = (20_000, true);
        let (table, live) = access.walk(&what, &|| true).map_err(|_| Miss::NoAnswer)?;
        let index = table.out_of_sight(role, name, place).map_err(Miss::Other)?;
        Ok(live[index].clone())
    }

    fn in_sight(&self, one: &Self::One, visible: &Rect) -> bool {
        let rect = unsafe { one.CurrentBoundingRectangle() };
        let hidden = unsafe { one.CurrentIsOffscreen() }.is_ok_and(|is| is.as_bool());
        !hidden && rect.is_ok_and(|rect| in_sight(&displays::rect(&rect), &[*visible]))
    }

    fn scroll_into_view(&self, one: &Self::One) -> Call {
        let item = unsafe {
            one.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
        };
        match item {
            Ok(item) => call(unsafe { item.ScrollIntoView() }),
            Err(_) => Call::Refused("it offers no way to be scrolled to".into()),
        }
    }
}
