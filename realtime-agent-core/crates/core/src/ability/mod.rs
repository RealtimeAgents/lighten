//! One entrance for a question to a model: pictures and questions about them go in, an answer to
//! each comes out.
//!
//! Whoever asks says what is asked ([`Inquiry`]) and does what follows from the answers. An
//! [`Ability`] puts the questions: to a chat model ([`Chat`]), to a decision model ([`Typed`]), or
//! to several at once whose votes are counted ([`Votes`]), or to one that points, in its own way
//! ([`Pointing`]); of one that is to choose, only a sure
//! choice is taken ([`Sure`]). A configuration names them with an [`AskConfig`]. What becomes of
//! each request on its way is told to the [`AskCx`] that goes with it. The session's is in
//! `session/checks/asks.rs`, where a question is timed out, broken off, paid for and recorded.

mod asked;
mod models;
mod pointing;
mod purse;
mod sure;
mod votes;

use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use ra_model::{Error, Part, Prices, Request, Role, Stop, Turn, Usage, Verdict};
use ra_protocol::Point;
use tokio::time::Instant;

pub use asked::AskConfig;
pub use models::{Chat, Typed};
pub use pointing::Pointing;
pub use purse::{Purse, Spent, Sums};
pub use sure::Sure;
pub(crate) use sure::{HOW, choice};
pub use votes::Votes;

/// Answers questions about pictures.
pub trait Ability: Send + Sync {
    /// The requests [`Ability::ask`] makes for `inquiry`, in their order.
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill>;

    /// Puts the questions, all of them in each request. The requests are made before this returns;
    /// the answers come with the future, one to each question in the questions' order. Dropping it
    /// breaks the requests off.
    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking;
}

pub type Asking = Pin<Box<dyn Future<Output = Result<Vec<Answer>, NoAnswer>> + Send>>;

/// One request of an [`Ability`]'s.
pub struct Bill {
    /// The name records use for the model it goes to.
    pub model: String,
    /// The most it can cost, in dollars; `None` for a model without prices.
    pub most: Option<f64>,
}

/// What is asked. A question's number is its place in the list.
#[derive(Clone)]
pub struct Inquiry {
    /// What goes with the pictures for a model that takes the questions as they are.
    pub about: String,
    pub pictures: Vec<Bytes>,
    /// One at least.
    pub questions: Vec<Question>,
    /// How a model that answers in words is asked them instead.
    pub words: Words,
}

#[derive(Clone)]
pub struct Question {
    /// What a decision model's reply has its answer by.
    pub name: String,
    /// The picture it is about, by its place in the list.
    pub picture: usize,
    pub text: String,
    pub kind: Kind,
}

#[derive(Clone)]
pub enum Kind {
    YesNo,
    /// One of these, two at least: each one's name, and what it stands for.
    Choice(Vec<(String, String)>),
    /// A place on a scale: its levels in words, the lowest first, two at least.
    Score(Vec<String>),
    /// Where on the picture, in its pixels: `image` is its size. The question's text is what to find, and
    /// [`Pointing`] asks for it the model's own way.
    Point {
        image: [u32; 2],
    },
}

/// A request in the asker's own words, and how the reply to it is read.
#[derive(Clone)]
pub struct Words {
    pub system: String,
    pub text: String,
    pub max_output_tokens: u32,
    /// What the reply answers to the first question.
    pub read: Read,
}

pub type Read = Arc<dyn Fn(&str, Stop) -> Answer + Send + Sync>;

/// The answer to one question.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub said: Said,
    /// How sure the model is, from 0 to 1, when it says: of a yes, a no or neither how likely a
    /// yes is, of a choice how likely that one is.
    pub sure: Option<f64>,
    /// Why, in the model's words; empty when it gave no reason.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// Yes or no, or to any question that the model is not sure. A no to [`Kind::Point`]: it is
    /// not there.
    Is(Verdict),
    /// One of a [`Kind::Choice`], and how likely each is, in the question's order; empty when the
    /// model does not say.
    Chosen {
        choice: String,
        likely: Vec<(String, f64)>,
    },
    /// The levels' numbers, from 0, weighted by how likely each is, and how likely each is.
    Scored {
        score: f64,
        likely: Vec<f64>,
    },
    At(Point),
    /// The model declined to answer.
    Declined,
    /// The reply has no answer to it.
    Nothing,
}

impl Answer {
    pub fn new(said: Said, why: impl Into<String>) -> Self {
        let (sure, why) = (None, why.into());
        Self { said, sure, why }
    }

    /// Whether it is a vote for what is asked: a yes, or one that says which, how much or where.
    pub fn is_for(&self) -> bool {
        !matches!(
            self.said,
            Said::Is(Verdict::No | Verdict::Unsure) | Said::Declined | Said::Nothing
        )
    }
}

/// Why there are no answers at all.
#[derive(Debug, Clone, PartialEq)]
pub enum NoAnswer {
    Failed(Error),
    /// Not within the time it had.
    Late,
}

/// What becomes of a request on its way.
pub enum Heard {
    Sent(Instant),
    FirstByte(Instant),
    /// The first piece of what the model writes.
    FirstText,
    /// It is over: what the model wrote, and its end.
    Over(String, Result<End, Error>),
}

pub type End = (Instant, Stop, Option<Usage>);

/// What goes with a question: whom to tell what becomes of its requests, each by its number.
#[derive(Clone)]
pub struct AskCx {
    first: usize,
    tell: Arc<dyn Fn(usize, Heard) + Send + Sync>,
}

impl AskCx {
    pub fn new(tell: impl Fn(usize, Heard) + Send + Sync + 'static) -> Self {
        Self {
            first: 0,
            tell: Arc::new(tell),
        }
    }

    /// For the requests after the first `n`.
    fn after(&self, n: usize) -> Self {
        Self {
            first: self.first + n,
            tell: self.tell.clone(),
        }
    }

    fn tell(&self, heard: Heard) {
        (self.tell)(self.first, heard);
    }
}

impl Inquiry {
    /// One question about one picture, for a model that is asked in words.
    pub fn in_words(kind: Kind, picture: Bytes, words: Words) -> Self {
        Self {
            about: String::new(),
            pictures: vec![picture],
            questions: vec![Question {
                name: String::new(),
                picture: 0,
                text: String::new(),
                kind,
            }],
            words,
        }
    }

    /// The request to a model that answers in words.
    fn request(&self) -> Request {
        Request {
            system: self.words.system.clone(),
            turns: vec![Turn {
                role: Role::User,
                parts: parts(&self.words.text, &self.pictures),
            }],
            max_output_tokens: self.words.max_output_tokens,
            effort: None,
        }
    }

    /// The most a request with it can cost, in either form. A token is a byte of text at least,
    /// and a picture is taken as [`PICTURE`] of them.
    fn most(&self, prices: Prices) -> f64 {
        let asked = self.questions.iter().map(|question| {
            let kind = match &question.kind {
                Kind::YesNo | Kind::Point { .. } => 0,
                Kind::Choice(choices) => choices.iter().map(|(a, b)| a.len() + b.len()).sum(),
                Kind::Score(levels) => levels.iter().map(String::len).sum(),
            };
            question.name.len() + question.text.len() + kind
        });
        let typed = self.about.len() + asked.sum::<usize>();
        let text = typed.max(self.words.system.len() + self.words.text.len());
        let input = (text + self.pictures.len() * PICTURE) as f64;
        (input * prices.input + f64::from(self.words.max_output_tokens) * prices.output) / 1e6
    }
}

/// What a picture is counted as before its request is made: a token for every 16x16 pixels of a
/// frame at its largest, 1568 a side (`capture.max_image`).
const PICTURE: usize = 98 * 98;

fn parts(text: &str, pictures: &[Bytes]) -> Vec<Part> {
    let pictures = pictures.iter().cloned().map(Part::Jpeg);
    std::iter::once(Part::Text(text.to_string()))
        .chain(pictures)
        .collect()
}
