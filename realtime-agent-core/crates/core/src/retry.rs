//! When an agent is asked again after a request that came to nothing, and whom: one that got no
//! answer, or a reply none of whose commands did anything. In a row they are counted. An ordinary
//! task ends with the [`RetryConfig::in_a_row`]th; a persistent one asks again after an interval that
//! grows from there on, and another model when one is configured. A model whose provider wants to be
//! left alone for long is not asked before the time it named.
//!
//! Times are counted from the task's start.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// One failure can be chance, two are not.
const DOWN: u32 = 2;

/// How long the backup model is kept before the task's own model gets another try.
const BACKUP_KEPT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RetryConfig {
    /// So many requests in a row that came to nothing are more than a slip: they end an ordinary
    /// task, and the work of an agent that has a part of one; a persistent task asks ever later
    /// from there on. At least 1.
    pub in_a_row: u32,
    /// The first interval; each one after it is twice as long.
    pub first_ms: u64,
    /// No interval is longer.
    pub longest_ms: u64,
    /// So long an ordinary task waits for a model there is no way to at all, as without a network, and
    /// goes on by itself once there is one.
    pub away_s: u64,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            in_a_row: 3,
            first_ms: 500,
            longest_ms: 30_000,
            away_s: 600,
        }
    }
}

/// The other models there are to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Others {
    /// Stands in while the task's own model does not answer.
    pub backup: bool,
    /// Takes over what the task's own model does not manage.
    pub stronger: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// The request failed, or ran out of time.
    NoAnswer,
    /// The request failed in a way that does not pass by itself
    /// ([`ra_model::Error::lasts`]).
    Unreachable,
    /// Nothing came of the reply: it held no command, or none that could be carried out, or it
    /// said that the task cannot go on.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// The model the task runs on.
    Main,
    Backup,
    Stronger,
}

/// The next request after some trouble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Again {
    pub who: Who,
    /// It goes out after this long. After a reply that came to nothing a change of the screen is
    /// enough.
    pub wait: Duration,
    /// The user is told what is wrong: once for each time the model stays away, and once for each
    /// time there is no way on and the screen is watched.
    pub tell: bool,
    /// The task's own model is down from now on, and the backup stands in for it.
    pub stands_in: bool,
}

/// What went wrong since things last went well.
#[derive(Debug)]
pub struct Retry {
    config: RetryConfig,
    others: Others,
    unanswered: u32,
    nothing: u32,
    /// How often the task's own model failed since it last answered, a failure that does not pass
    /// by itself counted as [`DOWN`]: from that on it is down.
    own_failed: u32,
    /// The backup is asked until then.
    backup_until: Option<Duration>,
    /// The provider of the task's own model wants to be left alone until then...
    own_from: Duration,
    /// ...and the backup's until then.
    backup_from: Duration,
    /// The user was told that nobody can be asked for long.
    told: bool,
}

impl Retry {
    pub fn new(config: RetryConfig, others: Others) -> Self {
        Self {
            config,
            others,
            unanswered: 0,
            nothing: 0,
            own_failed: 0,
            backup_until: None,
            own_from: Duration::ZERO,
            backup_from: Duration::ZERO,
            told: false,
        }
    }

    /// Which model an ordinary request goes to `now`: the task's own, or the backup while the
    /// task's own is away. Where a provider wants to be left alone, the one that may be asked first.
    pub fn who(&self, now: Duration) -> Who {
        let (own, backup) = (self.away(Who::Main, now), self.away(Who::Backup, now));
        match self.backup_until {
            _ if !self.others.backup || own < backup => Who::Main,
            _ if backup < own => Who::Backup,
            Some(until) if now < until => Who::Backup,
            _ => Who::Main,
        }
    }

    /// The provider of `who` wants to be left alone `until` then.
    pub fn leave_alone(&mut self, who: Who, until: Duration) {
        match who {
            Who::Backup => self.backup_from = until,
            _ => self.own_from = until,
        }
    }

    /// For how long from `now` on it still wants to be.
    pub fn away(&self, who: Who, now: Duration) -> Duration {
        let from = match who {
            Who::Backup => self.backup_from,
            _ => self.own_from,
        };
        from.saturating_sub(now)
    }

    /// The model a request went to answered it, whatever it wrote.
    pub fn answered(&mut self, asked: Who) {
        self.unanswered = 0;
        self.told = false;
        if asked == Who::Main {
            self.own_failed = 0;
        }
    }

    /// How many requests in a row came to nothing, of the kind there were more of.
    pub fn in_a_row(&self) -> u32 {
        self.unanswered.max(self.nothing)
    }

    /// Another agent had the task before, or the agent begins it; `relieved` is whether a stronger
    /// one can go on in its place.
    pub fn takes_work(&mut self, relieved: bool) {
        self.moved();
        self.others.stronger = relieved;
    }

    /// Something came of a reply.
    pub fn moved(&mut self) {
        self.unanswered = 0;
        self.nothing = 0;
    }

    /// The user said something new `now`: that is not kept waiting, whatever a provider wants.
    pub fn news(&mut self, now: Duration) {
        self.moved();
        self.told = false;
        self.leave_alone(self.who(now), now);
    }

    /// Something went wrong `now` with a request to `asked`: when the next request goes out,
    /// and to whom.
    pub fn after(&mut self, trouble: Trouble, asked: Who, now: Duration) -> Again {
        match trouble {
            Trouble::NoAnswer | Trouble::Unreachable => self.unanswered(trouble, asked, now),
            Trouble::Nothing => {
                self.answered(asked);
                self.nothing += 1;
                let (n, most) = (self.nothing, self.config.in_a_row);
                let who = self.or_stronger(n.is_multiple_of(most), now);
                let late = n > most || n == most && who != Who::Stronger;
                Again {
                    who,
                    wait: match late {
                        true => self.grown(n - most),
                        false => Duration::ZERO,
                    },
                    tell: n == most && late,
                    stands_in: false,
                }
            }
        }
    }

    /// The task's own model failed `now`, with a backup there. Once it is down the backup is
    /// asked, and kept for a while; returns whether it stands in from now on.
    pub fn own_fails(&mut self, trouble: Trouble, now: Duration) -> bool {
        let was = self.own_failed;
        self.own_failed += match trouble {
            Trouble::Unreachable => DOWN,
            _ => 1,
        };
        if self.own_failed < DOWN {
            return false;
        }
        self.backup_until = Some(now + BACKUP_KEPT);
        was < DOWN
    }

    fn unanswered(&mut self, trouble: Trouble, asked: Who, now: Duration) -> Again {
        self.unanswered += 1;
        let mut stands_in = false;
        if self.others.backup {
            match asked {
                Who::Main => stands_in = self.own_fails(trouble, now),
                Who::Backup => self.backup_until = None,
                Who::Stronger => {}
            }
        }
        let wait = self.grown(self.unanswered - 1);
        let who = self.who(now + wait);
        // More than nothing when nobody can be asked for long: that is told at once, and once.
        let away = self.away(who, now + wait);
        stands_in &= who == Who::Backup && away.is_zero();
        let tell = match away.is_zero() {
            true => self.unanswered == 2,
            false => !std::mem::replace(&mut self.told, true),
        };
        Again {
            who,
            wait: wait + away,
            tell: tell || stands_in,
            stands_in,
        }
    }

    fn or_stronger(&self, turn: bool, now: Duration) -> Who {
        match turn && self.others.stronger {
            true => Who::Stronger,
            false => self.who(now),
        }
    }

    /// The first interval doubled `times` times, and no longer than the longest.
    fn grown(&self, times: u32) -> Duration {
        let ms = self.config.first_ms.saturating_mul(1 << times.min(32));
        Duration::from_millis(ms.min(self.config.longest_ms))
    }
}
