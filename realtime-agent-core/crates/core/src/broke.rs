//! A panic is a fault of this program's own, and costs no more than the session it was at work
//! for: the app that hosts the library stays. Every thread that does something for a session says
//! so ([`Faults::here`], [`heard`]), and what panics there is known to the session before anybody
//! gets at what it left half changed.

use std::cell::RefCell;
use std::fmt;
use std::panic::{AssertUnwindSafe, Location, PanicHookInfo, catch_unwind, set_hook, take_hook};
use std::sync::{Arc, Once, OnceLock};

use ra_words::{Wording, say};

/// What panicked and where, for the user and the records: with nothing in it of what the program
/// had in hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Broke {
    pub message: String,
    /// The crate, the file in it, the line and the column.
    pub place: String,
}

impl Broke {
    fn of(panic: &PanicHookInfo<'_>) -> Self {
        let payload = panic.payload();
        let message = match payload.downcast_ref::<&str>() {
            Some(written) => *written,
            // Put together from what the program had in hand, which follows a colon or is in quotes.
            None => {
                let text = payload.downcast_ref::<String>().map_or("", String::as_str);
                let ends = [": ", " \"", " '", "\n"].map(|sign| text.find(sign));
                &text[..ends.into_iter().flatten().min().unwrap_or(text.len())]
            }
        };
        Self {
            message: message.into(),
            place: panic.location().map(place).unwrap_or_default(),
        }
    }

    /// Why a session is over.
    pub fn words(&self) -> Wording {
        say!("end.broke", why = self.to_string())
    }
}

impl fmt::Display for Broke {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "{} ({})", self.message, self.place)
    }
}

/// `gate/src/check.rs:12:5`, without the folders of the computer the program was built on.
fn place(at: &Location<'_>) -> String {
    let file = at.file().replace('\\', "/");
    let folder = file.rfind("/src/").map_or("", |src| &file[..src]);
    let from = folder.rfind('/').map_or(0, |slash| slash + 1);
    format!("{}:{}:{}", &file[from..], at.line(), at.column())
}

/// What panicked of the work for one session: the first of it, which is the session's end.
#[derive(Debug, Clone, Default)]
pub struct Faults(Arc<OnceLock<Broke>>);

thread_local! {
    /// The session this thread works for.
    static HERE: RefCell<Option<Faults>> = const { RefCell::new(None) };
}

/// The thread works for a session until this is dropped, and then for whom it did before.
pub struct Here(Option<Faults>);

impl Drop for Here {
    fn drop(&mut self) {
        HERE.set(self.0.take());
    }
}

impl Faults {
    pub fn first(&self) -> Option<&Broke> {
        self.0.get()
    }

    /// This thread works for the session from now on.
    pub fn here(&self) -> Here {
        listen();
        Here(HERE.replace(Some(self.clone())))
    }

    /// Does `work` for the session; an error is what broke it. What `work` was changing is not to
    /// be used any more then.
    pub fn hears<T>(&self, work: impl FnOnce() -> T) -> Result<T, Broke> {
        let _here = self.here();
        catch_unwind(AssertUnwindSafe(work)).map_err(|_| self.first().cloned().unwrap_or_default())
    }
}

/// Does `work`, which is for no session.
pub fn caught<T>(work: impl FnOnce() -> T) -> Result<T, Broke> {
    Faults::default().hears(work)
}

/// `work` for another thread, which then works for the session this one works for.
pub fn heard<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let session = HERE.with_borrow(Option::clone);
    move || {
        let _here = session.map(|session| session.here());
        work()
    }
}

/// Hears every panic of the program, once it is asked to. Whoever heard them before still does: the
/// program's own standard errors get the whole of it.
fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = take_hook();
        set_hook(Box::new(move |panic| {
            HERE.with_borrow(|session| {
                if let Some(session) = session {
                    let _ = session.0.set(Broke::of(panic));
                }
            });
            before(panic);
        }));
    });
}
