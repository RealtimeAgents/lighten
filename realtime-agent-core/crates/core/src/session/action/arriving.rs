//! Where a control that has just come stands, asked while it may still be on its way. Most panels of
//! a web page grow or slide open. The shell reads the controls with each picture that changed, and
//! once more when the screen is at rest; but Chromium says where things are as of the last question
//! it was asked about a point, and goes on saying so for as long as nobody asks another. A panel then
//! stands in the list at half its size, and every click on a box in it goes beside it.
//!
//! So while what came moves, the shell is asked with each frame what is at its place
//! ([`ra_protocol::Locate`]), until the screen is at rest and it stands where it did. Nobody waits
//! for the answers and nothing goes by them: they are what makes the reads after them true. While
//! nothing comes into the window in front, nothing is asked.

use ra_protocol::{Changed, CoreMessage, Element, Locate, LocateQuery, Point};

use crate::locate::centre;
use crate::session::Session;

/// How often at most the place of one control is asked for: a panel opens within half a second, and
/// next to a video the screen never rests.
const MOST: u32 = 10;

/// The control that is followed, for all that came with it.
#[derive(Default)]
pub(in crate::session) struct Arriving {
    follows: Option<Follows>,
    /// The question that is not answered yet: there is one at a time.
    asked: Option<u64>,
}

struct Follows {
    number: u32,
    at: Point,
    left: u32,
}

impl Arriving {
    /// Whether the shell's answer `request_id` was to a question of this.
    pub(in crate::session) fn answered(&mut self, request_id: u64) -> bool {
        let own = self.asked == Some(request_id);
        if own {
            self.asked = None;
        }
        own
    }
}

impl Session {
    /// The newest frame's controls have their numbers. Asked is for whoever may act next, but not
    /// for a policy: it acts with every frame, whose reads would wait for these answers.
    pub(in crate::session) fn follow_what_came(&mut self) {
        let acts = self.live() && !self.paused() || self.live_mode.is_on();
        let works = self.locates.shell && acts && !self.policy_acts();
        let frame = self.world.frame.as_ref();
        let Some(frame) = frame.filter(|frame| works && !frame.hidden) else {
            self.arriving.follows = None;
            return;
        };
        let (frame_id, changed) = (frame.meta.frame_id, &frame.meta.changed);
        let at_rest = matches!(changed, Changed::Nothing {});
        let numbers = &self.world.numbers;
        // The smallest: Chromium answers the next question with this one too when its point is on it.
        let size = |one: &Element| one.rect.w * one.rect.h;
        let came = numbers.came().filter(|one| !one.element.out_of_sight);
        let came = came.min_by(|a, b| size(&a.element).total_cmp(&size(&b.element)));
        let follows = match came {
            Some(one) => Some(Follows {
                number: one.number,
                at: centre(&one.element.rect),
                left: MOST,
            }),
            None => self.arriving.follows.take().and_then(|before| {
                let at = centre(&numbers.find(before.number)?.rect);
                let stands = at_rest && at == before.at;
                (before.left > 0 && !stands).then_some(Follows { at, ..before })
            }),
        };
        self.arriving.follows = follows;
        if self.arriving.asked.is_some() {
            return;
        }
        let Some(follows) = &mut self.arriving.follows else {
            return;
        };
        follows.left -= 1;
        let query = LocateQuery::Point { at: follows.at };
        let request_id = self.locates.request();
        self.arriving.asked = Some(request_id);
        self.send(CoreMessage::Locate(Locate {
            request_id,
            frame_id,
            query,
        }));
    }
}
