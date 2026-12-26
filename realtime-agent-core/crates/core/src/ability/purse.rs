//! What was spent of the budget, and what is set aside of it for the requests that are out.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::WallClock;

/// What was spent on models, in dollars, which the budget counts from ([`crate::Config::spent`]): by this
/// session, or by all of the day. The sums of the day and of the month are kept in a file, so that they stay
/// when a record is deleted.
#[derive(Clone, Default)]
pub struct Spent(Arc<Mutex<Counted>>);

#[derive(Default)]
struct Counted {
    session: f64,
    kept: Option<Kept>,
    /// The budget is for the day.
    by_day: bool,
}

struct Kept {
    file: PathBuf,
    clock: Arc<dyn WallClock>,
    sums: Sums,
}

/// What the file has, a line of JSON: `{"day": "2026-12-24", "today_usd": 0.42, "month_usd": 7.1}`. The
/// month is the day's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    pub day: String,
    pub today_usd: f64,
    pub month_usd: f64,
}

/// It says nothing about how a session works.
impl PartialEq for Spent {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for Spent {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.so_far().fmt(to)
    }
}

impl Spent {
    /// All that is spent goes into the sums in `file`, whose days are those of `clock`. `by_day`: the
    /// budget counts what they have of today, also from the sessions before; else this session alone.
    pub fn kept(file: PathBuf, clock: Arc<dyn WallClock>, by_day: bool) -> Self {
        let kept = Kept {
            sums: Sums::read(&file, &*clock),
            file,
            clock,
        };
        Self(Arc::new(Mutex::new(Counted {
            session: 0.0,
            kept: Some(kept),
            by_day,
        })))
    }

    pub fn so_far(&self) -> f64 {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let by_day = all.by_day;
        match &mut all.kept {
            Some(kept) if by_day => {
                kept.sums.come_to(&*kept.clock);
                kept.sums.today_usd
            }
            _ => all.session,
        }
    }

    pub(crate) fn add(&self, usd: f64) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.session += usd;
        let Some(kept) = &mut all.kept else {
            return;
        };
        kept.sums.come_to(&*kept.clock);
        // Another session of the same day may have added something: a second program.
        let there = Sums::read(&kept.file, &*kept.clock);
        if there.month_usd > kept.sums.month_usd {
            kept.sums = there;
        }
        kept.sums.today_usd += usd;
        kept.sums.month_usd += usd;
        // Sums that cannot be written are counted here all the same.
        let _ = crate::classes::files::write(&kept.file, &format!("{}\n", json!(kept.sums)));
    }
}

impl Sums {
    /// What `file` has, as of the day it is now; nothing where it is not there or does not read.
    pub fn read(file: &Path, clock: &dyn WallClock) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let mut sums: Self = serde_json::from_str(&text).unwrap_or_default();
        sums.come_to(clock);
        sums
    }

    /// Of another day nothing is spent yet, nor of another month.
    fn come_to(&mut self, clock: &dyn WallClock) {
        let now = clock.local();
        let today = now.split_whitespace().next().unwrap_or_default();
        if self.day == today {
            return;
        }
        // `2026-12` of `2026-12-24`.
        let month = |day: &str| day.rsplit_once('-').map(|(month, _)| month.to_owned());
        if month(&self.day) != month(today) {
            self.month_usd = 0.0;
        }
        self.today_usd = 0.0;
        self.day = today.to_owned();
    }
}

/// The most each request out can cost, by its number: held from before it is made until what it
/// did cost is known, so that several at once cannot together spend more than is left.
pub struct Purse {
    limit: Option<f64>,
    held: HashMap<u64, Option<f64>>,
}

impl Purse {
    pub fn new(limit: Option<f64>) -> Self {
        Self {
            limit,
            held: HashMap::new(),
        }
    }

    /// Whether a request that costs `most` at most fits beside those out and what is `spent`. One
    /// whose model has no prices is not counted: whatever is left does for it.
    pub fn fits(&self, spent: f64, most: Option<f64>) -> bool {
        let most = most.unwrap_or(0.0);
        self.limit
            .is_none_or(|limit| spent < limit && spent + self.held() + most <= limit)
    }

    /// What is held in all.
    pub fn held(&self) -> f64 {
        self.held.values().flatten().sum()
    }

    pub fn hold(&mut self, request: u64, most: Option<f64>) {
        self.held.insert(request, most);
    }

    /// What is held for the request `from` is held for the request `to` from now on.
    pub fn pass(&mut self, from: u64, to: u64) {
        if let Some(most) = self.held.remove(&from) {
            self.held.insert(to, most);
        }
    }

    /// The request is over, or broken off.
    pub fn settle(&mut self, request: u64) {
        self.held.remove(&request);
    }
}
