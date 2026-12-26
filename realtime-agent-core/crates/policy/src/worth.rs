//! What each revision of a policy is worth, by all the rounds there were. One round says little: the scores
//! of one and the same policy scatter widely, and of many revisions with two rounds each there is always one
//! that had luck. Held against the mean of that one, whatever comes after it looks worse, and is taken back
//! with what it was right about.
//!
//! But a revision is made from another one, mostly by a change of a few lines, so the two are worth about the
//! same until their rounds say otherwise. All revisions are taken together: each is worth what explains
//! best, over all of them, what every round scored and that each differs little from the one it was made
//! from. How much a round scatters, and how much a change makes beside that, follows from the rounds too. So
//! nothing needs to be known of what is scored: points of a game that go from 2 to 40 with one policy, or a
//! thousand less the milliseconds, which hardly scatter.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::Engine;

/// How much a change may make, in what one round scatters, and how likely that is before anything was
/// played: mostly it is little. Each is gone through and counts by how well it explains the rounds.
const STEPS: [(f64, f64); 6] = [
    (0.25, 1.0),
    (0.5, 2.0),
    (1.0, 1.0),
    (2.0, 0.5),
    (4.0, 0.25),
    (8.0, 0.125),
];

/// What one revision is worth, in the scores of its policy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Worth {
    pub score: f64,
    /// By so much it may well be more or less.
    pub error: f64,
    /// How sure it is that it is worth more than the revision that is in, from 0 to 1.
    pub better: f64,
    /// How many rounds it played.
    pub rounds: usize,
}

/// `rounds`: by which revision each was played, and its score; `made_from`: which one each was made from.
/// Told are those that played, and `now`, the one that is in.
pub(crate) fn worth(
    rounds: &[(u64, f64)],
    made_from: &BTreeMap<u64, u64>,
    now: u64,
) -> BTreeMap<u64, Worth> {
    let Some((_, first)) = rounds.first() else {
        return BTreeMap::new();
    };
    let told: BTreeSet<u64> = rounds.iter().map(|(by, _)| *by).chain([now]).collect();
    let played = |one: u64| rounds.iter().filter(|(by, _)| *by == one).count();
    // Rounds that were all alike say nothing of which is better.
    if rounds.iter().all(|(_, score)| score == first) {
        let alike = |one: &u64| {
            let (score, error, better) = (*first, 0.0, 0.5);
            let rounds = played(*one);
            (
                *one,
                Worth {
                    score,
                    error,
                    better,
                    rounds,
                },
            )
        };
        return told.iter().map(alike).collect();
    }
    // One that never played stands between two that did.
    let mut all = told.clone();
    for one in &told {
        let mut from = made_from.get(one);
        while let Some(one) = from.filter(|one| all.insert(**one)) {
            from = made_from.get(one);
        }
    }
    let at: BTreeMap<u64, usize> = all.iter().enumerate().map(|(at, one)| (*one, at)).collect();
    let mean = rounds.iter().map(|(_, score)| score).sum::<f64>() / rounds.len() as f64;
    let rounds: Vec<(usize, f64)> = (rounds.iter())
        .map(|(by, score)| (at[by], score - mean))
        .collect();
    let ties: Vec<(usize, usize)> = (made_from.iter())
        .filter_map(|(one, from)| Some((*at.get(one)?, *at.get(from)?)))
        .collect();
    let fits = STEPS.map(|(step, likely)| Fit::of(all.len(), &rounds, &ties, step, likely));
    let top = fits.iter().map(|fit| fit.likely).fold(f64::MIN, f64::max);
    let weights = fits.each_ref().map(|fit| (fit.likely - top).exp());
    let whole: f64 = weights.iter().sum();
    let over_all = |of: &dyn Fn(&Fit) -> f64| -> f64 {
        let each = fits.iter().zip(&weights);
        each.map(|(fit, weight)| of(fit) * weight / whole).sum()
    };
    let now = at[&now];
    let of = |one: &u64| {
        let i = at[one];
        let score = over_all(&|fit| fit.scores[i]);
        let apart = over_all(&|fit| fit.spread[i][i] + (fit.scores[i] - score).powi(2));
        let better = match i == now {
            true => 0.5,
            false => over_all(&|fit| fit.sure(i, now)),
        };
        let worth = Worth {
            score: mean + score,
            error: apart.sqrt(),
            better,
            rounds: played(*one),
        };
        (*one, worth)
    };
    told.iter().map(of).collect()
}

/// The least squares of all of it when a change makes so much: every round pulls its revision to its score,
/// and every tie two revisions to each other.
struct Fit {
    scores: Vec<f64>,
    /// How far they may be off, each with each.
    spread: Vec<Vec<f64>>,
    /// The logarithm of how likely the rounds are with it.
    likely: f64,
}

impl Fit {
    fn of(
        revisions: usize,
        rounds: &[(usize, f64)],
        ties: &[(usize, usize)],
        step: f64,
        likely: f64,
    ) -> Self {
        let tie = 1.0 / (step * step);
        let mut pulls = vec![vec![0.0; revisions]; revisions];
        let mut to = vec![0.0; revisions];
        // Next to nothing holds, at the mean of all, what neither played nor is tied to one that did.
        for (one, row) in pulls.iter_mut().enumerate() {
            row[one] = 1e-9;
        }
        for (by, score) in rounds {
            pulls[*by][*by] += 1.0;
            to[*by] += score;
        }
        for &(one, from) in ties {
            for (a, b) in [(one, from), (from, one)] {
                pulls[a][a] += tie;
                pulls[a][b] -= tie;
            }
        }
        let (mut spread, size) = inverse(pulls);
        let scores: Vec<f64> = (spread.iter())
            .map(|row| row.iter().zip(&to).map(|(a, b)| a * b).sum())
            .collect();
        let of_rounds = (rounds.iter()).map(|(by, score)| (score - scores[*by]).powi(2));
        let of_ties = (ties.iter()).map(|&(one, from)| tie * (scores[one] - scores[from]).powi(2));
        let off = (of_rounds.chain(of_ties).sum::<f64>()).max(f64::MIN_POSITIVE);
        // One number is free: what the first is worth.
        let free = (rounds.len() - 1) as f64;
        for value in spread.iter_mut().flatten() {
            *value *= off / free;
        }
        Self {
            scores,
            spread,
            likely: likely.ln()
                - free / 2.0 * off.ln()
                - ties.len() as f64 * step.ln()
                - size / 2.0,
        }
    }

    /// How sure it is that the one is worth more than the other.
    fn sure(&self, one: usize, other: usize) -> f64 {
        let own = self.spread[one][one] + self.spread[other][other];
        let apart = (own - 2.0 * self.spread[one][other]).max(f64::MIN_POSITIVE);
        below((self.scores[one] - self.scores[other]) / apart.sqrt())
    }
}

/// The share of a normal distribution below so many standard deviations (Bowling and others, 2009; off
/// by 0.0002 at most).
fn below(z: f64) -> f64 {
    1.0 / (1.0 + (-1.5976 * z - 0.07056 * z.powi(3)).exp())
}

/// By Gauss and Jordan, with the logarithm of the determinant. What it is given has the most on its
/// diagonal, so no row needs to change places.
fn inverse(mut of: Vec<Vec<f64>>) -> (Vec<Vec<f64>>, f64) {
    let n = of.len();
    let mut size = 0.0;
    let mut out = vec![vec![0.0; n]; n];
    for (at, row) in out.iter_mut().enumerate() {
        row[at] = 1.0;
    }
    for at in 0..n {
        let by = of[at][at];
        size += by.ln();
        for value in of[at].iter_mut().chain(&mut out[at]) {
            *value /= by;
        }
        let (row, made) = (of[at].clone(), out[at].clone());
        for other in (0..n).filter(|other| *other != at) {
            let times = of[other][at];
            let both = (of[other].iter_mut().zip(&row)).chain(out[other].iter_mut().zip(&made));
            for (value, own) in both {
                *value -= times * own;
            }
        }
    }
    (out, size)
}

impl Engine {
    /// What each revision that played a round is worth, and the one that is in.
    pub fn worth(&self) -> BTreeMap<u64, Worth> {
        let rounds: Vec<(u64, f64)> = self.scored().collect();
        worth(&rounds, &self.made_from, self.same_as)
    }
}
