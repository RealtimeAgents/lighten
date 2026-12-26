//! The controls of other programs, through AT-SPI, the bus on which programs tell what is in their
//! windows: read for a frame ([`Reader`]), looked at before an action ([`Eyes`]) and used without
//! input events ([`Hands`]).

mod eyes;
mod hands;
mod reader;
mod roles;
mod walk;

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use atspi::connection::set_session_accessibility;
use atspi::zbus::zvariant::{DynamicType, OwnedValue, Type};
use atspi::{AccessibilityConnection, ObjectRefOwned};
use futures_util::future::join_all;
use serde::de::DeserializeOwned;
use tokio::runtime::{Builder, Runtime};

pub use eyes::Eyes;
pub use hands::Hands;
pub use reader::Reader;
pub use roles::{Facts, Role, role, surface};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ACTION: &str = "org.a11y.atspi.Action";
const APPLICATION: &str = "org.a11y.atspi.Application";
const COMPONENT: &str = "org.a11y.atspi.Component";
const SELECTION: &str = "org.a11y.atspi.Selection";
const TEXT: &str = "org.a11y.atspi.Text";
const VALUE: &str = "org.a11y.atspi.Value";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// One request to a program waits this long for its answer.
const ANSWER: Duration = Duration::from_millis(300);

/// A program that is not on the bus, for it says nothing there or has only just started, is looked for
/// again after so long.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Tells programs that somebody reads their windows: some say nothing before that, and a few look
/// only as they start.
pub fn turn_on() {
    let runtime = Builder::new_current_thread().enable_all().build();
    let Ok(runtime) = runtime else { return };
    // Without the bus there is nobody to tell, and the frames go without controls.
    let _ = runtime.block_on(async {
        tokio::time::timeout(ANSWER * 3, set_session_accessibility(true)).await
    });
}

/// A program on the bus.
#[derive(Debug, Clone)]
struct Program {
    root: ObjectRefOwned,
    /// It gives places from its window's corner and not from the screen's, as GTK 4 does.
    from_window: bool,
}

/// The bus, on the thread that asked for it.
struct Access {
    runtime: Runtime,
    bus: AccessibilityConnection,
    /// The programs on it by their process.
    programs: RefCell<HashMap<i64, Program>>,
    /// Those that were not on it at a look.
    absent: RefCell<HashMap<i64, Instant>>,
    /// What had the keyboard at the last look, and the window it is in.
    focused: RefCell<Option<(u32, ObjectRefOwned)>>,
}

impl Access {
    /// None where the desktop has no such bus.
    fn new() -> Option<Self> {
        let runtime = Builder::new_current_thread().enable_all().build().ok()?;
        let bus = runtime.block_on(async {
            tokio::time::timeout(ANSWER * 3, AccessibilityConnection::new()).await
        });
        Some(Self {
            bus: bus.ok()?.ok()?,
            runtime,
            programs: RefCell::default(),
            absent: RefCell::default(),
            focused: RefCell::default(),
        })
    }

    /// One request to an object; none when it does not answer it, or not as it should.
    async fn ask<B, A>(
        &self,
        one: &ObjectRefOwned,
        interface: &str,
        method: &str,
        body: &B,
    ) -> Option<A>
    where
        B: serde::Serialize + DynamicType,
        A: DeserializeOwned + Type,
    {
        let bus = self.bus.connection();
        let name = one.name_as_str()?;
        let asked = bus.call_method(Some(name), one.path_as_str(), Some(interface), method, body);
        asked.await.ok()?.body().deserialize().ok()
    }

    async fn property(
        &self,
        one: &ObjectRefOwned,
        interface: &str,
        name: &str,
    ) -> Option<OwnedValue> {
        self.ask(one, PROPERTIES, "Get", &(interface, name)).await
    }

    async fn text_of(&self, one: &ObjectRefOwned, interface: &str, name: &str) -> String {
        let value = self.property(one, interface, name).await;
        value
            .and_then(|value| String::try_from(value).ok())
            .unwrap_or_default()
    }

    async fn children(&self, one: &ObjectRefOwned) -> Vec<ObjectRefOwned> {
        let all: Option<Vec<ObjectRefOwned>> = self.ask(one, ACCESSIBLE, "GetChildren", &()).await;
        let all = all.unwrap_or_default().into_iter();
        all.filter(|one| !one.is_null()).collect()
    }

    /// The program of a process, where it is on the bus.
    async fn program(&self, pid: i64) -> Option<Program> {
        if let Some(known) = self.programs.borrow().get(&pid) {
            return Some(known.clone());
        }
        let absent = self.absent.borrow().get(&pid).copied();
        if absent.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
            return None;
        }
        let registry = self.bus.root_accessible_on_registry().await.ok()?;
        let all = registry.get_children().await.ok()?;
        let bus = self.bus.connection();
        let known = join_all(all.into_iter().map(|root| async move {
            let name = root.name_as_str()?;
            let of = bus.call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetConnectionUnixProcessID",
                &name,
            );
            let of: u32 = of.await.ok()?.body().deserialize().ok()?;
            let toolkit = self.text_of(&root, APPLICATION, "ToolkitName").await;
            let version = self.text_of(&root, APPLICATION, "Version").await;
            let from_window = toolkit.eq_ignore_ascii_case("gtk") && version.starts_with("4.");
            Some((i64::from(of), Program { root, from_window }))
        }));
        let known: HashMap<_, _> = known.await.into_iter().flatten().collect();
        let found = known.get(&pid).cloned();
        *self.programs.borrow_mut() = known;
        if found.is_none() {
            self.absent.borrow_mut().insert(pid, Instant::now());
        }
        found
    }

    /// Runs what asks, for so long at most.
    fn within<T>(&self, wait: Duration, asks: impl Future<Output = T>) -> Option<T> {
        self.runtime
            .block_on(async { tokio::time::timeout(wait, asks).await.ok() })
    }
}
