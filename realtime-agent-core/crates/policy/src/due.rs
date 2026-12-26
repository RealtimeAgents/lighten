//! When whoever writes a policy is to look at it again. A task that is played round after round has a
//! measure: a change plays the rounds it is judged by before anything else is changed, and what is
//! changed then goes by how a round ended. A look in between can only guess, and a change on top of a
//! change that was never judged leaves nobody knowing which of them was good.

use ra_protocol::Micros;

use crate::Engine;

/// A policy that did nothing for so long may be stuck.
const IDLE_US: Micros = 8_000_000;
/// One that acts on and on while its score does not rise for so long may go round in circles.
const NO_GAIN_US: Micros = 20_000_000;
/// Ticks that come to nothing mean that it does not work when they are more than half of those in this
/// time, and at least so many.
const LATELY_US: Micros = 2_000_000;
const LOST: usize = 10;
/// A round that goes on for twice the longest before it, and for so long at least, is looked at: it may
/// play better than ever, or press on at something that is no game any more.
const LONG_US: Micros = 60_000_000;

impl Engine {
    /// Whether it is to be looked at, by somebody who looked last at `seen_us` and judges a change by
    /// `trial` rounds. Always, as long as the policy never said that a round was over: there is
    /// nothing else to go by.
    pub fn is_due(&self, seen_us: Micros, trial: usize) -> bool {
        if !self.rounds.says || self.is_stuck(seen_us) {
            return true;
        }
        let over = &self.rounds.over;
        let judged = || over.iter().filter(|round| !round.held);
        let longest = judged().map(|round| round.ran_us).max();
        if self.world.now_us >= seen_us + LONG_US.max(longest.unwrap_or(0) * 2) {
            return true;
        }
        let (mine, others): (Vec<_>, Vec<_>) = judged().partition(|round| round.by == self.same_as);
        let compares = others.iter().any(|round| round.score.is_some());
        let last = over.back().map_or(0, |round| round.over_us);
        last > seen_us && !(compares && mine.len() < trial)
    }

    /// It does nothing, or cannot, or what it does brings nothing.
    fn is_stuck(&self, seen_us: Micros) -> bool {
        let now_us = self.world.now_us;
        let lately = (self.ticked.iter().rev()).take_while(|tick| tick.at_us + LATELY_US > now_us);
        let (lost, went): (Vec<_>, Vec<_>) = lately.partition(|tick| tick.lost.is_some());
        let acted = self.world.sent.iter().map(|sent| sent.heard_us).max();
        let since = acted.unwrap_or(0).max(seen_us);
        let gained = self.rounds.gained_us.map(|at_us| at_us.max(seen_us));
        (lost.len() >= LOST && lost.len() > went.len())
            || now_us >= since + IDLE_US
            || gained.is_some_and(|at_us| now_us >= at_us + NO_GAIN_US)
    }
}
