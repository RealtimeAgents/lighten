//! What "this" means: the screen when the user began to speak or to type, and the control under
//! the pointer then, go with the first request after their words. By the time the words are
//! written down the screen may have moved on, and what the user pointed at only the pointer
//! knew.

use std::time::Duration;

use bytes::Bytes;
use ra_commands::Points;
use ra_protocol::{Element, FrameId, Hotkey, HotkeyName, KeyPhase, Point};
use tokio::time::Instant;

use crate::session::Session;
use crate::{locate, prompt};

/// Words that come this long after the key went down are not of that moment: nothing came of
/// that utterance, and these words came another way.
const KEPT: Duration = Duration::from_secs(60);

/// The screen when the start or the talk key last went down.
pub(in crate::session) struct Began {
    at: Instant,
    /// The newest picture then.
    picture: FrameId,
    jpeg: Bytes,
    image: [u32; 2],
    pointer: Option<Point>,
    /// The control under the pointer, from the frame's table of the front window's controls.
    control: Option<Element>,
    /// The user's words have come since: the next request of the agent that acts carries this.
    heard: bool,
}

impl Began {
    /// For a team that thinks.
    pub(in crate::session) fn told(&self) -> crate::round::Began {
        crate::round::Began {
            picture: self.jpeg.clone(),
            pointer: self.pointer,
            control: self.control.clone(),
        }
    }
}

impl Session {
    /// The start or the talk key went down: the screen as it is now is kept for the words that
    /// follow.
    pub(in crate::session) fn began_key(&mut self, hotkey: &Hotkey) {
        if hotkey.phase != KeyPhase::Down
            || !matches!(hotkey.key, HotkeyName::Start | HotkeyName::Talk)
        {
            return;
        }
        self.looks_where_the_user_is();
        // A hidden screen is kept for no model.
        if self.begins_there(hotkey) || self.screen_hidden() {
            self.user_began = None;
            return;
        }
        self.user_began = self.world.frame.as_ref().map(|frame| Began {
            at: Instant::now(),
            picture: self.world.picture,
            jpeg: frame.jpeg.clone(),
            image: frame.meta.geometry.image,
            pointer: frame.meta.pointer,
            control: frame
                .meta
                .pointer
                .and_then(|at| locate::control_at(at, frame.meta.elements.as_ref()))
                .cloned(),
            heard: false,
        });
    }

    /// The user's words came: they are of the moment the key went down, unless that was long
    /// ago.
    pub(in crate::session) fn began_heard(&mut self) {
        match self.user_began.as_mut() {
            Some(began) if Instant::now() - began.at <= KEPT => began.heard = true,
            _ => self.user_began = None,
        }
    }

    /// The moment the request of agent `i` is to carry: the agent's that acts on the user's
    /// words, made after they came or, with `said`, on the words heard so far.
    pub(in crate::session) fn began_for(&self, i: usize, said: bool) -> Option<&Began> {
        let began = self.user_began.as_ref()?;
        let fresh = Instant::now() - began.at <= KEPT;
        (fresh && (said || (began.heard && i == self.actor))).then_some(began)
    }

    /// A request carried the moment: the next one does not.
    pub(in crate::session) fn began_used(&mut self) {
        if self.user_began.as_ref().is_some_and(|began| began.heard) {
            self.user_began = None;
        }
    }

    /// What a request says of the moment the user began, in the points of a model that writes
    /// `points`, and its picture when the screen it is made on, the one of `picture`, is another;
    /// `None` when there is nothing to say.
    pub(in crate::session) fn began_parts(
        &self,
        began: &Began,
        points: Points,
        picture: FrameId,
    ) -> Option<(String, Option<Bytes>)> {
        let changed = began.picture != picture;
        if began.pointer.is_none() && !changed {
            return None;
        }
        let ago = (Instant::now() - began.at).as_secs_f64();
        let mut text = format!("When the user began to say this, {ago:.1} s ago, ");
        let at = |point: Point| prompt::written(point, began.image, points);
        match (&began.control, began.pointer) {
            (Some(control), _) => {
                let [x, y] = at([
                    control.rect.x + control.rect.w / 2.0,
                    control.rect.y + control.rect.h / 2.0,
                ]);
                text.push_str(&format!(
                    "the mouse pointer was on {}",
                    prompt::role_words(control.role)
                ));
                if let Some(name) = &control.name {
                    text.push_str(&format!(" \"{}\"", prompt::quoted(name)));
                }
                text.push_str(&format!(" at {x:.0},{y:.0}"));
            }
            (None, Some(pointer)) => {
                let [x, y] = at(pointer);
                text.push_str(&format!("the mouse pointer was at {x:.0},{y:.0}"));
            }
            (None, None) => text.push_str("the screen was different"),
        }
        if !changed {
            text.push_str(
                ", on the screenshot below. Read \"this\", \"that\" or \"here\" in their words by \
                 it.\n",
            );
            return Some((text, None));
        }
        text.push_str(
            ". The next picture is the screen at that moment: read \"this\", \"that\" or \"here\" \
             in their words by it, but act only on the newest screenshot, which comes after it.\n",
        );
        Some((text, Some(began.jpeg.clone())))
    }
}
