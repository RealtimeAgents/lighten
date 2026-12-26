//! Several asked the same at once, whose votes are counted.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use ra_model::Verdict;

use super::{Ability, Answer, AskCx, Asking, Bill, Inquiry, Said};

/// The answers are those of the vote that settles the first question: the last one `need`ed for
/// it ([`super::Answer::is_for`]), or the one after which so many can no longer come together. The
/// requests still out are broken off then. Votes for different choices do not add up; when none
/// of them can get as many, it is not sure.
pub struct Votes {
    /// One at least.
    pub of: Vec<Arc<dyn Ability>>,
    /// At least 1, and no more than there are.
    pub need: usize,
}

impl Ability for Votes {
    fn bills(&self, inquiry: &Inquiry) -> Vec<Bill> {
        self.of.iter().flat_map(|one| one.bills(inquiry)).collect()
    }

    fn ask(&self, cx: AskCx, inquiry: Inquiry) -> Asking {
        let mut before = 0;
        let mut out: FuturesUnordered<Asking> = (self.of.iter())
            .map(|one| {
                let cx = cx.after(before);
                before += one.bills(&inquiry).len();
                one.ask(cx, inquiry.clone())
            })
            .collect();
        let (need, questions) = (self.need, inquiry.questions.len());
        Box::pin(async move {
            // By what is chosen; all votes for a question without choices are for one thing.
            let mut votes: HashMap<Option<String>, usize> = HashMap::new();
            loop {
                let vote = out.next().await.expect("the last one settles it");
                let mut is_for = false;
                if let Ok(answers) = &vote
                    && answers[0].is_for()
                {
                    is_for = true;
                    let choice = match &answers[0].said {
                        Said::Chosen { choice, .. } => Some(choice.clone()),
                        _ => None,
                    };
                    let votes = votes.entry(choice).or_default();
                    *votes += 1;
                    if *votes == need {
                        return vote;
                    }
                }
                let most = votes.values().max().unwrap_or(&0);
                if most + out.len() < need {
                    return match is_for {
                        // It is for one of them, and they do not agree.
                        true => {
                            let unsure = Said::Is(Verdict::Unsure);
                            Ok(vec![Answer::new(unsure, "they do not agree"); questions])
                        }
                        false => vote,
                    };
                }
            }
        })
    }
}
