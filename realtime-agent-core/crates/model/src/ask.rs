//! Typed questions, whatever model answers them ([`crate::Model::ask`]).
//!
//! A decision model is sent the evidence and the questions and answers each with a probability
//! (`decisions.rs`). Any other model is sent a request in words, and what it writes is read as
//! yes, no or unsure and the reason.

use std::pin::Pin;

use futures_core::Stream;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::{Error, Event, Part, Reply, Request};

/// Questions about the same evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct Questions {
    /// Text and pictures, in the order they are shown.
    pub evidence: Vec<Part>,
    /// One at least, each with a name of its own.
    pub questions: Vec<Question>,
    /// What a model that answers in words is sent instead of the two above, as it is. It puts
    /// the first question, to be answered with yes, no or unsure and then the reason.
    pub words: Request,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// What its answer is found by: letters, digits, `_`, `.` and `-`. No model is told it.
    pub name: String,
    pub text: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Yes or no.
    Predicate,
    /// One of these, two at least: each one's name, and what it stands for.
    Choice(Vec<(String, String)>),
    /// A place on a scale: its levels in words, the lowest first, two at least.
    Score(Vec<String>),
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// To a [`Kind::Predicate`]: how likely it is a yes, from 0 to 1.
    Likely(f64),
    /// Of a model that answers in words.
    Said { verdict: Verdict, reason: String },
    /// To a [`Kind::Choice`].
    Choice {
        choice: String,
        /// How likely each is, in the question's order; empty when the model does not say.
        probabilities: Vec<(String, f64)>,
        /// How far ahead of the others the choice is, from 0 to 1, as the model counts it.
        confidence: Option<f64>,
    },
    /// To a [`Kind::Score`]: the levels' numbers, from 0, weighted by how likely each is.
    Score {
        score: f64,
        probabilities: Vec<f64>,
        confidence: Option<f64>,
    },
    /// The model declined to answer this question.
    Refused,
    /// The reply has no answer to it.
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Yes,
    No,
    Unsure,
}

/// From where on a probability is a yes, and down to where a no; what lies between is unsure.
///
/// The defaults, 0.7 and 0.3, are the starting point TypeSafe's documentation gives for reading
/// an answer in these three ways. How likely a model says the same thing is differs from model
/// to model, so they are to be set anew for each on examples of one's own (`docs/extend/decisions.md`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Thresholds {
    pub yes: f64,
    pub no: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { yes: 0.7, no: 0.3 }
    }
}

impl Thresholds {
    pub fn verdict(&self, probability: f64) -> Verdict {
        if probability >= self.yes {
            Verdict::Yes
        } else if probability <= self.no {
            Verdict::No
        } else {
            Verdict::Unsure
        }
    }
}

/// One step of the reply to [`Questions`].
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// As in any reply; the text is what a model wrote that answers in words.
    Event(Event),
    /// An answer to each question, in their order: once, just before the reply's end. A model
    /// that answers in words answers the first only.
    Answers(Vec<Answer>),
}

/// The reply to [`Questions`], as [`Reply`] is to a request.
pub type Answering = Pin<Box<dyn Stream<Item = Result<Told, Error>> + Send>>;

/// `reply` as the answers to so many questions, the first of which it was asked in words.
pub(crate) fn in_words(mut reply: Reply, questions: usize) -> Answering {
    Box::pin(async_stream::stream! {
        let mut said = String::new();
        while let Some(item) = reply.next().await {
            match &item {
                Ok(Event::Text { delta, .. }) => said.push_str(delta),
                Ok(Event::End { .. }) => {
                    let mut answers = vec![Answer::Missing; questions];
                    let (verdict, reason) = in_a_word(&said);
                    answers[0] = Answer::Said { verdict, reason };
                    yield Ok(Told::Answers(answers));
                }
                _ => {}
            }
            yield item.map(Told::Event);
        }
    })
}

/// The answer a reply in words gives, and the reason: its first word says yes, no or unsure. A
/// reply that begins otherwise says nothing sure, and is taken as unsure, with all of it as the
/// reason.
pub fn in_a_word(reply: &str) -> (Verdict, String) {
    let reply = reply.trim().trim_start_matches(['`', '*', '"']);
    let (word, rest) = reply.split_at(
        reply
            .chars()
            .take_while(|c| c.is_alphabetic())
            .map(char::len_utf8)
            .sum(),
    );
    let verdict = match word.to_lowercase().as_str() {
        "yes" => Verdict::Yes,
        "no" => Verdict::No,
        "unsure" => Verdict::Unsure,
        _ => return (Verdict::Unsure, reply.to_string()),
    };
    let reason = rest
        .trim_start_matches(|c: char| c.is_whitespace() || "`*\":,-.;".contains(c))
        .trim_end()
        .to_string();
    (verdict, reason)
}
