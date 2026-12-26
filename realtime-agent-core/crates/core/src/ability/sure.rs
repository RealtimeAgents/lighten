//! One of several, taken only from a model that is sure of it.

use std::sync::Arc;

use ra_model::Verdict;

use super::{Ability, Answer, AskCx, Asking, Bill, Inquiry, Read, Said};

/// Makes an unsure answer of a choice its model is less sure of than `least`, or does not say how
/// sure it is of. So a vote counts only when it is a sure one.
pub struct Sure {
    pub of: Arc<dyn Ability>,
    pub least: f64,
}

impl Ability for Sure {
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill> {
        self.of.bills(inquiry)
    }

    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking {
        let least = self.least;
        let asking = self.of.ask(cx, inquiry);
        Box::pin(async move {
            let mut answers = asking.await?;
            for answer in &mut answers {
                if let Said::Chosen { choice, .. } = &answer.said
                    && answer.sure.is_none_or(|sure| sure < least)
                {
                    let why = match answer.why.as_str() {
                        "" => String::new(),
                        why => format!(": {why}"),
                    };
                    answer.why = format!("leaned to {choice}{why}");
                    answer.said = Said::Is(Verdict::Unsure);
                }
            }
            Ok(answers)
        })
    }
}

/// Reads a choice of one of `names` as [`HOW`] has it written.
pub(crate) fn choice(names: Vec<String>) -> Read {
    Arc::new(move |text, _| {
        let word = |text: &str| -> (String, String) {
            let text = text.trim_start();
            let end = text.find(char::is_whitespace).unwrap_or(text.len());
            let bare = text[..end].trim_matches(|c: char| !c.is_alphanumeric());
            (bare.to_lowercase(), text[end..].trim().to_string())
        };
        let (first, rest) = word(text);
        let Some(choice) = names.iter().find(|name| name.to_lowercase() == first) else {
            return Answer::new(Said::Nothing, text.trim());
        };
        let (second, after) = word(&rest);
        let sure = second
            .parse()
            .ok()
            .filter(|sure| (0.0..=1.0).contains(sure));
        let said = Said::Chosen {
            choice: choice.clone(),
            likely: Vec::new(),
        };
        Answer {
            sure,
            ..Answer::new(said, if sure.is_some() { after } else { rest })
        }
    })
}

/// How a model that answers in words is told to write its choice, after what it is to begin with.
pub(crate) const HOW: &str = "then how sure you are, from 0 to 1, then why in a few words, as in";
