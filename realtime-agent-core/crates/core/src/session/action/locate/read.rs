//! The text on the picture, read by the shell for a target no control bears the name of
//! ([`crate::Config::find_text`]): one [`Ocr`] of the whole frame the model saw, or of the newest one when
//! the shell no longer holds that, which it does for a few seconds. What comes of it is decided in
//! `crate::locate`. A shell that reads no text says so at once, and it is as if this were off.

use std::time::Duration;

use ra_protocol::{CoreMessage, FrameId, Ocr, OcrFailed, OcrLine, OcrResult, Rect};
use serde::Serialize;
use tokio::time::Instant;

use super::{Session, Timer, Wait};

/// How long the shell has to read a frame. The action waits; a model asked to look again would
/// take longer.
const READ_WAIT: Duration = Duration::from_secs(2);
/// The requests' ids are all below this: those of a policy's own reads, whose answers come the
/// same way, begin here ([`ra_policy::Engine`]).
const POLICIES: u64 = 1 << 32;

/// Whether the read of this id is a target's, not a policy's.
pub(in crate::session) fn for_a_target(request_id: u64) -> bool {
    request_id < POLICIES
}

/// What became of a reading, for the records.
#[derive(Debug, Serialize)]
pub(super) struct Reading {
    pub(super) frame_id: FrameId,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<usize>,
    /// How long the shell says it took.
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

impl Session {
    /// Asks for the text of the frame `of`, for the target `id`.
    pub(super) fn ask_text(&mut self, id: u64, of: FrameId) {
        if self.screen_hidden() {
            return self.no_text(id, of, "the screen is hidden");
        }
        let request_id = self.locates.request();
        let out = self.locates.out.get_mut(&id).expect("the caller has it");
        let [w, h] = out.geometry.image.map(f64::from);
        out.wait = Wait::Read {
            request_id,
            of,
            until: Instant::now() + READ_WAIT,
        };
        self.send(CoreMessage::Ocr(Ocr {
            request_id,
            frame_id: of,
            rects: vec![Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            }],
        }));
        self.after(READ_WAIT, Timer::Tick);
    }

    /// The target that waits for the read `request_id`, and the frame that was to be read.
    fn waits_for_read(&self, request_id: u64) -> Option<(u64, FrameId)> {
        self.locates
            .out
            .iter()
            .find_map(|(id, out)| match out.wait {
                Wait::Read {
                    request_id: r, of, ..
                } if r == request_id => Some((*id, of)),
                _ => None,
            })
    }

    pub(in crate::session) fn on_read(&mut self, result: OcrResult) {
        let Some((id, of)) = self.waits_for_read(result.request_id) else {
            return;
        };
        let lines: Vec<OcrLine> = result.regions.into_iter().flat_map(|r| r.lines).collect();
        let reading = Reading {
            frame_id: of,
            lines: Some(lines.len()),
            ms: Some(result.elapsed_us as f64 / 1000.0),
            failed: None,
        };
        self.text_read(id, reading, lines);
    }

    pub(in crate::session) fn on_unread(&mut self, failed: OcrFailed) {
        let Some((id, of)) = self.waits_for_read(failed.request_id) else {
            return;
        };
        let out = &self.locates.out[&id];
        let newest = self.world.frame.as_ref().map(|frame| &frame.meta);
        let newest = newest.filter(|meta| meta.geometry == out.geometry && meta.frame_id > of);
        match newest.map(|meta| meta.frame_id) {
            // The one the model saw is gone by now.
            Some(newest) if of == out.decided_on => self.ask_text(id, newest),
            _ => self.no_text(id, of, &failed.reason),
        }
    }

    pub(super) fn reads_overdue(&mut self, now: Instant) {
        let out = self.locates.out.iter();
        let late: Vec<(u64, FrameId)> = out
            .filter_map(|(id, out)| match out.wait {
                Wait::Read { of, until, .. } if now >= until => Some((*id, of)),
                _ => None,
            })
            .collect();
        for (id, of) in late {
            self.no_text(id, of, "the shell did not answer in time");
        }
    }

    fn no_text(&mut self, id: u64, frame_id: FrameId, why: &str) {
        let reading = Reading {
            frame_id,
            lines: None,
            ms: None,
            failed: Some(why.to_owned()),
        };
        self.text_read(id, reading, Vec::new());
    }

    fn text_read(&mut self, id: u64, reading: Reading, lines: Vec<OcrLine>) {
        let out = self.locates.out.get_mut(&id).expect("the caller has it");
        (out.wait, out.read) = (Wait::Nothing, Some(reading));
        let next = out.flow.read(lines);
        self.locate_next(id, next);
    }
}
