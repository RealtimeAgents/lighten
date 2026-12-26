//! Close-ups: a model writes `zoom X Y W H` to see a part of the screen at the display's own
//! pixels, to read small text or to point at a small control. The shell captures that part anew
//! ([`ra_protocol::Zoom`]), and the picture goes to the model beside the screenshot: with the
//! agent's next request, or with the result of Live's call. Each close-up comes with how its
//! points map back to the screenshot, since points are always written on the screenshot.

use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Points, Space, respaced};
use ra_protocol::{CoreMessage, Geometry, Rect, Zoom, ZoomFailed, ZoomResult};
use serde_json::json;
use tokio::time::Instant;

use crate::prompt::{maps, number};
use crate::session::{Session, Timer};

/// The most close-ups one reply, or one call of Live's, asks for.
pub(in crate::session) const MOST: usize = 3;

/// How long the shell has to answer. A shell that cannot take close-ups never answers, and the
/// agent waits for its close-ups before it is asked again.
const WAIT: Duration = Duration::from_secs(3);

/// Whose close-up it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::session) enum For {
    /// A turn-based agent's, for its next request.
    Agent(usize),
    /// A call of Live's, by its reply id.
    Live(String),
    /// A team's that thinks, by its number among theirs.
    Team(u64),
}

#[derive(Default)]
pub(in crate::session) struct Zooms {
    next: u64,
    asked: Vec<Asked>,
}

/// One close-up asked of the shell.
#[derive(Clone)]
pub(in crate::session) struct Asked {
    pub(in crate::session) request_id: u64,
    of: For,
    /// Its number among those of its reply or call, from 1.
    pub(in crate::session) n: usize,
    /// The line the model wrote.
    pub(in crate::session) line: String,
    /// In the frame's image pixels.
    rect: Rect,
    /// The frame's image size, and how the model writes points on it.
    image: [u32; 2],
    points: Points,
    sent: Instant,
    pub(in crate::session) got: Option<Result<CloseUp, String>>,
}

#[derive(Clone)]
pub(in crate::session) struct CloseUp {
    pub(in crate::session) jpeg: Bytes,
    /// Its width and height in pixels.
    pub(in crate::session) size: [u32; 2],
}

impl Zooms {
    /// Whether one of `of`'s close-ups has no answer yet.
    pub(in crate::session) fn waiting(&self, of: &For) -> bool {
        self.asked
            .iter()
            .any(|asked| asked.of == *of && asked.got.is_none())
    }

    /// The close-up of the shell's request `request_id`, until it is taken.
    pub(in crate::session) fn find(&self, request_id: u64) -> Option<&Asked> {
        self.asked
            .iter()
            .find(|asked| asked.request_id == request_id)
    }

    /// `of`'s close-ups, in the order they were asked for.
    pub(in crate::session) fn of(&self, of: For) -> impl Iterator<Item = &Asked> {
        self.asked.iter().filter(move |asked| asked.of == of)
    }

    /// Takes `of`'s close-ups away: they have gone to the model, or are no longer wanted.
    pub(in crate::session) fn take(&mut self, of: &For) -> Vec<Asked> {
        self.asked.extract_if(.., |asked| asked.of == *of).collect()
    }

    /// Forgets the turn-based agents' close-ups: a new task began.
    pub(in crate::session) fn forget_agents(&mut self) {
        self.asked.retain(|asked| matches!(asked.of, For::Live(_)));
    }
}

impl Asked {
    /// The words that go with the close-up, before its picture: which it is, and how a point on
    /// it is a point on the screenshot.
    pub(in crate::session) fn words(&self, close_up: &CloseUp) -> String {
        let larger = f64::from(close_up.size[0]) / self.rect.w;
        let [cw, ch] = self.points.told(close_up.size);
        format!(
            "Close-up {n} (`{line}`), {cw}x{ch} pixels, {larger} times as large as the \
             screenshot: {maps}. Write points on the screenshot.",
            n = self.n,
            line = self.line.trim(),
            larger = number(larger),
            maps = maps(
                self.points,
                self.image,
                &self.rect,
                close_up.size,
                "the screenshot"
            ),
        )
    }

    /// The same for a model that writes `points`, whoever asked for it.
    pub(in crate::session) fn told_in(&self, points: Points) -> Self {
        let space = |points| Space {
            points,
            image: self.image,
            from: [0.0; 2],
        };
        Self {
            line: respaced(&self.line, &space(self.points), &space(points)),
            points,
            ..self.clone()
        }
    }

    /// What became of it, for the line the model wrote, and `with` what its picture comes.
    pub(in crate::session) fn outcome(&self, with: &str) -> String {
        match &self.got {
            Some(Ok(_)) => format!("close-up {}, {with}", self.n),
            Some(Err(why)) => format!("not taken: {why}"),
            None => "no close-up yet".to_string(),
        }
    }
}

impl Session {
    /// Asks the shell for a close-up of `rect`, in the pixels of a frame of `basis`, for `of`.
    /// The shell is asked on the newest frame, which it surely still knows; one whose geometry is
    /// not the basis frame's is no place for the rectangle.
    pub(in crate::session) fn zoom(
        &mut self,
        of: For,
        n: usize,
        line: &str,
        rect: Rect,
        basis: Geometry,
        points: Points,
    ) -> Result<u64, String> {
        let frame = self
            .world
            .frame
            .as_ref()
            .expect("a reply is made on a frame");
        if frame.meta.geometry != basis {
            return Err(
                "the displays changed since that screenshot; zoom on the newest one".to_string(),
            );
        }
        if self.screen_hidden() {
            return Err(
                "the screen is hidden from you while the user types a password; look again once                  it is shown"
                    .to_string(),
            );
        }
        let frame_id = frame.meta.frame_id;
        self.zooms.next += 1;
        let request_id = self.zooms.next;
        let max_image = self.config.capture.max_image;
        self.send(CoreMessage::Zoom(Zoom {
            request_id,
            frame_id,
            rect,
            max_image,
        }));
        self.zooms.asked.push(Asked {
            request_id,
            of,
            n,
            line: line.to_string(),
            rect,
            image: basis.image,
            points,
            sent: Instant::now(),
            got: None,
        });
        self.after(WAIT, Timer::Tick);
        Ok(request_id)
    }

    pub(in crate::session) fn on_zoom_result(&mut self, result: ZoomResult, jpeg: Bytes) {
        let Some(asked) = self
            .zooms
            .asked
            .iter_mut()
            .find(|asked| asked.request_id == result.request_id && asked.got.is_none())
        else {
            return;
        };
        asked.got = Some(Ok(CloseUp {
            jpeg,
            size: result.image,
        }));
    }

    pub(in crate::session) fn on_zoom_failed(&mut self, failed: ZoomFailed) {
        if let Some(asked) = self
            .zooms
            .asked
            .iter_mut()
            .find(|asked| asked.request_id == failed.request_id && asked.got.is_none())
        {
            asked.got = Some(Err(failed.reason));
        }
    }

    /// A close-up the shell has not answered in time is not taken.
    pub(in crate::session) fn zooms_overdue(&mut self) {
        let now = Instant::now();
        let mut late = Vec::new();
        for asked in &mut self.zooms.asked {
            if asked.got.is_none() && now >= asked.sent + WAIT {
                asked.got = Some(Err(format!(
                    "the screen did not answer within {} s",
                    WAIT.as_secs()
                )));
                late.push(asked.request_id);
            }
        }
        for id in late {
            self.record(json!({"kind": "zoom", "event": "overdue", "request_id": id}));
        }
    }
}
