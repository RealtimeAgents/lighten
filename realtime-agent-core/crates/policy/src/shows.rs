//! How a policy stands, for the user who looks on, on one line: in its own words, which know what it
//! is about (`show` of a tick), and beside them what the engine counts by itself. A policy that says
//! nothing of the kind still has its rounds and its scores.

use serde::{Deserialize, Serialize};

use crate::Engine;

/// The longest its line may be, in characters.
const MOST_SHOWN: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shows {
    /// The policy's own line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    /// How many of its texts there were so far, one gone back to not counted again ([`Engine::version`]).
    pub version: u64,
    /// The round it plays, from 1, once one was over; and of those that are over, and had a score,
    /// the last, the mean and the best.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean: Option<f64>,
    /// The best score, in a round that is over or in this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<f64>,
    /// The score of the round under way so far, or of all of it when it has no rounds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// A policy's own words as its line has them.
pub(crate) fn line(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(MOST_SHOWN) {
        Some((at, _)) => format!("{}…", one[..at].trim_end()),
        None => one,
    }
}

/// To a tenth, as it is told.
pub(crate) fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub(crate) fn mean(scores: &[f64]) -> f64 {
    scores.iter().sum::<f64>() / scores.len() as f64
}

impl Engine {
    pub fn shows(&self) -> Shows {
        let over = &self.rounds.over;
        let scores: Vec<f64> = over.iter().filter_map(|round| round.score).collect();
        let now = self.rounds.so_far();
        Shows {
            show: self.shown.clone(),
            version: self.version(self.revision()),
            round: (self.rounds.ended > 0).then_some(self.rounds.ended + 1),
            last: scores.last().copied(),
            mean: (!scores.is_empty()).then(|| tenth(mean(&scores))),
            best: scores.iter().copied().chain(now).reduce(f64::max),
            score: now.or(self.score),
        }
    }

    /// Which of its policy's texts the revision `revision` is, from 1, for the user: a change that did
    /// not go in took a number too, and one gone back to took another.
    pub fn version(&self, revision: u64) -> u64 {
        let Some(source) = self.sources.get(&revision) else {
            return 0;
        };
        let mut texts: Vec<&String> = Vec::new();
        for text in self.sources.values() {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        let at = texts.iter().position(|text| *text == source);
        at.expect("it is one of them") as u64 + 1
    }

    /// The first revision with the source of this one: what its rounds are counted under
    /// ([`crate::Round::by`]).
    pub fn first_of(&self, revision: u64) -> u64 {
        let source = self.sources.get(&revision);
        let same = self.sources.iter().find(|(_, one)| Some(*one) == source);
        same.map_or(revision, |(first, _)| *first)
    }

    /// What each round that is over scored, and by which revision it was played, the oldest first; none
    /// that it was held in.
    pub fn scored(&self) -> impl Iterator<Item = (u64, f64)> {
        let over = self.rounds.over.iter().filter(|round| !round.held);
        over.filter_map(|round| Some((round.by, round.score?)))
    }

    /// The rounds that are over, the oldest first: the last ones, when there were very many.
    pub fn rounds(&self) -> impl Iterator<Item = &crate::Round> {
        self.rounds.over.iter()
    }

    /// How many rounds are over.
    pub fn ended(&self) -> u64 {
        self.rounds.ended
    }
}
