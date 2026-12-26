//! A question a member puts to a model without giving it work.

use std::sync::Arc;

use bytes::Bytes;
use ra_model::in_a_word;

use crate::ability::{Ability, Answer, AskConfig, Inquiry, Kind, Question, Said, Words};
use crate::prompt;

/// The longest answer: a word or a name, and the reason in a few words.
const ANSWER_TOKENS: u32 = 40;

/// Who is asked.
#[derive(Clone)]
pub enum Whom {
    /// The session's model of this name. A decision model is asked as one.
    Model(String),
    /// Those a configuration names, by the rule it has for them; for one that is late it is as if
    /// it had not been asked.
    Asked(AskConfig),
    /// Several that vote ([`crate::ability::Votes`]), say, of what [`super::Cx::ability`] gives.
    Ability(Arc<dyn Ability>),
}

impl From<&str> for Whom {
    fn from(name: &str) -> Self {
        Whom::Model(name.into())
    }
}

impl From<&String> for Whom {
    fn from(name: &String) -> Self {
        Whom::Model(name.clone())
    }
}

impl From<&AskConfig> for Whom {
    fn from(asked: &AskConfig) -> Self {
        Whom::Asked(asked.clone())
    }
}

impl From<Arc<dyn Ability>> for Whom {
    fn from(ability: Arc<dyn Ability>) -> Self {
        Whom::Ability(ability)
    }
}

impl From<&Arc<dyn Ability>> for Whom {
    fn from(ability: &Arc<dyn Ability>) -> Self {
        Whom::Ability(ability.clone())
    }
}

/// A question about a picture of the screen. Text alone asks for a yes or a no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    text: String,
    /// Each one's name, and what it stands for; none for a yes or a no.
    choices: Vec<(String, String)>,
}

impl Query {
    /// Which of `choices`, two at least: each one's name, and what it stands for.
    pub fn which<N: Into<String>, W: Into<String>>(
        text: impl Into<String>,
        choices: impl IntoIterator<Item = (N, W)>,
    ) -> Self {
        let choices = choices.into_iter().map(|(n, w)| (n.into(), w.into()));
        Self {
            text: text.into(),
            choices: choices.collect(),
        }
    }

    pub(crate) fn about(self, pictures: Vec<Bytes>) -> Inquiry {
        let Self { text, choices } = self;
        let mut in_words = format!("{text}\n");
        for (name, what) in &choices {
            in_words.push_str(&format!("  {name}: {what}\n"));
        }
        let names: Vec<String> = choices.iter().map(|(name, _)| name.clone()).collect();
        let (system, kind) = match choices.is_empty() {
            true => (prompt::JUDGE, Kind::YesNo),
            false => (prompt::CHOOSE, Kind::Choice(choices)),
        };
        Inquiry {
            about: String::new(),
            pictures,
            questions: vec![Question {
                name: "answer".into(),
                picture: 0,
                text,
                kind,
            }],
            words: Words {
                system: system.into(),
                text: in_words,
                max_output_tokens: ANSWER_TOKENS,
                read: Arc::new(move |reply, _| match names.is_empty() {
                    true => {
                        let (verdict, why) = in_a_word(reply);
                        Answer::new(Said::Is(verdict), why)
                    }
                    false => chosen(&names, reply),
                }),
            },
        }
    }
}

/// The one of `names` the reply begins with, whatever its case, and the reason after it.
fn chosen(names: &[String], reply: &str) -> Answer {
    let marks = |c: char| c.is_whitespace() || "`*\":,-.;".contains(c);
    let reply = reply.trim_start_matches(marks);
    let begins = |name: &&String| {
        let end = reply.char_indices().nth(name.chars().count());
        let (head, rest) = reply.split_at(end.map_or(reply.len(), |(at, _)| at));
        head.to_lowercase() == name.to_lowercase() && !rest.starts_with(char::is_alphanumeric)
    };
    // `save as` before `save`.
    let Some(name) = names.iter().filter(begins).max_by_key(|name| name.len()) else {
        return Answer::new(Said::Nothing, reply.trim_end());
    };
    let why: String = reply.chars().skip(name.chars().count()).collect();
    let choice = name.clone();
    let likely = Vec::new();
    Answer::new(Said::Chosen { choice, likely }, why.trim_matches(marks))
}

impl From<&str> for Query {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl From<&String> for Query {
    fn from(text: &String) -> Self {
        text.clone().into()
    }
}

impl From<String> for Query {
    fn from(text: String) -> Self {
        Self {
            text,
            choices: Vec::new(),
        }
    }
}
