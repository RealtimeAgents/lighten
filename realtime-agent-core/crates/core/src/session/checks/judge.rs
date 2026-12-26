//! The judge: a small model that answers short questions about a screenshot with yes, no or
//! unsure, and a reason ([`crate::Config::judge`]).
//!
//! It is asked with [`Typed`]. A chat model says its word and its reason. A decision model
//! answers with a probability and gives no reason: thresholds make a yes, a no or neither of the
//! first answer ([`crate::Config::judge_thresholds`]), and further questions in the same request
//! ask for what a reason would say ([`missing`]).
//!
//! [`Session::ask_judge`] asks it a question about a frame, for a [`Purpose`]; the answer comes
//! to [`Session::judged`], which does what that purpose says: whether what a persistent task waits
//! for shows (`awaited.rs`), and whether a task is finished when its agent writes `done`. That is one
//! question ([`Ask::finished`]), whoever is asked: the judge, or the model an agent names for it
//! ([`crate::DoneCheckConfig`]); `check.rs` asks it before the agent says so.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use ra_model::{Model, Thresholds, Verdict, in_a_word};
use ra_protocol::{FrameId, Rect};
use serde_json::{Value, json};

use super::asks::{self, Over, Put, Work};
use crate::ability::{self, Answer, Inquiry, Kind, Read, Said, Typed, Words};
use crate::goals::cut;
use crate::progress::RequestKind;
use crate::retry::Who;
use crate::session::live::Basis;
use crate::session::{Session, Task};
use crate::{Config, TaskPhase, prompt};

/// The longest answer: a word or a number, and the reason in a few words.
const ANSWER_TOKENS: u32 = 40;
/// After this many of a task's `done`s were found not finished, the agent's next `done` stands
/// unchecked: an agent and a model that disagree do not spend the budget between them. A persistent
/// task's never does (`keep_going.rs`).
const SAID_NO: u32 = 2;
/// The most things a decision model is asked about one by one, the newest, and how much of each
/// one's words. The servers that take the fewest questions a request take 64 (`docs/extend/decisions.md`).
const PARTS: usize = 30;
const PART_WORDS: usize = 160;

#[derive(Clone)]
pub(in crate::session) struct Judge {
    pub(in crate::session) ability: Arc<Typed>,
}

impl Judge {
    /// The judge the configuration names, if any; an error when it is not one of `models`.
    pub(in crate::session) fn new(
        config: &Config,
        models: &HashMap<String, Arc<dyn Model>>,
    ) -> Result<Option<Self>, String> {
        let Some(name) = &config.judge else {
            return Ok(None);
        };
        let model = models.get(name).cloned().ok_or_else(|| {
            format!("the judge is the model `{name}`, which is not among the session's models")
        })?;
        let thresholds = config.judge_thresholds;
        let Thresholds { yes, no } = thresholds;
        if !(0.0 <= no && no < yes && yes <= 1.0) {
            return Err(format!(
                "judge_thresholds: `no` ({no}) must be below `yes` ({yes}), and both from 0 to 1"
            ));
        }
        Ok(Some(Self {
            ability: Arc::new(Typed { model, thresholds }),
        }))
    }
}

/// One question to the judge, until its answer.
pub(in crate::session) struct Question {
    text: String,
    /// The questions as a decision model has them.
    asked: Vec<Asked>,
    purpose: Purpose,
}

impl Question {
    /// The question, and what it was for, for its record.
    pub(in crate::session) fn note(&self) -> Value {
        let mut more = self.purpose.note();
        more["question"] = json!(self.text);
        more
    }
}

/// One of the questions to a decision model, and what the agent is told when its answer shows
/// something missing.
struct Asked {
    question: ability::Question,
    missing: Missing,
}

enum Missing {
    /// The question itself, whether all is well.
    Whole,
    /// On a yes, this is still to do.
    Part(String),
    /// What the choice stands for is in the way.
    Choice,
}

/// What the judge is asked: with the instructions `system`, `text`, and then `question` of a model
/// that answers in words, or `asked` of a decision model.
pub(in crate::session) struct Ask {
    system: &'static str,
    text: String,
    question: &'static str,
    asked: Vec<Asked>,
}

/// Something waited for: `picture` is the place among those of the question of the one where it
/// is to show, `part` when that is only a part of the screen.
pub(in crate::session) struct Shown {
    pub(in crate::session) what: String,
    pub(in crate::session) picture: usize,
    pub(in crate::session) part: bool,
}

impl Ask {
    /// Whether the task is finished: its agent's last commands are `lines`, and `said` what it says
    /// when it says that it is.
    pub(in crate::session) fn finished(task: &Task, lines: &[String], said: Option<&str>) -> Self {
        // What was to be done: a persistent task's list, or what the user said, when that is more
        // than the task itself.
        let listed = task.goals.standing().done;
        let parts: Vec<String> = match (listed.is_empty(), task.user.is_empty()) {
            (false, _) => listed,
            (true, false) => std::iter::once(&task.text)
                .chain(&task.user)
                .cloned()
                .collect(),
            (true, true) => Vec::new(),
        };
        Self {
            system: prompt::CHECK,
            text: prompt::done_so_far(&task.text, &task.user, &task.remembered, lines, said),
            question: prompt::IS_IT_FINISHED,
            asked: about_done(&parts),
        }
    }

    /// As a model is asked it, over `pictures`, and how its answer in words is read.
    pub(in crate::session) fn inquiry(&self, pictures: Vec<Bytes>, read: Read) -> Inquiry {
        Inquiry {
            about: self.text.clone(),
            pictures,
            questions: self.asked.iter().map(|a| a.question.clone()).collect(),
            words: Words {
                system: self.system.to_string(),
                text: format!("{}{}", self.text, self.question),
                max_output_tokens: ANSWER_TOKENS,
                read,
            },
        }
    }

    /// Whether each of `all`, which are waited for, shows.
    pub(in crate::session) fn shows(all: &[Shown]) -> Self {
        let (system, text, question) = match all {
            [one] => (
                prompt::JUDGE,
                prompt::waits_for(&one.what, one.part),
                prompt::JUDGE_CAME,
            ),
            _ => (
                prompt::JUDGE_EACH,
                prompt::waits_for_each(
                    (all.iter()).map(|one| (one.what.as_str(), one.picture + 1, one.part)),
                ),
                prompt::JUDGE_CAME_EACH,
            ),
        };
        let asked = all.iter().enumerate().map(|(k, one)| Asked {
            question: ability::Question {
                name: match all.len() {
                    1 => "shows".into(),
                    _ => format!("shows_{}", k + 1),
                },
                picture: one.picture,
                text: prompt::has_come(&one.what),
                kind: Kind::YesNo,
            },
            missing: Missing::Whole,
        });
        Self {
            system,
            text,
            question,
            asked: asked.collect(),
        }
    }
}

/// What a question to the judge is for: what its answer does.
pub(in crate::session) enum Purpose {
    /// The agent that acts wrote `done` in reply `reply_id`, with `text` for the user: a yes ends
    /// the task, a no sends the agent on.
    Done { reply_id: String, text: String },
    /// The task waits for the things of `looks` to show, the first as reply `reply_id` told it to:
    /// a yes about the frame `basis` runs what was prepared for it.
    Awaited {
        reply_id: String,
        basis: Basis,
        looks: Vec<Look>,
    },
}

/// One thing waited for that the judge was asked about: the number of the watch, and the part of
/// the frame that it was shown for it, or all.
pub(in crate::session) struct Look {
    pub(in crate::session) watch: u64,
    pub(in crate::session) crop: Option<Rect>,
}

impl Purpose {
    /// What the question was for, and what part of the frame it was about, for its record.
    fn note(&self) -> Value {
        let mut more = json!({"judge": match self {
            Purpose::Done { .. } => "done",
            Purpose::Awaited { .. } => "watch",
        }});
        if let Purpose::Awaited { looks, .. } = self
            && let [look] = looks.as_slice()
        {
            more["watch"] = json!(look.watch);
            if let Some(crop) = look.crop {
                more["crop"] = json!(crop);
            }
        }
        more
    }

    fn kind(&self) -> RequestKind {
        match self {
            Purpose::Done { .. } => RequestKind::Check,
            Purpose::Awaited { .. } => RequestKind::Watch,
        }
    }

    /// The reply the question is about, for the step of its request.
    fn of(&self) -> &str {
        match self {
            Purpose::Done { reply_id, .. } | Purpose::Awaited { reply_id, .. } => reply_id,
        }
    }
}

/// The judge's answer.
pub(in crate::session) struct Judgment {
    pub(in crate::session) verdict: Verdict,
    /// What it said after its word, or what its answers show to be missing.
    pub(in crate::session) reason: String,
}

impl Judgment {
    fn of(asked: &[Asked], answers: &[Answer]) -> Self {
        let first = &answers[0];
        let (verdict, reason) = match first.said {
            // A decision model gives no reason: its other answers do.
            Said::Is(Verdict::No) if first.why.is_empty() => (Verdict::No, missing(asked, answers)),
            Said::Is(verdict) => (verdict, first.why.clone()),
            Said::Declined => (Verdict::Unsure, "the model declined to answer".into()),
            _ => (Verdict::Unsure, "the model gave no answer".into()),
        };
        Self { verdict, reason }
    }
}

/// The judge's answers about `count` things in one reply in words, a line for each: by the number
/// it begins with, or in their order when no line has one. One without an answer is unsure.
fn each_in_a_word(reply: &str, count: usize) -> Vec<Judgment> {
    let mut numbered: Vec<Option<Judgment>> = (0..count).map(|_| None).collect();
    let mut in_order = Vec::new();
    for line in reply.lines() {
        let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let (number, words) = line.split_at(digits);
        let words = words.trim_start_matches(|c: char| !c.is_alphabetic());
        let (verdict, reason) = in_a_word(words);
        // A line that begins otherwise goes on with the reason before it.
        if verdict == Verdict::Unsure && reason == words {
            continue;
        }
        let judgment = Judgment { verdict, reason };
        match number.parse::<usize>() {
            Ok(number) => {
                if let Some(answer) = number.checked_sub(1).and_then(|k| numbered.get_mut(k)) {
                    answer.get_or_insert(judgment);
                }
            }
            Err(_) => in_order.push(judgment),
        }
    }
    if numbered.iter().all(Option::is_none) && in_order.len() == count {
        return in_order;
    }
    let none = || Judgment {
        verdict: Verdict::Unsure,
        reason: "the model gave no answer about it".into(),
    };
    let answers = numbered.into_iter();
    answers.map(|answer| answer.unwrap_or_else(none)).collect()
}

/// What a decision model's answers show to be missing, in the place of a reason: each thing it
/// finds still to do, and what is in the way when that is likelier than all else together.
fn missing(asked: &[Asked], answers: &[Answer]) -> String {
    let mut missing = Vec::new();
    for (Asked { missing: what, .. }, answer) in asked.iter().zip(answers) {
        match (what, &answer.said) {
            (Missing::Part(words), Said::Is(Verdict::Yes)) => {
                missing.push(format!("“{words}” is still to do"));
            }
            (Missing::Choice, Said::Chosen { choice, likely }) => {
                let likely = likely.iter().find(|(name, _)| name == choice);
                let known = prompt::IN_THE_WAY.iter().find(|(name, _)| name == choice);
                if let Some((_, words)) = known
                    && likely.is_none_or(|(_, likely)| *likely > 0.5)
                {
                    missing.push(words.to_string());
                }
            }
            _ => {}
        }
    }
    missing.join("; ")
}

/// The questions to a decision model about a `done`: whether the task is finished; whether
/// anything is left of each of `parts`, the things that were to be done; and what is in the way.
fn about_done(parts: &[String]) -> Vec<Asked> {
    let ask = |name: &str, text: String, kind, missing| Asked {
        question: ability::Question {
            name: name.into(),
            picture: 0,
            text,
            kind,
        },
        missing,
    };
    let mut asked = vec![ask(
        "finished",
        prompt::FINISHED.into(),
        Kind::YesNo,
        Missing::Whole,
    )];
    let newest = &parts[parts.len().saturating_sub(PARTS)..];
    for (k, part) in newest.iter().enumerate() {
        let words = part.split_whitespace().collect::<Vec<_>>().join(" ");
        let words = cut(&words, PART_WORDS);
        asked.push(ask(
            &format!("part_{}", k + 1),
            prompt::still_to_do(&words),
            Kind::YesNo,
            Missing::Part(words),
        ));
    }
    let choices = prompt::IN_THE_WAY.iter().chain([&prompt::NOTHING_SHOWN]);
    let choices = choices.map(|(name, words)| (name.to_string(), words.to_string()));
    asked.push(ask(
        "in_the_way",
        prompt::WHAT_IS_IN_THE_WAY.into(),
        Kind::Choice(choices.collect()),
        Missing::Choice,
    ));
    asked
}

/// A decision model's answer for the records; none for one in words, which they have already.
fn recorded(question: &ability::Question, answer: &Answer) -> Option<Value> {
    let mut record = json!({"name": question.name, "question": question.text});
    match &answer.said {
        Said::Is(_) => record["yes"] = json!(answer.sure?),
        Said::Chosen { choice, likely } => {
            record["choice"] = json!(choice);
            let likely = likely
                .iter()
                .map(|(name, sure)| (name.clone(), json!(sure)));
            record["probabilities"] = likely.collect();
        }
        Said::Scored { score, .. } => record["score"] = json!(score),
        // It gives no points.
        Said::At(_) => return None,
        Said::Declined => record["refused"] = json!(true),
        Said::Nothing => record["missing"] = json!(true),
    }
    Some(record)
}

impl Session {
    /// Asks the judge `ask` about the frame `basis`, with `pictures` of it, for agent `i`;
    /// what is done with the answer, `purpose` says ([`Session::judged`]). False, and nothing is
    /// asked, when the session has no judge or its budget is used up.
    pub(in crate::session) fn ask_judge(
        &mut self,
        i: usize,
        ask: Ask,
        basis: FrameId,
        pictures: Vec<Bytes>,
        purpose: Purpose,
    ) -> bool {
        // A picture of a hidden screen is all black: there is nothing to judge.
        if self.over_budget() || self.screen_hidden() {
            return false;
        }
        let judge = match purpose {
            Purpose::Done { .. } => &self.checker,
            Purpose::Awaited { .. } => &self.judge,
        };
        let Some(ability) = judge.as_ref().map(|judge| judge.ability.clone()) else {
            return false;
        };
        let sure = ability.thresholds;
        let read: Read = match purpose {
            Purpose::Done { .. } => Arc::new(move |text, _| prompt::finished(text, sure)),
            Purpose::Awaited { .. } => Arc::new(|text, _| {
                let (verdict, reason) = in_a_word(text);
                Answer::new(Said::Is(verdict), reason)
            }),
        };
        let mut inquiry = ask.inquiry(pictures, read);
        if let Purpose::Awaited { looks, .. } = &purpose {
            inquiry.words.max_output_tokens *= looks.len() as u32;
        }
        let text = inquiry.words.text.clone();
        let step = Some((purpose.kind(), Some(purpose.of().to_string())));
        self.put_question(Put {
            ability,
            inquiry,
            agents: vec![i],
            basis,
            limit: None,
            purpose: asks::Purpose::Judge(Box::new(Question {
                text,
                asked: ask.asked,
                purpose,
            })),
            step,
        });
        true
    }

    /// The judge answered, or failed: its answer does what the question was for, and the
    /// question, the answer, their times and cost and what came of it are recorded.
    pub(in crate::session) fn judged(&mut self, over: Over, question: Question) {
        let answers = over.answers.as_deref();
        let asked = question.asked.as_slice();
        // Of a `done` or of the one thing that was asked about, or of each of several.
        let judgments: Option<Vec<Judgment>> = answers.map(|answers| match &question.purpose {
            Purpose::Awaited { looks, .. } if looks.len() > 1 => match over.text.trim() {
                "" => (0..looks.len())
                    .map(|k| Judgment::of(&asked[k..=k], &answers[k..=k]))
                    .collect(),
                words => each_in_a_word(words, looks.len()),
            },
            _ => vec![Judgment::of(asked, answers)],
        });
        let (mut ends, mut next) = (None, None);
        let outcomes;
        match &question.purpose {
            Purpose::Done { text, .. } => {
                let judgment = judgments.as_ref().map(|judgments| &judgments[0]);
                let outcome;
                (outcome, ends) = self.done_judged(over.agent, over.work, text, judgment);
                outcomes = vec![outcome];
            }
            Purpose::Awaited { basis, looks, .. } => {
                let error = over.end.as_ref().err().map(ra_model::Error::words);
                let follows;
                (outcomes, follows) = self.awaited_judged(
                    &over.call.reply_id,
                    over.work,
                    (looks, basis),
                    judgments.as_deref(),
                    error.as_deref(),
                );
                next = Some(follows);
            }
        }
        let mut record = question.note();
        record["check_of"] = json!(question.purpose.of());
        record["text"] = json!(over.text);
        let said = |k: usize| judgments.as_ref().map(|judgments| &judgments[k]);
        match &question.purpose {
            Purpose::Awaited { looks, .. } if looks.len() > 1 => {
                let each = looks.iter().zip(&outcomes).enumerate();
                let each = each.map(|(k, (look, outcome))| {
                    json!({
                        "watch": look.watch,
                        "crop": look.crop,
                        "answer": said(k).map(|judgment| judgment.verdict),
                        "reason": said(k).map(|judgment| &judgment.reason),
                        "outcome": outcome,
                    })
                });
                record["watches"] = each.collect();
            }
            _ => {
                record["answer"] = json!(said(0).map(|judgment| judgment.verdict));
                record["reason"] = json!(said(0).map(|judgment| &judgment.reason));
                record["outcome"] = json!(outcomes[0]);
            }
        }
        let answers = question.asked.iter().zip(over.answers.iter().flatten());
        let answers: Vec<Value> = answers
            .filter_map(|(asked, answer)| recorded(&asked.question, answer))
            .collect();
        if !answers.is_empty() {
            record["answers"] = json!(answers);
        }
        record["first_byte_core_ms"] = json!(over.first_byte.map(|at| self.ms(at)));
        if let Ok((at, ..)) = over.end {
            let sent = over.call.sent.unwrap_or(at);
            record["ms"] = json!((at - sent).as_secs_f64() * 1000.0);
        }
        self.settle(&over.call, over.end, record);
        if let Some(text) = ends {
            self.end_task(TaskPhase::Done, text);
        }
        if let (Some(next), Purpose::Awaited { basis, .. }) = (next, question.purpose) {
            self.awaited_next(next, over.work, basis, &over.call, over.first_byte);
        }
    }

    /// The acting agent `i` wrote `done TEXT` in reply `reply_id`: when there is a model that checks
    /// it, that is asked whether the screenshot shows the task finished, and the task's end waits for
    /// its answer. Returns whether it waits.
    pub(in crate::session) fn judge_done(&mut self, i: usize, reply_id: &str, text: &str) -> bool {
        let task = self.task.as_ref().expect("a reply is read for a task");
        if task.said_no >= SAID_NO && !self.rules().kept_to_its_list {
            return false;
        }
        // A team may say it before it was given a picture, and then there is nothing to look at.
        let Some(frame) = &self.world.frame else {
            return false;
        };
        let last = self.agents[i].mind.last.as_ref();
        let lines = last.map_or(Vec::new(), |last| self.lines(last));
        let ask = Ask::finished(task, &lines, Some(text));
        let purpose = Purpose::Done {
            reply_id: reply_id.to_string(),
            text: text.to_string(),
        };
        let (basis, jpeg) = (frame.meta.frame_id, frame.jpeg.clone());
        self.ask_judge(i, ask, basis, vec![jpeg], purpose)
    }

    /// Whether the agent that acts waits for the judge's answer about its `done` in the task
    /// under way: until the user says more, which the task goes on with.
    pub(in crate::session) fn judge_holds(&self) -> bool {
        let work = self.work();
        (self.asks.judging()).any(|(open, question)| {
            matches!(question.purpose, Purpose::Done { .. }) && open.work == work
        })
    }

    /// Whether a question about what a task waits for is out, this task's or an earlier watch's.
    pub(in crate::session) fn judge_looks(&self) -> bool {
        (self.asks.judging())
            .any(|(_, question)| matches!(question.purpose, Purpose::Awaited { .. }))
    }

    /// What the answer about a `done` comes to, and the text the task ends with when it ends, once
    /// the answer is recorded: a yes ends it, and a no tells the agent what is missing, and it goes
    /// on. When nobody can tell, or the request failed, an ordinary task believes its agent, and a
    /// persistent one goes on. An answer that comes after the task ended, or after the user said more,
    /// comes too late.
    fn done_judged(
        &mut self,
        i: usize,
        work: Work,
        text: &str,
        judgment: Option<&Judgment>,
    ) -> (&'static str, Option<String>) {
        if !self.still_on(work) {
            return ("too late", None);
        }
        let ends = Some(text.to_string());
        let persistent = self.rules().kept_to_its_list;
        let (outcome, finds) = match judgment.map(|judgment| judgment.verdict) {
            Some(Verdict::Yes) => return ("ended the task", ends),
            Some(Verdict::Unsure) if !persistent => return ("unsure, done stands", ends),
            None if !persistent => return ("failed, done stands", ends),
            Some(Verdict::No) => {
                self.task.as_mut().expect("its `done` was judged").said_no += 1;
                ("not finished", "does not find the task finished")
            }
            Some(Verdict::Unsure) => ("unsure, asked again", "cannot tell whether it is finished"),
            None => ("failed, asked again", "got no answer"),
        };
        let why = match judgment.map_or("", |judgment| judgment.reason.trim()) {
            "" => ".".to_string(),
            reason => format!(": {}", prompt::sentence(reason)),
        };
        let found = format!("check of the newest screenshot {finds}{why}");
        let note = format!(
            "A {found} Finish it, or write `done` again once the screenshot shows it finished."
        );
        let sure = outcome == "not finished";
        let told = match sure {
            true => String::new(),
            false => format!("a {}", found.trim_end_matches('.')),
        };
        self.not_ended(i, Who::Main, note, &told);
        if !sure {
            self.looks_anew();
        }
        (outcome, None)
    }
}
