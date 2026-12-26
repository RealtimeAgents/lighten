//! The list of the front window's controls, for Live. A session keeps all it was sent and is
//! billed for it with every turn, and a list of 150 controls is some 3,000 tokens: it goes when
//! the model may need a new one, not with every frame. That is when the user begins to speak,
//! when another window came to the front, and with the result of a call of `act`.

use std::time::Duration;

use ra_model::{LiveIn, Observation};
use serde_json::json;
use tokio::time::Instant;

use super::UNSEEN;
use crate::prompt;
use crate::session::{Seen, Session};

/// How a list begins that goes by itself: on such words the model neither spoke nor answered.
const NOTE: &str = "[What is on the screen now, for you to act on. Do not say this aloud and do \
                    not answer it.]";
/// What stands before every list, also that of a window without controls.
const NEWEST: &str = "This takes the place of the lists before it.";
/// The list the model was sent last goes again after this long, although nothing in it changed:
/// a busy session's window holds the last minute or two (`ra_model::live`).
const AGAIN: Duration = Duration::from_secs(60);

/// What the model was sent of the controls.
#[derive(Default)]
pub(super) struct List {
    /// The user began to speak, and no list went since.
    pub(super) speech: bool,
    /// The window the last list was of.
    window: Option<Option<(i64, u32)>>,
    sent: Option<(Instant, String)>,
    /// The time of the last list's numbers ([`crate::Numbers::now`]), and from when on a call is
    /// made with that list.
    numbers: Option<(u64, Instant)>,
}

impl List {
    /// The time of the numbers a call that `arrived` then was made with, as far as the lists
    /// tell; 0 before the first.
    pub(super) fn numbers(&self, arrived: Instant) -> u64 {
        self.numbers
            .filter(|(_, from)| *from <= arrived)
            .map_or(0, |(numbers, _)| numbers)
    }
}

impl Session {
    /// Sends the list when the user began to speak, or when the picture that went up last shows
    /// another window than the last list was of.
    pub(super) fn live_lists(&mut self) {
        let on = self.live_mode.on.as_ref().expect("the caller saw it");
        // Text cuts the reply the model is saying (Google's documentation), and the user may
        // only have coughed: the list waits for the reply's end, which the server brings about
        // when they did speak. A call under way brings the list with its result.
        if !on.link.ready || on.speaking.is_some() || !on.calls.is_empty() {
            return;
        }
        let window = self.world.frame.as_ref().map(Seen::window);
        let other = !on.changed && window.is_some() && on.list.window != window;
        if on.list.speech {
            self.live_send_list("speech");
        } else if other {
            self.live_send_list("window");
        }
    }

    /// Sends the list as text the model does not answer, if it needs one.
    pub(super) fn live_send_list(&mut self, why: &'static str) {
        if let Some(list) = self.live_list(why) {
            let on = self.live_mode.on.as_ref().expect("it needs a list");
            let _ = on.link.input.send(LiveIn::Note(format!("{NOTE}\n{list}")));
        }
    }

    /// The list for the model, which `why` calls for; `None` when it is shown none, while the
    /// screen is hidden, and when it was just sent the same one.
    pub(super) fn live_list(&mut self, why: &'static str) -> Option<String> {
        if self.screen_hidden() {
            return None;
        }
        let agent = &self.agents[self.live_mode.agent?];
        let observation = agent.config.observation.unwrap_or_default();
        let frame = self.world.frame.as_ref()?;
        let (frame_id, window, numbers) = (frame.meta.frame_id, frame.window(), frame.numbers);
        let controls = self.controls();
        let count = controls.numbered.len();
        let screen = match observation {
            Observation::Screenshot => String::new(),
            _ => prompt::screen(
                frame.meta.frontmost.as_ref(),
                controls,
                frame.meta.geometry.image,
                agent.points,
                observation,
            ),
        };
        let now = Instant::now();
        let list = &mut self.live_mode.on.as_mut()?.list;
        list.speech = false;
        list.window = Some(window);
        // The next call waits for a call's result, and for nothing else that is sent.
        let from = if why == "result" { now } else { now + UNSEEN };
        list.numbers = Some((numbers, from));
        let same = |(at, sent): &(Instant, String)| *sent == screen && now < *at + AGAIN;
        if screen.is_empty() || list.sent.as_ref().is_some_and(same) {
            return None;
        }
        let text = format!("{NEWEST}\n{screen}");
        list.sent = Some((now, screen.clone()));
        self.record(json!({
            "kind": "live",
            "event": "list",
            "why": why,
            "frame_id": frame_id,
            "controls": count,
            "text": screen,
        }));
        Some(text)
    }
}
