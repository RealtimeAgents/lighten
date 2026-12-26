//! A stronger model does the hard tasks.

use std::sync::Arc;

use crate::ability::{Answer, Inquiry, Kind, Said, Words};
use crate::member::{Cx, Did, Done, Goal, Member};
use crate::progress::{RequestKind, RightMoved};
use crate::prompt;

/// The longest answer: a word, and the reason in a few words.
const ANSWER_TOKENS: u32 = 40;
const HARD: &str = "hard";

/// Before a task begins `asks` gets one short question, with the task and the first screenshot:
/// is it simple? One it calls hard goes to `strong`, which keeps it; any other answer, or none,
/// leaves it with `fast`.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub fast: String,
    pub strong: String,
    /// The model that is asked: that of `fast` is on its way there anyhow.
    pub asks: String,
}

impl Member for Route {
    fn members(&self) -> Vec<String> {
        vec![self.fast.clone(), self.strong.clone()]
    }

    fn models(&self) -> Vec<String> {
        vec![self.asks.clone()]
    }

    fn acquainted(&self) -> bool {
        true
    }

    async fn run(&self, cx: &Cx, goal: Goal) -> Done {
        let goal = goal.kept_at();
        let mut job = match self.hard(cx, &goal).await {
            None => cx.work(&self.fast, &goal),
            Some(why) => {
                cx.because(RightMoved::Hard, why, "");
                cx.work(&self.strong, &goal)
            }
        };
        let mut events = job.events();
        while let Some(event) = events.next().await {
            // Either may say that the other is to go on.
            if let Did::HandsOver(to) = event.did {
                cx.because(RightMoved::Handover, "", "");
                let next = cx.work(&to, &goal);
                job.stop();
                (events, job) = (next.events(), next);
            }
        }
        job.done().await
    }
}

impl Route {
    /// Why the task is hard, when it is.
    async fn hard(&self, cx: &Cx, goal: &Goal) -> Option<String> {
        let picture = cx.screen().await.picture;
        // The first is the task itself.
        let said = goal.user().get(1..).unwrap_or_default();
        let words = Words {
            system: prompt::ROUTE.into(),
            text: prompt::route(&goal.what, said),
            max_output_tokens: ANSWER_TOKENS,
            read: Arc::new(|text, _| read(text)),
        };
        let kinds = ["simple", HARD].map(|kind| (kind.to_string(), String::new()));
        let inquiry = Inquiry::in_words(Kind::Choice(kinds.into()), picture, words);
        let whom = cx.chat(&self.asks).ok()?;
        let answers = cx.inquire_as(RequestKind::Route, whom, inquiry).await;
        let answer = answers.ok()?.remove(0);
        let hard = matches!(&answer.said, Said::Chosen { choice, .. } if choice == HARD);
        hard.then_some(answer.why)
    }
}

/// The first word, in lower case, and what comes after it.
fn read(text: &str) -> Answer {
    let text = text.trim();
    let word = text.chars().take_while(|c| c.is_alphabetic());
    let (word, rest) = text.split_at(word.map(char::len_utf8).sum());
    let (choice, likely) = (word.to_lowercase(), Vec::new());
    let why = rest.trim_start_matches(|c: char| c.is_whitespace() || ":,-.;".contains(c));
    Answer::new(Said::Chosen { choice, likely }, why)
}
