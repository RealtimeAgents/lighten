//! A click that borrows the pointer: a desktop has one, and a click goes to whatever is under it,
//! so it is taken to the target for a few hundredths of a second and put back where the user's
//! hand would have left it.

use std::time::{Duration, Instant};

use ra_protocol::{Micros, Point};

use crate::place::distance;
use crate::plan::{BorrowedClick, Plan, Step};
use crate::poster::{Ending, Posted, Poster};

/// How long the pointer may take to be at the target after its move was posted.
const LANDS: Duration = Duration::from_millis(50);
/// What is under the pointer has this long to notice it, and a read of the pointer waits this
/// long after an event: sooner, it may still be where it was before.
const NOTICE_MS: u32 = 15;
/// Between the last button up and the way back.
const AFTER_MS: u32 = 30;
/// A jump longer than this is no hand's.
const HAND_LIMIT: f64 = 200.0;
/// A shorter one is none.
const STILL: f64 = 1.0;

impl<S> Poster<S> {
    /// Clicks with the pointer borrowed. With the pointer at the target, `check` is asked, with
    /// when it got there: `None` to press, or what the click ends as with nothing pressed. The
    /// pointer goes back also when the click was stopped, which is not part of what a stop stops.
    pub fn borrow(
        &self,
        click: &BorrowedClick,
        check: impl FnOnce(Micros) -> Option<Ending>,
        goes_on: impl Fn(&S) -> bool,
    ) -> Posted {
        let mut loan = Loan {
            poster: self,
            goes_on: &goes_on,
            target: click.target,
            hand: [0.0, 0.0],
            seen: click.target,
            landed: false,
            event: Instant::now(),
            result: Posted {
                ending: Ending::Finished,
                first_us: None,
                last_us: None,
                done: 0,
                of: click.approach.count() + click.press.count() + click.leave.count() + 3,
            },
        };
        let home = self.pointer();
        // The move is the approach's last step: unless all of it was posted the pointer never left.
        let left = loan.part(&click.approach) && loan.result.last_us.is_some();
        if left {
            loan.on_target();
            loan.presses(click, home, check);
            // Nobody is asked from here on: the button and the pointer are given back.
            let down = self.held().buttons;
            if !down.is_empty() {
                let up = down.iter().rev().map(|button| Step::ButtonUp {
                    button: *button,
                    at: click.target,
                    click: 1,
                });
                self.post(&up.collect::<Vec<_>>().into(), |_| true);
                if self.held().buttons.is_empty() {
                    loan.on_target();
                }
            }
        }
        let held = self.held();
        let keys = |step: &&Step| matches!(step, Step::KeyUp(key) if held.has(key));
        let up: Vec<Step> = click.leave.steps.iter().filter(keys).cloned().collect();
        self.post(&up.into(), |_| true);
        if left && self.held().buttons.is_empty() {
            loan.read_hand();
            let back = [0, 1].map(|axis| (home[axis] + loan.hand[axis]).round());
            let returned = self.post(&vec![Step::Move(back)].into(), |_| true);
            if returned.ending == Ending::Finished {
                loan.result.done += 1;
                loan.result.last_us = returned.last_us;
            } else if loan.result.ending == Ending::Finished {
                loan.result.ending = returned.ending;
            }
        }
        loan.result
    }
}

struct Loan<'a, S, G> {
    poster: &'a Poster<S>,
    goes_on: &'a G,
    target: Point,
    /// How far the hand has moved the pointer.
    hand: Point,
    /// Where the pointer was when that was last worked out: where an event of this click put it,
    /// or where it was read after that.
    seen: Point,
    /// The move to the target showed in the pointer's position. Where it did not there is nothing to tell
    /// the hand's doing by.
    landed: bool,
    event: Instant,
    result: Posted,
}

impl<S, G: Fn(&S) -> bool> Loan<'_, S, G> {
    /// Whether the plan was posted whole.
    fn part(&mut self, plan: &Plan) -> bool {
        let posted = self.poster.post(plan, self.goes_on);
        self.result.done += posted.done;
        self.result.first_us = self.result.first_us.or(posted.first_us);
        self.result.last_us = posted.last_us.or(self.result.last_us);
        let whole = posted.ending == Ending::Finished;
        if !whole {
            self.result.ending = posted.ending;
        }
        whole
    }

    fn on_target(&mut self) {
        self.seen = self.target;
        self.event = Instant::now();
    }

    fn read_hand(&mut self) {
        if !self.landed {
            return;
        }
        let settled = Duration::from_millis(NOTICE_MS.into());
        std::thread::sleep(settled.saturating_sub(self.event.elapsed()));
        let now = self.poster.pointer();
        if (STILL..=HAND_LIMIT).contains(&distance(now, self.seen)) {
            for (axis, moved) in self.hand.iter_mut().enumerate() {
                *moved += now[axis] - self.seen[axis];
            }
            self.seen = now;
        }
    }

    /// From the pointer's move to the last button up; what stops it is in the result.
    fn presses(
        &mut self,
        click: &BorrowedClick,
        home: Point,
        check: impl FnOnce(Micros) -> Option<Ending>,
    ) {
        let moved_us = self.result.last_us.expect("the move was posted");
        // A position read before the move has taken effect is the old one, and would pass for the
        // hand having moved the pointer all the way back.
        loop {
            let now = self.poster.pointer();
            self.landed = distance(now, self.target) <= distance(now, home);
            if self.landed || self.event.elapsed() >= LANDS {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if !self.part(&wait(NOTICE_MS)) {
            return;
        }
        if let Some(ended) = check(moved_us) {
            self.result.ending = ended;
            return;
        }
        self.read_hand();
        if self.seen != self.target {
            // The press goes where the app last saw the pointer.
            let done = self.result.done;
            if !self.part(&vec![Step::Move(self.target)].into()) {
                return;
            }
            self.result.done = done;
            self.on_target();
        }
        let mut just_read = true;
        for step in &click.press.steps {
            let button = matches!(step, Step::ButtonDown { .. } | Step::ButtonUp { .. });
            if button && !std::mem::take(&mut just_read) {
                self.read_hand();
            }
            if !self.part(&vec![step.clone()].into()) {
                return;
            }
            if button {
                self.on_target();
            }
        }
        if self.part(&click.leave) {
            self.part(&wait(AFTER_MS));
        }
    }
}

fn wait(ms: u32) -> Plan {
    vec![Step::Wait { ms }].into()
}
