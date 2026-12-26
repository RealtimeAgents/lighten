//! The key frames of the last seconds, for `recent`: what changed on the screen between two
//! looks of a model, such as a message that flashed by while it was writing its reply. Each
//! frame that differs much from the last one kept is kept, six at most and none older than ten
//! seconds; nothing of them goes to a model unless it asks, and then they go as one contact
//! sheet, each with its age. With ten each would be a quarter of the screenshot's width, and a
//! number is misread off that (7361 for 7351): six go in two columns, each at half the
//! screenshot's width or more.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use ra_protocol::{Changed, Frame, FrameId, Micros};
use serde_json::json;
use tokio::time::Instant;

use super::changes::Changes;
use crate::session::Session;
use crate::sheet;

/// How far back the key frames reach, on the shell's clock.
const KEPT_US: Micros = 10_000_000;
/// The most key frames kept.
const MOST: usize = 6;
/// A frame is a key frame when the places that changed since the last one cover this share of
/// the image: some 85 by 85 pixels of 1366 by 768. A notification banner (about 1%) is over it;
/// a caret, a clock or a spinner stays under it however long it goes on, as it changes the same
/// few places again and again.
const KEY_SHARE: f64 = 0.005;
/// While the screen changes all the time (a video, a game), a key frame is kept this long after
/// the one before at the soonest, so that the six reach back ten seconds; a change in places
/// that were still is kept at once all the same.
const KEY_GAP: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(in crate::session) struct Recent {
    kept: VecDeque<Key>,
    /// When the newest key frame arrived.
    last: Option<Instant>,
}

struct Key {
    frame_id: FrameId,
    captured_us: Micros,
    jpeg: Bytes,
}

impl Recent {
    /// Keeps `frame`, whose picture is `jpeg`, when it is a key frame. `fresh` is the share of
    /// the image that changed in places that had been still ([`Changes::note`], which has
    /// noted the frame). Returns whether it is one.
    pub(in crate::session) fn note(
        &mut self,
        frame: &Frame,
        jpeg: &Bytes,
        fresh: f64,
        changes: &mut Changes,
        at: Instant,
    ) -> bool {
        let key = match frame.changed {
            Changed::Nothing {} => false,
            // The first frame, or the first after the shell lost track of what changed.
            Changed::Everything {} => true,
            Changed::Rects { .. } => {
                changes.since_key() >= KEY_SHARE
                    && (fresh >= KEY_SHARE || self.last.is_none_or(|last| at - last >= KEY_GAP))
            }
        };
        if !key {
            return false;
        }
        changes.keyed();
        self.last = Some(at);
        self.kept.push_back(Key {
            frame_id: frame.frame_id,
            captured_us: frame.captured_us,
            jpeg: jpeg.clone(),
        });
        let oldest = frame.captured_us.saturating_sub(KEPT_US);
        while self.kept.len() > MOST
            || self
                .kept
                .front()
                .is_some_and(|key| key.captured_us < oldest)
        {
            self.kept.pop_front();
        }
        true
    }
}

/// What `recent` shows a model: the key frames as one picture, and the words that go with it.
pub(in crate::session) struct Sheet {
    pub(in crate::session) text: String,
    pub(in crate::session) jpeg: Bytes,
    /// The newest frame on it.
    pub(in crate::session) newest: FrameId,
}

impl Session {
    /// The contact sheet of the key frames of the last ten seconds, oldest first, for `who`;
    /// with `after`, only when one of them is newer than that frame. `Err` says why there is
    /// none, for the model.
    pub(in crate::session) fn recent_sheet(
        &self,
        who: &str,
        after: Option<FrameId>,
    ) -> Result<Sheet, String> {
        let asked = Instant::now();
        // Ages on the shell's clock, which the frames' times are on: now is the newest
        // message's time and what has passed here since it came.
        let now_us = self.shell_clock.map_or(0, |(sent_us, at)| {
            sent_us + (asked - at).as_micros() as Micros
        });
        let frames: Vec<&Key> = self
            .world
            .recent
            .kept
            .iter()
            .filter(|key| key.captured_us + KEPT_US >= now_us)
            .collect();
        let Some(newest) = frames.last().map(|key| key.frame_id) else {
            return Err(
                "no frame changed much in the last 10 s: the screenshot shows the screen as it \
                 has been"
                    .into(),
            );
        };
        if after.is_some_and(|seen| newest <= seen) {
            return Err(
                "no frame has changed much since your last `recent`: you have seen them".into(),
            );
        }
        let ages: Vec<f64> = frames
            .iter()
            .map(|key| now_us.saturating_sub(key.captured_us) as f64 / 1e6)
            .collect();
        let labelled: Vec<(Bytes, String)> = frames
            .iter()
            .zip(&ages)
            .enumerate()
            .map(|(n, (key, age))| (key.jpeg.clone(), format!("{}: {age:.1} s ago", n + 1)))
            .collect();
        let width = self
            .world
            .frame
            .as_ref()
            .map_or(1366, |frame| frame.meta.geometry.image[0]);
        let jpeg = sheet::contact_sheet(&labelled, width);
        let ids: Vec<FrameId> = frames.iter().map(|key| key.frame_id).collect();
        self.record(json!({
            "kind": "recent",
            "agent": who,
            "frames": ids,
            "ages_s": ages,
            "bytes": jpeg.as_ref().map(Bytes::len),
            "ms": (Instant::now() - asked).as_secs_f64() * 1000.0,
        }));
        let jpeg = jpeg.ok_or("the frames could not be read")?;
        let list: Vec<String> = ages
            .iter()
            .enumerate()
            .map(|(n, age)| format!("{} {age:.1} s ago", n + 1))
            .collect();
        let text = format!(
            "The frames of the last 10 s that changed much, oldest first, in one picture read \
             left to right and top to bottom, each numbered in its corner: {}. The newest \
             screenshot shows the screen as it is now.",
            list.join(", ")
        );
        Ok(Sheet { text, jpeg, newest })
    }
}
