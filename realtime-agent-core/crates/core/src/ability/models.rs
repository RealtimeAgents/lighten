//! One model asked: in words, or with typed questions.

use std::sync::Arc;

use futures_util::StreamExt;
use ra_model::{self as model, Answering, Event, Model, Questions, Stop, Thresholds, Told};

use super::{Ability, Answer, AskCx, Asking, Bill, Heard, Inquiry, Kind, NoAnswer, Read, Said};
use super::{Question, parts};

/// A model asked in words: it answers the first question.
pub struct Chat {
    model: Arc<dyn Model>,
    /// What it is told after the asker's own instructions.
    instruction: Option<String>,
    pointing: bool,
}

impl Chat {
    pub fn new(model: Arc<dyn Model>) -> Self {
        Self {
            model,
            instruction: None,
            pointing: false,
        }
    }

    /// As an agent is asked: with its own instruction.
    pub fn told(model: Arc<dyn Model>, instruction: Option<String>) -> Self {
        Self {
            instruction,
            ..Self::new(model)
        }
    }

    /// Asked for points alone ([`Model::point`]).
    pub fn pointing(model: Arc<dyn Model>) -> Self {
        Self {
            pointing: true,
            ..Self::new(model)
        }
    }
}

impl Ability for Chat {
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill> {
        bill(&*self.model, inquiry)
    }

    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking {
        let mut request = inquiry.request();
        if let Some(instruction) = &self.instruction {
            request.system.push('\n');
            request.system.push_str(instruction);
        }
        let reply = match self.pointing {
            true => self.model.point(request),
            false => self.model.stream(request),
        };
        let reply = Box::pin(reply.map(|item| item.map(Told::Event)));
        let count = inquiry.questions.len();
        read(cx, reply, move |text, stop, _| {
            said(&inquiry.words.read, text, stop, count)
        })
    }
}

/// A decision model, asked the questions as they are; it gives no points. A model that answers in
/// words, put in its place, is asked as [`Chat`] asks it.
pub struct Typed {
    pub model: Arc<dyn Model>,
    /// What makes a yes, a no or neither of how likely a yes is.
    pub thresholds: Thresholds,
}

impl Ability for Typed {
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill> {
        bill(&*self.model, inquiry)
    }

    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking {
        let several = inquiry.pictures.len() > 1;
        let asked = (inquiry.questions.iter()).filter_map(|question| typed(question, several));
        let reply = self.model.ask(Questions {
            evidence: parts(&inquiry.about, &inquiry.pictures),
            questions: asked.collect(),
            words: inquiry.request(),
        });
        let thresholds = self.thresholds;
        read(cx, reply, move |text, stop, given| {
            if matches!(given.first(), Some(model::Answer::Said { .. })) {
                return said(&inquiry.words.read, text, stop, inquiry.questions.len());
            }
            let mut given = given.into_iter();
            let answers = inquiry.questions.iter().map(|question| {
                let given = match question.kind {
                    Kind::Point { .. } => None,
                    _ => given.next(),
                };
                answer(given.unwrap_or(model::Answer::Missing), thresholds)
            });
            answers.collect()
        })
    }
}

fn bill(model: &dyn Model, inquiry: &Inquiry) -> Vec<Bill> {
    vec![Bill {
        model: model.name().to_string(),
        most: model.prices().map(|prices| inquiry.most(prices)),
    }]
}

/// The answers of a reply in words, to so many questions.
fn said(read: &Read, text: &str, stop: Stop, questions: usize) -> Vec<Answer> {
    let mut answers = vec![Answer::new(Said::Nothing, ""); questions];
    answers[0] = read(text, stop);
    answers
}

/// A question as a decision model is asked it; with `several` pictures it says which it is about.
fn typed(question: &Question, several: bool) -> Option<model::Question> {
    let kind = match &question.kind {
        Kind::YesNo => model::Kind::Predicate,
        Kind::Choice(choices) => model::Kind::Choice(choices.clone()),
        Kind::Score(levels) => model::Kind::Score(levels.clone()),
        Kind::Point { .. } => return None,
    };
    let text = match several {
        true => format!("About picture {}: {}", question.picture + 1, question.text),
        false => question.text.clone(),
    };
    let name = question.name.clone();
    Some(model::Question { name, text, kind })
}

fn answer(given: model::Answer, thresholds: Thresholds) -> Answer {
    let (said, sure) = match given {
        model::Answer::Likely(yes) => (Said::Is(thresholds.verdict(yes)), Some(yes)),
        model::Answer::Said { verdict, .. } => (Said::Is(verdict), None),
        model::Answer::Choice {
            choice,
            probabilities: likely,
            confidence,
        } => {
            let sure = likely.iter().find(|(name, _)| *name == choice);
            let sure = sure.map(|(_, likely)| *likely).or(confidence);
            (Said::Chosen { choice, likely }, sure)
        }
        model::Answer::Score {
            score,
            probabilities: likely,
            confidence,
        } => (Said::Scored { score, likely }, confidence),
        model::Answer::Refused => (Said::Declined, None),
        model::Answer::Missing => (Said::Nothing, None),
    };
    Answer {
        sure,
        ..Answer::new(said, "")
    }
}

/// Reads one reply to its end; `answers` makes the answers of its text, its end and what a decision
/// model answered.
fn read(
    cx: AskCx,
    mut reply: Answering,
    answers: impl FnOnce(&str, Stop, Vec<model::Answer>) -> Vec<Answer> + Send + 'static,
) -> Asking {
    Box::pin(async move {
        let (mut text, mut given) = (String::new(), Vec::new());
        let over = loop {
            match reply.next().await {
                Some(Ok(Told::Event(Event::Sent { at }))) => cx.tell(Heard::Sent(at)),
                Some(Ok(Told::Event(Event::FirstByte { at }))) => cx.tell(Heard::FirstByte(at)),
                Some(Ok(Told::Event(Event::Text { delta, .. }))) => {
                    if text.is_empty() {
                        cx.tell(Heard::FirstText);
                    }
                    text.push_str(&delta);
                }
                Some(Ok(Told::Answers(answers))) => given = answers,
                Some(Ok(Told::Event(Event::End { at, stop, usage }))) => {
                    break Ok((at, stop, usage));
                }
                Some(Err(error)) => break Err(error),
                None => break Err(crate::session::unended()),
            }
        };
        let answered = match &over {
            Ok((_, stop, _)) => Ok(answers(&text, *stop, given)),
            Err(error) => Err(NoAnswer::Failed(error.clone())),
        };
        cx.tell(Heard::Over(text, over));
        // Whoever waits for the answers need not wait for the stream to close, and closed it must
        // be, not dropped: a connection is used again only then.
        tokio::spawn(async move { while reply.next().await.is_some() {} });
        answered
    })
}
