//! What an action does in the page: the mouse and the keys that only the page gets, the browser's
//! own few shortcuts, and an address to open.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ra_protocol::{Action, Button, Point};
use ra_shell::executor::{Named, Opener, Opening, PASSWORD};
use ra_shell::plan::{Held, Key, Step};
use ra_shell::poster::EventSink;
use serde_json::{Value, json};

use crate::cdp::Fault;
use crate::chrome::{Tab, Window};
use crate::keys;
use crate::read::Reader;

/// How long a page may take over one event. One that is busy gets it all the same.
const EVENT: Duration = Duration::from_secs(2);
/// How long an address may take until something of its page is there.
const OPENS: Duration = Duration::from_secs(30);
/// How long a page then has until its text is there, and how much longer until all is that it
/// fetches, before the model looks at it as it is.
const READS: Duration = Duration::from_secs(15);
const LOADS: Duration = Duration::from_secs(3);
/// How soon a page that has something new to show does.
const SHOWS: Duration = Duration::from_millis(1500);
/// How soon after a click or a Return a page says that it goes to another address, and how soon it is on
/// the way once it was asked to.
const GOES: Duration = Duration::from_millis(60);
const STARTS: Duration = Duration::from_millis(200);
/// How long a page may take to be through with what a click or a Return set going.
const THROUGH: Duration = Duration::from_millis(250);
/// A line of the wheel, in the page's pixels: a notch of a mouse's.
const LINE: i32 = 100;

pub struct Hand {
    pub window: Arc<Window>,
    pub at: Point,
    pub held: Held,
    /// The page that showed when the action began.
    pub began: Option<u32>,
}

impl Hand {
    /// Hands the page that shows an event and waits until it had it.
    fn gives(&self, method: &str, params: Value) -> Result<(), String> {
        let tab = self.window.tab()?;
        self.gives_to(&tab, method, params)
    }

    fn gives_to(&self, tab: &Tab, method: &str, params: Value) -> Result<(), String> {
        let had = self.window.ask_of(&tab.session, method, params, EVENT);
        self.window.is_touched();
        match had {
            Ok(_) | Err(Fault::Late) => Ok(()),
            Err(fault) => Err(fault.into()),
        }
    }

    fn mouse(&self, tab: &Tab, kind: &str, more: Value) -> Result<(), String> {
        let down = |button| self.held.buttons.contains(&button);
        let buttons = [(Button::Left, 1), (Button::Right, 2), (Button::Middle, 4)];
        let buttons: i32 = (buttons.iter().filter(|(one, _)| down(*one)))
            .map(|(_, bit)| bit)
            .sum();
        let mut event = json!({
            "type": kind, "x": self.at[0], "y": self.at[1], "buttons": buttons,
            "modifiers": keys::bits(&self.held.keys),
        });
        for (name, value) in more.as_object().into_iter().flatten() {
            event[name] = value.clone();
        }
        self.gives_to(tab, "Input.dispatchMouseEvent", event)
    }

    /// After what may have gone to another address: waits for that page, so that the model sees it
    /// and not the one before. `before` is the page that showed.
    fn follows(&self, before: Option<u32>) -> Result<(), String> {
        // A form is sent once the page has done with the event. A page that is gone by then does not
        // answer, and neither does one that asks something.
        let through = "new Promise((through) => setTimeout(through, 0))";
        let through = json!({"expression": through, "awaitPromise": true});
        let _ = self.window.ask("Runtime.evaluate", through, THROUGH);
        let begun = Instant::now();
        let gone = self.window.wait_for(STARTS, |tab| {
            let is_other = before.is_some_and(|before| before != tab.number);
            match tab.is_loading() || is_other {
                true => Some(true),
                false => (begun.elapsed() >= GOES && !tab.is_to_go()).then_some(false),
            }
        })?;
        match gone {
            Some(true) => loads(&self.window),
            _ => Ok(()),
        }
    }

    /// The page that shows.
    fn page(&self) -> Option<u32> {
        self.window.tab().ok().map(|tab| tab.number)
    }

    /// What the browser's own shortcuts do, whose keys a page without a window's frame never
    /// passes on; `None` for a key that is the page's.
    fn browser_does(&self, key: &Key) -> Option<Result<(), String>> {
        let held = |name: &str| self.held.keys.iter().any(|key| key.name == name);
        let (main, alt, shift) = (held("ctrl"), held("alt"), held("shift"));
        Some(match key.name.as_str() {
            "left" if alt => self.goes(-1),
            "right" if alt => self.goes(1),
            "[" if main => self.goes(-1),
            "]" if main => self.goes(1),
            "f5" => self.gives("Page.reload", json!({})),
            "r" if main => self.gives("Page.reload", json!({})),
            "w" if main => self.window.closes(),
            "tab" if main => {
                self.window.turns(shift);
                Ok(())
            }
            "l" | "t" | "n" if main => {
                Err("there is no address bar here: use `open` with the address".into())
            }
            "f" if main => Err("there is no search in the page here: scroll through it".into()),
            _ => return None,
        })
    }

    /// Back or forward among the addresses the page has shown.
    fn goes(&self, by: i64) -> Result<(), String> {
        let history = self
            .window
            .ask("Page.getNavigationHistory", json!({}), EVENT)?;
        let at = history["currentIndex"].as_i64().unwrap_or_default() + by;
        let entry = usize::try_from(at).ok().map(|at| &history["entries"][at]);
        let Some(entry) = entry.filter(|entry| entry.is_object()) else {
            return Err("there is no page to go to that way".into());
        };
        let entry = json!({"entryId": entry["id"]});
        self.gives("Page.navigateToHistoryEntry", entry)
    }
}

impl EventSink for Hand {
    fn begins(&mut self, _: &Action) {
        self.began = self.page();
    }

    fn pointer(&self) -> Point {
        self.at
    }

    fn post(&mut self, step: &Step) -> Result<(), String> {
        let name = |button: &Button| json!(button);
        // What lets go of a key or a button is for whichever shows.
        let is_new = matches!(
            step,
            Step::ButtonDown { .. } | Step::KeyDown(_) | Step::Text(_)
        );
        // All of the step is for this one, whatever comes to the front while it is under way.
        let tab = self.window.tab()?;
        tab.stays();
        if is_new && Some(tab.number) != self.began {
            return Err("another page came to the front, and this was not meant for it".into());
        }
        match step {
            Step::Move(at) => {
                self.at = *at;
                self.mouse(&tab, "mouseMoved", json!({}))?;
            }
            Step::Drag(at, button) => {
                self.at = *at;
                self.mouse(&tab, "mouseMoved", json!({"button": name(button)}))?;
            }
            Step::ButtonDown { button, at, click } => {
                self.at = *at;
                self.held.note(step);
                let how = json!({"button": name(button), "clickCount": click});
                self.mouse(&tab, "mousePressed", how)?;
            }
            Step::ButtonUp { button, at, click } => {
                self.at = *at;
                self.held.note(step);
                let how = json!({"button": name(button), "clickCount": click});
                let window = self.window.clone();
                let _acting = window.acts();
                let before = self.page();
                self.mouse(&tab, "mouseReleased", how)?;
                self.follows(before)?;
            }
            Step::Scroll { at, dx, dy } => {
                self.at = *at;
                let by = json!({"deltaX": dx * LINE, "deltaY": dy * LINE});
                self.mouse(&tab, "mouseWheel", by)?;
            }
            Step::KeyDown(key) => {
                let window = self.window.clone();
                let _acting = window.acts();
                let before = self.page();
                if let Some(done) = self.browser_does(key) {
                    return done.and_then(|()| self.follows(before));
                }
                let mut held = self.held.clone();
                held.note(step);
                let event = keys::event(key, &held.keys, true);
                if keys::writes(&event) && Reader(self.window.clone()).has_password(&tab) {
                    return Err(PASSWORD.into());
                }
                self.held = held;
                self.gives_to(&tab, "Input.dispatchKeyEvent", event)?;
                if key.name == "enter" {
                    self.follows(before)?;
                }
            }
            Step::KeyUp(key) => {
                if !self.held.has(key) {
                    return Ok(());
                }
                self.held.note(step);
                let event = keys::event(key, &self.held.keys, false);
                self.gives("Input.dispatchKeyEvent", event)?;
            }
            Step::Text(text) => {
                let has_password = || Reader(self.window.clone()).has_password(&tab);
                if has_password() {
                    return Err(PASSWORD.into());
                }
                let events = text.chars().flat_map(|sign| match keys::typed(sign) {
                    Some(events) => {
                        let as_key = |event| ("Input.dispatchKeyEvent", event);
                        events.into_iter().map(as_key).collect()
                    }
                    None => vec![("Input.insertText", json!({"text": sign.to_string()}))],
                });
                let mut events: Vec<_> = events.collect();
                let (last, params) = events.pop().expect("a text to type is not empty");
                for (method, params) in events {
                    self.window.tell_of(&tab.session, method, params);
                }
                // It has had them all once it answers this one.
                self.gives_to(&tab, last, params)?;
                // It came there while this was typed, and the page had none of what followed.
                if has_password() {
                    return Err(PASSWORD.into());
                }
            }
            Step::SystemKey(_) => unreachable!("the keyboard here has none"),
            Step::Wait { .. } => unreachable!("the poster waits"),
        }
        Ok(())
    }
}

/// Opens an address in the page that shows.
pub struct Addresses(pub Arc<Window>);

/// `target` as an address of the web; one written without its beginning is one all the same.
fn address(target: &str) -> Option<String> {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    if ["http://", "https://"]
        .iter()
        .any(|web| lower.starts_with(web))
    {
        return Some(target.into());
    }
    let host = target.split(['/', '?', '#']).next().unwrap_or_default();
    let named = host.contains('.') && !host.starts_with(['.', '~']) && !lower.contains("://");
    (named && !host.contains(char::is_whitespace)).then(|| format!("https://{target}"))
}

impl Opener for Addresses {
    /// A browser opens none.
    fn file(&self, _: &str, _: Option<&str>) -> Option<Named> {
        None
    }

    fn open(&self, what: &Opening) -> Result<Option<String>, String> {
        let address = address(what.target)
            .ok_or("only a web address can be opened here: this is a browser and nothing else")?;
        opens(&self.0, &address)?;
        Ok(None)
    }
}

/// Goes to `address` and waits until its page is there.
pub fn opens(window: &Window, address: &str) -> Result<(), String> {
    let _acting = window.acts();
    let went = window.ask("Page.navigate", json!({"url": address}), OPENS)?;
    if let Some(why) = went["errorText"].as_str()
        && went["isDownload"] != true
    {
        return Err(format!("{address} could not be opened: {why}"));
    }
    loads(window)
}

/// Waits until the page that shows is there, as far as it gets in a while, and was drawn.
fn loads(window: &Window) -> Result<(), String> {
    window.wait_for(READS, |tab| tab.is_text_there().then_some(()))?;
    window.wait_for(LOADS, |tab| (!tab.is_loading()).then_some(()))?;
    window.wait_for(SHOWS, |tab| tab.is_drawn().then_some(()))?;
    Ok(())
}
