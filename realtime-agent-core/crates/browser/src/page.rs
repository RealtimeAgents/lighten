//! A session of the core whose screen is a page of the browser's: the parts any desktop shell is
//! made of (`ra-shell`), with the page in the place of the system. So the teams, the limits, the
//! questions before an action and the records are the desktop's.

use std::sync::Arc;
use std::time::Duration;

use ra_core::BrowserConfig;
use ra_embed::{Embedded, Sink};
use ra_protocol::{
    AllowedApps, Display, Frontmost, Grant, Hello, Permissions, Platform, Point, Rect,
    Window as Shown,
};
use ra_settings::AppConfig;
use ra_shell::change::Picture;
use ra_shell::executor::System;
use ra_shell::frames::{Desk, Front, Parts, Screen, Shot, scaled};
use ra_shell::person::Person;
use ra_shell::privacy::PasswordManagers;
use ra_shell::reading::Reading;
use ra_shell::risk::Rules;
use ra_shell::session::{Face, Machine, Options, Session};
use ra_words::Wording;
use serde_json::{Value, json};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::chrome::Window;
use crate::hand::{Addresses, Hand};
use crate::keys::Keyboard;
use crate::read::Reader;
use crate::{APP, PID, bare};

/// The page is the one display there is.
const DISPLAY: u32 = 1;
/// So much of an address stands behind the page's title.
const ADDRESS: usize = 200;
/// How long the user has to answer a question of the session's own clock: whoever asks them for
/// it keeps the time.
const NEVER_MS: u32 = 24 * 60 * 60 * 1000;

const NO_CHANGE_MS: u32 = 1200;
const FRESH_MS: u32 = 5000;

fn place(size: [u32; 2]) -> Rect {
    let [w, h] = size.map(f64::from);
    Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    }
}

/// The page's pictures, as the browser draws them.
struct Eye {
    window: Arc<Window>,
    /// The page and the number of the picture taken last.
    last: Option<(u32, u64)>,
}

impl Screen for Eye {
    fn place(&self) -> Rect {
        place(self.window.size())
    }

    fn next(&mut self, wait: Duration) -> Result<Option<Shot>, Wording> {
        let last = self.last;
        // The one given out before is through by now: this is asked for one after the other.
        if let Some((page, nth)) = last
            && let Ok(tab) = self.window.tab()
            && tab.number == page
        {
            tab.is_sent(nth);
        }
        let newer = self.window.wait_for(wait, |tab| {
            let (nth, jpeg) = tab.shot().filter(|_| !self.window.is_acting())?;
            (last != Some((tab.number, nth))).then_some((tab.number, nth, jpeg))
        });
        let newer = newer.map_err(|fault| fault.to_string())?;
        let Some((page, nth, jpeg)) = newer else {
            return Ok(None);
        };
        self.last = Some((page, nth));
        let skipped = match last {
            Some((before, seen)) if before == page => nth - seen - 1,
            _ => 0,
        };
        let size = self.window.size();
        // One that does not read is one that was not drawn: another comes.
        Ok(decoded(&jpeg).map(|picture| Shot {
            // A page is drawn once at its window's own size before it is given the one it is to have.
            picture: match picture.size == size {
                true => picture,
                false => scaled(&picture, size),
            },
            // The page has looked like this since: it is drawn whenever something of it changes.
            age: Duration::ZERO,
            skipped: u32::try_from(skipped).unwrap_or(u32::MAX),
        }))
    }
}

fn decoded(jpeg: &[u8]) -> Option<Picture> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let bgrx = decoder.decode().ok()?;
    let info = decoder.info()?;
    Some(Picture {
        size: [info.width.into(), info.height.into()],
        bgrx,
    })
}

struct Pages {
    window: Arc<Window>,
    /// What the browser is called.
    name: String,
}

impl Desk for Pages {
    fn front(&self) -> Front {
        let Ok(tab) = self.window.tab() else {
            return Front::default();
        };
        let (at, of) = self.window.place(&tab);
        self.window.names(&tab);
        let mut title = tab.title();
        let whole = tab.url();
        let address: String = bare(&whole).chars().take(ADDRESS).collect();
        // A page without a title of its own is called by its address.
        title = match title.is_empty() || whole.contains(&title) {
            true => address,
            false => format!("{title} - {address}"),
        };
        if of > 1 {
            title += &format!(" (page {at} of {of})");
        }
        // Nothing of it shows in the page.
        let files = self.window.has_files();
        if !files.is_empty() {
            title += &format!(" (downloaded: {})", files.join(", "));
        }
        Front {
            window: Some(Frontmost {
                app: self.name.clone(),
                bundle_id: Some(APP.into()),
                pid: PID,
                window: Some(Shown {
                    id: tab.number,
                    title: Some(title),
                }),
            }),
            place: Some(place(self.window.size())),
            above: Vec::new(),
        }
    }

    fn kept_out(&self, _: &[String]) -> Vec<Rect> {
        Vec::new()
    }

    fn displays(&self) -> Vec<Display> {
        let size = self.window.size();
        vec![Display {
            id: DISPLAY,
            origin: [0.0, 0.0],
            size: size.map(f64::from),
            pixels: size,
            main: true,
            name: None,
        }]
    }

    /// The hand has it, and a page's picture does not show it.
    fn pointer(&self) -> Point {
        [-1.0, -1.0]
    }
}

/// The desktop's configuration for a session in a page: the same models, teams, limits and rules,
/// without what is the desktop's or its user's alone.
pub fn configuration(mut config: AppConfig) -> AppConfig {
    let session = &mut config.session;
    // A job hands on none of its own, and nobody speaks with it. A team that would starts all the same.
    let agents = session.cli_agents.agents.iter();
    session.away.extend(agents.map(|agent| agent.name.clone()));
    if session.browser.on {
        session.away.push(BrowserConfig::NAME.into());
    }
    session.cli_agents = Default::default();
    session.browser = Default::default();
    session.persistent = false;
    // Nobody is there to be asked whether one is written or kept: there are none, whatever the team has,
    // unless the user said that they need not be asked.
    let unasked = session.policy.as_ref().is_some_and(|policy| {
        policy.ask_to_write == Some(false) && policy.ask_to_keep == Some(false)
    });
    if !unasked {
        session.policy = None;
        session.policy_settled = true;
    }
    // Whoever gave the job adds what it says it has cost to the desktop's own count.
    session.spent = Default::default();
    // What is kept of the user goes to no web page: a job has the words it was given.
    session.memory.on = Some(false);
    session.live = None;
    session.capture.target = None;
    session.capture.display = None;
    // Whoever gave the job is told what it lacks, and can say more to the next one.
    session.lacks.push("ask".into());
    session.attended = false;
    session.confirm_timeout_ms = NEVER_MS;
    // What a click fetches from the web takes longer to show than what an app on the desktop does.
    session.settle.no_change_ms = session.settle.no_change_ms.max(NO_CHANGE_MS);
    session.settle.timeout_ms = session.settle.timeout_ms.max(2 * NO_CHANGE_MS);
    // Nobody else has this mouse, and the page is not covered by anything.
    config.gate.act_in_background = false;
    config.gate.borrow_pointer = false;
    config.gate.user_quiet_ms = 0;
    // The page changes by its own doing at most, which the check of an action's target sees: an
    // older picture says that this computer is busy.
    config.gate.frame_fresh_ms = config.gate.frame_fresh_ms.max(FRESH_MS);
    config
}

/// Starts the session on what `window` shows, of the browser called `name`. `safety` is the
/// configuration's part of that name; `core` starts the core (`Embedded::start`).
pub fn start(
    window: &Arc<Window>,
    name: &str,
    safety: Option<Value>,
    core: impl FnOnce(Hello, Sink) -> Result<Embedded, Wording>,
    face: Arc<dyn Face>,
) -> Result<Session, Wording> {
    let safety = json!({"safety": safety, "session": {"confirm_timeout_ms": NEVER_MS}});
    // A list that does not read was told where the desktop's rules are read.
    let (mut rules, _) = Rules::read(ra_shell::keyboard::System::HERE, &safety);
    rules.ask_first.apps.browser.push(APP.into());
    rules.types_passwords = false;
    let desk = Arc::new(Pages {
        window: window.clone(),
        name: name.into(),
    });
    let reads = window.clone();
    let make = move || Box::new(Reader(reads.clone())) as Box<_>;
    let (sees, works) = (window.clone(), window.clone());
    let machine = Machine {
        platform: Platform::Page,
        system: System {
            sink: Box::new(Hand {
                window: window.clone(),
                at: [0.0, 0.0],
                held: Default::default(),
                began: None,
            }),
            keys: Arc::new(Keyboard),
            under: Arc::new(Reader(window.clone())),
            opener: Box::new(Addresses(window.clone())),
            controls: Box::new(move || Reader(works)),
            never: Vec::new(),
        },
        frames: Parts {
            open: Box::new(move |_| {
                let window = sees.clone();
                Ok(Box::new(Eye { window, last: None }))
            }),
            desk: desk.clone(),
            // This program's own windows are none of the page's.
            reading: Some(Arc::new(Reading::start(make, 0))),
            managers: PasswordManagers::read(&safety),
            controls: Box::new(|_| {}),
        },
        text: None,
        page: Some(Arc::new(Reader(window.clone()))),
        permissions: Permissions {
            screen_recording: Grant::Granted,
            accessibility: Grant::Granted,
            microphone: Grant::Denied,
        },
        displays: desk.displays(),
    };
    let options = Options {
        shell: format!("ra-browser {}", env!("CARGO_PKG_VERSION")),
        allowed: AllowedApps::All {},
        rules,
        person: Person::new(Vec::new(), Vec::new()),
    };
    Session::start(core, machine, options, face)
}
