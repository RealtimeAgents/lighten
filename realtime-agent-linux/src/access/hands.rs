//! Actions done on the control itself, without the pointer.

use std::time::Duration;

use atspi::{ObjectRefOwned, ScrollType, State};
use ra_protocol::{Element, ElementRole, Point, Rect};
use ra_shell::controls::{Call, Controls, Miss, Value};
use ra_shell::elements::{Table, in_sight, near};
use ra_shell::reading::Read;

use super::roles::Facts;
use super::{ACTION, ANSWER, Access, COMPONENT, TEXT, role};
use crate::x11::desktop::{self, Seen};

/// Made and used on the executor's thread.
pub struct Hands(Option<Access>);

impl Hands {
    pub fn new() -> Self {
        Self(Access::new())
    }
}

impl Default for Hands {
    fn default() -> Self {
        Self::new()
    }
}

/// As much of a field's text as is read back.
const MOST: i32 = 100_000;

/// The text a control holds, where it says so.
pub(super) async fn text(access: &Access, one: &ObjectRefOwned) -> Option<String> {
    let count = access.property(one, TEXT, "CharacterCount").await?;
    let count = i32::try_from(count).ok()?;
    access
        .ask(one, TEXT, "GetText", &(0, count.min(MOST)))
        .await
}

/// A control with the window it is in, which says how its places are read.
#[derive(Clone)]
pub struct Live {
    one: ObjectRefOwned,
    window: Seen,
    role: ElementRole,
}

fn call(answered: Option<Option<bool>>) -> Call {
    match answered {
        Some(Some(true)) => Call::Done,
        Some(Some(false)) => Call::Refused("the app did nothing".into()),
        Some(None) => Call::Refused("it offers no such way".into()),
        None => Call::NoAnswer,
    }
}

impl Hands {
    fn facts(&self, live: &Live) -> Option<Facts> {
        let access = self.0.as_ref()?;
        let facts = access.within(ANSWER, async {
            let (_, shift) = access.window(&live.window).await?;
            Some(access.facts(&live.one, shift).await)
        });
        facts.flatten()
    }

    /// One request that does something.
    fn does<B>(&self, live: &Live, interface: &str, method: &str, body: &B) -> Call
    where
        B: serde::Serialize + atspi::zbus::zvariant::DynamicType,
    {
        let Some(access) = &self.0 else {
            return Call::NoAnswer;
        };
        call(access.within(ANSWER, access.ask(&live.one, interface, method, body)))
    }
}

impl Controls for Hands {
    type One = Live;

    fn find(&self, listed: &Element, pid: i64, point: Point) -> Result<Live, Miss> {
        let access = self.0.as_ref().ok_or(Miss::NoAnswer)?;
        let window = desktop::at(point).filter(|window| window.pid == pid);
        let window = window.ok_or(Miss::Other("another window is over it now".into()))?;
        let walked = access.at(&window, point, ANSWER);
        let mut there = false;
        for found in walked.outward() {
            there = true;
            let same = found
                .facts
                .rect
                .is_some_and(|rect| near(&rect, &listed.rect));
            if role(&found.facts) == Some(listed.role) && same {
                return Ok(Live {
                    one: found.one.clone(),
                    window,
                    role: listed.role,
                });
            }
        }
        Err(match there {
            true => Miss::Other("another control is at the point now".into()),
            false => Miss::NoAnswer,
        })
    }

    fn value(&self, live: &Live) -> Option<Value> {
        use ElementRole as R;
        let facts = self.facts(live)?;
        Some(match live.role {
            R::Checkbox | R::Switch if facts.has(State::Indeterminate) => Value::Mixed,
            R::Checkbox | R::Switch | R::RadioButton | R::Tab => {
                Value::On(facts.value(live.role).as_deref() == Some("on"))
            }
            _ => {
                let access = self.0.as_ref()?;
                Value::Text(access.within(ANSWER, text(access, &live.one)).flatten()?)
            }
        })
    }

    fn press(&self, live: &Live) -> Call {
        // The first of a control's actions is what a click on it does. A page of tabs has none:
        // what it is in chooses it, or the pointer does.
        self.does(live, ACTION, "DoAction", &0_i32)
    }

    fn focus(&self, live: &Live) -> Call {
        self.does(live, COMPONENT, "GrabFocus", &())
    }

    fn has_keyboard(&self, live: &Live) -> bool {
        let access = self.0.as_ref();
        let states = access.and_then(|access| access.within(ANSWER, access.states(&live.one)));
        states.is_some_and(|states| states.contains(State::Focused))
    }

    fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
        table: &Table,
        visible: &Rect,
    ) -> Result<Live, Miss> {
        let access = self.0.as_ref().ok_or(Miss::NoAnswer)?;
        let mut what = Read::quick(table.pid, table.window, Vec::new(), *visible);
        (what.time, what.nodes) = (Duration::from_millis(800), 20_000);
        (what.controls, what.out_of_sight) = (20_000, true);
        let (table, live) = access.read(&what, &|| true).ok_or(Miss::NoAnswer)?;
        let index = table.out_of_sight(role, name, place).map_err(Miss::Other)?;
        let window = desktop::all()
            .into_iter()
            .find(|one| one.window.0 == what.window);
        Ok(Live {
            one: live[index].clone(),
            window: window.ok_or(Miss::NoAnswer)?,
            role,
        })
    }

    fn in_sight(&self, live: &Live, visible: &Rect) -> bool {
        self.facts(live).is_some_and(|facts| {
            facts.has(State::Showing) && facts.rect.is_some_and(|rect| in_sight(&rect, &[*visible]))
        })
    }

    fn scroll_into_view(&self, live: &Live) -> Call {
        self.does(live, COMPONENT, "ScrollTo", &(ScrollType::Anywhere as u32))
    }
}
