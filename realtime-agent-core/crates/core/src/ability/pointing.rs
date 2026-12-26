//! A model that says where something is on a picture. Every one writes a place its own way: in the
//! pixels of the picture it was sent, on a scale of its own, in the form it was trained on. Here each
//! is asked and read in its own way, and what comes out is a point in the picture's pixels, whoever
//! asks and whenever: for a target that nothing else finds (`session/action/locate.rs`), before every click,
//! or because another model wants to know (`session/checks/evidence.rs`).

use std::sync::Arc;

use bytes::Bytes;
use ra_commands::Points;
use ra_model::{Model, Stop, Verdict};
use ra_protocol::Point;
use regex_lite::Regex;

use super::{Ability, Answer, AskCx, Asking, Bill, Chat, Inquiry, Kind, Question, Said, Words};
use crate::{PointerConfig, prompt};

/// The answer: a point, in the words of the model's own form at most, or `none`.
const ANSWER_TOKENS: u32 = 64;
/// How it is read when the configuration does not say.
const FIRST_TWO_NUMBERS: &str = r"(?<x>\d+(?:\.\d+)?)\D+(?<y>\d+(?:\.\d+)?)";

pub struct Pointing {
    model: Chat,
    form: Form,
}

/// How a model is asked where something is, and how its answer is read.
#[derive(Clone)]
struct Form {
    points: Points,
    ask: Option<String>,
    answer: Regex,
}

impl Pointing {
    /// `how` names the model for the configuration; this is that one.
    pub fn new(model: Arc<dyn Model>, how: &PointerConfig) -> Result<Self, String> {
        let form = Form::of(how)?;
        Ok(Self {
            model: Chat::pointing(model),
            form,
        })
    }

    /// What it wrote about a picture of this size.
    pub(crate) fn read(&self, text: &str, stop: Stop, image: [u32; 2]) -> Answer {
        self.form.read(text, stop, image)
    }

    /// The question in its own words, with how it is read.
    fn put(&self, mut inquiry: Inquiry) -> Inquiry {
        if let [Question { text, kind, .. }, ..] = &inquiry.questions[..]
            && let Kind::Point { image } = kind
        {
            inquiry.words = self.form.words(text, *image);
        }
        inquiry
    }
}

impl Ability for Pointing {
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill> {
        self.model.bills(&self.put(inquiry.clone()))
    }

    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking {
        self.model.ask(cx, self.put(inquiry))
    }
}

impl Inquiry {
    /// Where `target` is on a picture of the size `image`. A model whose own way is not known is asked
    /// for pixels.
    pub fn point(target: &str, picture: Bytes, image: [u32; 2]) -> Self {
        let form = Form {
            points: Points::Pixels,
            ask: None,
            answer: Regex::new(FIRST_TWO_NUMBERS).expect("it is one"),
        };
        let words = form.words(target, image);
        let mut inquiry = Self::in_words(Kind::Point { image }, picture, words);
        inquiry.questions[0].text = target.into();
        inquiry
    }
}

impl Form {
    fn of(how: &PointerConfig) -> Result<Self, String> {
        let asks_for = |ask: &String| ask.contains("{target}");
        if !how.ask.as_ref().is_none_or(asks_for) {
            return Err(
                "the pointing model's `ask` has no `{target}`: it would not say what to find"
                    .into(),
            );
        }
        let answer = how.answer.as_deref().unwrap_or(FIRST_TWO_NUMBERS);
        let answer = Regex::new(answer).map_err(|error| {
            format!("the pointing model's `answer` is not a regular expression: {error}")
        })?;
        let has = |name: &&str| answer.capture_names().flatten().any(|group| group == *name);
        if !["x", "y"].iter().all(has) {
            return Err(format!(
                "the pointing model's `answer` needs groups `x` and `y`, as in \
                 `{FIRST_TWO_NUMBERS}`"
            ));
        }
        Ok(Self {
            points: crate::session::points(how.points),
            ask: how.ask.clone(),
            answer,
        })
    }

    fn words(&self, target: &str, image: [u32; 2]) -> Words {
        let (system, text) = match &self.ask {
            Some(ask) => (
                String::new(),
                prompt::pointer_asked(ask, target, self.points.told(image)),
            ),
            None => (
                prompt::POINTER.to_string(),
                prompt::pointer_question(target, image, self.points),
            ),
        };
        let form = self.clone();
        Words {
            system,
            text,
            max_output_tokens: ANSWER_TOKENS,
            read: Arc::new(move |text, stop| form.read(text, stop, image)),
        }
    }

    fn read(&self, text: &str, stop: Stop, image: [u32; 2]) -> Answer {
        let seen = match stop {
            Stop::Complete => self.sighting(text, image),
            _ => Err(()),
        };
        let said = match seen {
            Ok(Some(at)) => Said::At(at),
            Ok(None) => Said::Is(Verdict::No),
            Err(()) => Said::Nothing,
        };
        Answer::new(said, "")
    }

    /// `none`, or the point that is found in the answer, in the points the model writes, which must lie
    /// on the picture. Anything else does not read.
    fn sighting(&self, answer: &str, image: [u32; 2]) -> Result<Option<Point>, ()> {
        let text = answer.trim().trim_matches(['`', '*', '"']).to_lowercase();
        if text.starts_with("none") || text.starts_with("not ") {
            return Ok(None);
        }
        let found = self.answer.captures(answer).ok_or(())?;
        let number = |group| -> Result<f64, ()> {
            let text = found.name(group).ok_or(())?.as_str();
            text.parse().map_err(|_| ())
        };
        let (x, y) = (number("x")?, number("y")?);
        let [width, height] = image.map(f64::from);
        let [right, bottom] = self.points.extent(image);
        let point = [x * (width / right), y * (height / bottom)];
        if !(0.0..width).contains(&point[0]) || !(0.0..height).contains(&point[1]) {
            return Err(());
        }
        Ok(Some(point))
    }
}
