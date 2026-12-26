//! Writes a policy, and looks on while it runs: whoever wrote `policy TEXT` has it in its place
//! until the policy is over (`session/policy/mod.rs`).
//!
//! It is a team like any other, made of what every team has: it is told the facts of its round, asks
//! a model, and gives steps. A look is a round. Teams that go another way about it, such as several
//! writers whose policies take turns, do the same from their own code.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{StreamExt, stream};
use ra_model::{Effort, Observation, Part, Request, Role, Stop, Turn};
use ra_policy::Change;

use crate::cx::{Answer as Written, Cx, NoAnswer};
use crate::policies::{self, Answer, SURE, TRIAL};
use crate::round::{Given, Info, Line, Policy, Round, Running, Stepped, Steps};
use crate::study::{Looked, Recorded, Span};

/// Of how many changes that did worse it is told, and how much of each.
const TAKEN_BACK: usize = 3;
/// When so many changes in a row made nothing better, small ones bring nothing more: the policy is to
/// be written anew, another way. Changes made one from the other find the best of one way to go about it.
const IN_VAIN: usize = 4;
/// The most parts of the recording that it sees at once.
const LOOKS: usize = 6;
/// So much of the end of a round it is shown at once, in seconds.
const END_S: f64 = 4.0;
const CHANGE_CHARS: usize = 700;

/// How the policy that is in stands among its revisions, by what each is worth
/// ([`Running::worth`]). A round is luck to a good part, and a model shown how the last one was lost
/// finds something to change in the best policy: which one plays on is a matter of counting, and none
/// of judgement.
enum Stand {
    /// Of none it is sure that it is worth more.
    Best,
    /// It has not played enough for that.
    OnTrial { has: usize },
    /// That one is worth more; `known`: it has played as many rounds as a change is judged by, and this
    /// one so many.
    Behind {
        best: u64,
        known: bool,
        played: usize,
        why: String,
    },
}

impl Stand {
    fn of(running: &Running) -> Self {
        if running.worth.len() < 2 {
            return Self::Best;
        }
        // How many rounds one played, and how many of them had no score. Those count too: a change that took
        // away how the score is read would be on trial for ever, and nothing says that it is any good.
        let played = |revision: &u64| {
            let own = running.rounds.iter();
            let own = own.filter(|round| round.by == *revision && !round.held);
            let (none, some): (Vec<_>, Vec<_>) = own.partition(|round| round.score.is_none());
            (none.len() + some.len(), none.len())
        };
        let is_blind = |(rounds, none): (usize, usize)| none * 2 > rounds;
        let (rounds, none) = played(&running.same_as);
        if rounds < TRIAL {
            return Self::OnTrial { has: rounds };
        }
        let blind = is_blind((rounds, none));
        let more = (running.worth.iter())
            .filter(|(revision, it)| it.rounds > 0 && !is_blind(played(revision)))
            .filter(|(_, it)| it.better >= SURE || blind);
        let Some((best, theirs)) = more.max_by(|a, b| a.1.score.total_cmp(&b.1.score)) else {
            return Self::Best;
        };
        let scores = policies::scores(policies::scored(&running.rounds));
        let own = |revision: &u64| {
            let scores = scores.get(revision).map_or(&[][..], Vec::as_slice);
            format!(
                "a mean of {:.1} over {}",
                policies::mean(scores),
                policies::counted(scores.len())
            )
        };
        let why = match blind {
            true => format!(
                "Revision {} did worse: {none} of its {rounds} rounds had no score, against {} of revision \
                 {best}. The policy is that one again.\n",
                running.revision,
                own(best)
            ),
            false => format!(
                "Revision {} did worse: {}, against {} of revision {best}; all rounds taken together, that \
                 one is worth more, {:.0} % sure. The policy is that one again.\n",
                running.revision,
                own(&running.same_as),
                own(best),
                theirs.better * 100.0
            ),
        };
        Self::Behind {
            best: *best,
            known: theirs.rounds >= TRIAL,
            played: rounds,
            why,
        }
    }
}

/// The revision that is worth most, and how many that played came after it, when those are enough to say
/// that changes bring nothing more.
fn in_vain(running: &Running) -> Option<(u64, usize)> {
    let played = || running.worth.iter().filter(|(_, it)| it.rounds > 0);
    let (best, _) = played().max_by(|a, b| a.1.score.total_cmp(&b.1.score))?;
    let after = played().filter(|(revision, _)| *revision > best).count();
    (after >= IN_VAIN).then_some((*best, after))
}

pub(crate) struct PolicyWriter {
    /// What the policy is to do.
    pub wanted: String,
    /// The model that writes; the agent's own without, and when that does not answer.
    pub model: Option<String>,
    /// The one that is asked first when a round is over.
    pub after_round: Option<String>,
    /// How much `model` is to think then, when that is more than it is set to.
    pub harder: Option<Effort>,
    /// How often it may look at the recording and try over it before it answers.
    pub study_steps: u32,
    /// What it is shown of the screen.
    pub observation: Observation,
    pub max_output_tokens: u32,
    pub between: Mutex<Between>,
}

/// What is kept from one look for the next.
#[derive(Default)]
pub(crate) struct Between {
    /// The kept policy it begins from, by its number ([`Policy::Take`]): the user chose it.
    begins: Option<u64>,
    /// How a policy is written: the same for all its looks.
    writing: Option<String>,
    /// What there is to say of the last answer.
    note: String,
    /// How many steps there were when it looked last.
    steps: usize,
    /// How long it waits before it looks again.
    again: Option<Duration>,
    /// It asked to see something, or its answer could not be read: it looks at once.
    at_once: bool,
    /// The policy went back to another revision: how that one lost its own rounds is studied next.
    back: bool,
    /// The change that made the policy that is in, and the one before that, until it is known that it went
    /// in; and those that did worse and were taken back, with how they did: each look is a request of its
    /// own, and would find the same change again.
    gave: Option<String>,
    before: Option<String>,
    taken_back: VecDeque<(String, String)>,
    /// How many changes it gave since the policy was last written as a whole.
    changes: usize,
    /// What it found out and is in no policy yet: it goes in with the next change.
    learned: Vec<String>,
}

impl Between {
    /// Before the first look, which gives the kept policy of this number if there is one.
    pub(crate) fn beginning(begins: Option<u64>) -> Mutex<Self> {
        Mutex::new(Self {
            begins,
            ..Self::default()
        })
    }

    fn learns(&mut self, found: Vec<String>) {
        for one in found {
            if !self.learned.contains(&one) {
                self.learned.push(one);
            }
        }
    }

    /// `policy` with what was found out, when it is one that is written: it has it from here on.
    fn gives(&mut self, policy: Policy) -> Policy {
        // Under its first line: the title of a policy, or why a patch is made.
        let mut within = |text: String| {
            let found = self.learned.drain(..);
            let found: String = found.map(|one| format!("// learned: {one}\n")).collect();
            match text.split_once('\n') {
                _ if found.is_empty() => text,
                Some((head, rest)) if head.trim_start().starts_with("//") => {
                    format!("{head}\n{found}{rest}")
                }
                _ => format!("{found}{text}"),
            }
        };
        match policy {
            Policy::Whole(source) => {
                let source = within(source);
                self.changes = 0;
                Policy::Whole(source)
            }
            Policy::Patch(source) => {
                let source = within(source);
                self.changes += 1;
                Policy::Patch(source)
            }
            other => other,
        }
    }
}

/// What a look has come to so far.
#[derive(Default)]
struct Study {
    /// The change that ran over the recording last: `put` lets it in.
    tried: Option<Policy>,
    steps: u32,
}

impl PolicyWriter {
    fn between<T>(&self, of: impl FnOnce(&mut Between) -> T) -> T {
        of(&mut self.between.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// One look: what it gives.
    async fn looks(self: Arc<Self>, cx: Cx, info: Info) -> Vec<Result<Given, NoAnswer>> {
        if let Some(why) = info.policy.as_ref().and_then(|it| it.ended.as_ref()) {
            return vec![done(why)];
        }
        if let Some(number) = self.between(|it| it.begins.take()) {
            return vec![Ok(Given::Policy(Policy::Take(number)))];
        }
        // What came of the answer before, when that was a step.
        let steps = self.between(|it| std::mem::replace(&mut it.steps, info.steps.len()));
        let missed = info.steps[steps..].last().filter(|step| !step.ran);
        if missed.is_some() {
            self.between(|it| it.gave = it.before.take());
        }
        let running = info.policy.as_ref();
        let stand = running.map_or(Stand::Best, Stand::of);
        // Held, it waits for an answer to what the user said.
        if let Stand::Behind {
            best,
            known,
            played,
            why,
        } = &stand
            && running.is_some_and(|it| !it.held)
        {
            self.between(|it| {
                // The next change is thought of at once, when it is known what the best one is worth.
                (it.note, it.again, it.at_once) = (why.clone(), None, *known);
                it.back = true;
                if let Some(change) = it.gave.take() {
                    // It may have been as good and only unlucky, and this is read for good.
                    let rounds = policies::counted(*played);
                    let made = policies::why_of(&change)
                        .map(|made| format!("tried, not better in {rounds}: {made}"));
                    it.learns(made.into_iter().collect());
                    it.taken_back.push_front((why.trim().into(), change));
                    it.taken_back.truncate(TAKEN_BACK);
                }
            });
            return vec![Ok(Given::Policy(Policy::Back(*best)))];
        }
        let writing = match self.between(|it| it.writing.clone()) {
            Some(writing) => writing,
            None => {
                let writing = cx.policy_writing().await;
                self.between(|it| it.writing = Some(writing.clone()));
                writing
            }
        };
        // A round that is over is studied, unless a change is on trial: there is time for it, the next
        // one is under way.
        let back = self.between(|it| std::mem::take(&mut it.back));
        let lost = running
            .filter(|_| matches!(stand, Stand::Best))
            .and_then(|it| {
                let judged = || it.rounds.iter().filter(|round| !round.held);
                let is_new = judged().any(|round| !round.end.is_empty());
                let mut own = judged().rev().filter(|round| round.by == it.same_as);
                own.next().filter(|_| is_new || back)
            });
        let mut recorded = match running {
            Some(_) => cx.policy_recorded().await,
            None => None,
        };
        let mut known = recorded.as_ref().map_or(0, |it| it.rounds.0);
        let end = lost.zip(recorded.as_ref()).map(|(round, recorded)| {
            let to_s = recorded.at_s(round.over_us);
            let long = (round.ran_us as f64 / 1e6).min(END_S);
            Span {
                from_s: to_s - long,
                to_s,
                every_s: None,
                part: None,
            }
        });
        let end_of = recorded.as_ref().zip(end);
        let parts = self.asked(&info, missed, &stand, end_of).await;
        let mut turns = vec![Turn {
            role: Role::User,
            parts,
        }];
        let mut study = Study::default();
        let (answer, cut) = loop {
            let request = Request {
                system: writing.clone(),
                turns: turns.clone(),
                max_output_tokens: self.max_output_tokens,
                effort: None,
            };
            let written = match self.writes(&cx, request, lost.is_some()).await {
                Ok(written) => written,
                Err(none) => return vec![Err(none)],
            };
            // Half a policy is none.
            let cut = matches!(written.stop, Stop::Length);
            let mut answer = match cut {
                true => Answer::default(),
                false => policies::read(&written.text),
            };
            self.between(|it| it.learns(std::mem::take(&mut answer.learned)));
            let more = match &recorded {
                Some(recorded) if study.steps < self.study_steps => {
                    self.studies(&cx, &answer, recorded, end, &mut study).await
                }
                _ => None,
            };
            let Some(Looked {
                mut text, pictures, ..
            }) = more
            else {
                break (answer, cut);
            };
            study.steps += 1;
            // It looks at what was; the policy plays on, and may have gone wrong meanwhile.
            recorded = cx.policy_recorded().await.or(recorded);
            if let Some(now) = &recorded {
                text += &format!("\n{}", now.meanwhile(known));
                known = now.rounds.0;
            }
            if study.steps == self.study_steps {
                text += "\nThat was the last look: answer now what becomes of the policy.\n";
            }
            turns.push(Turn {
                role: Role::Assistant,
                parts: vec![Part::Text(written.text)],
            });
            let shown = pictures.into_iter().map(Part::Jpeg);
            turns.push(Turn {
                role: Role::User,
                parts: std::iter::once(Part::Text(text)).chain(shown).collect(),
            });
        };
        let Answer {
            give,
            again,
            show,
            look,
            tries,
            put,
            ..
        } = answer;
        let give = if put { study.tried.take() } else { give };
        // What was only to be tried, or looked at, and could not be any more: it is not for the screen.
        let is_change = matches!(give, Some(Policy::Whole(_) | Policy::Patch(_)));
        let untried = tries.is_some() && !put && is_change;
        let give = give.filter(|_| !untried);
        let (runs, held) = info
            .policy
            .as_ref()
            .map_or((false, false), |it| (true, it.held));
        let mut note = String::new();
        if let Some(name) = &show {
            note = self.shows(&cx, name).await;
        }
        let gives = match give {
            Some(Policy::Stop(why)) if runs => {
                vec![Ok(Given::Policy(Policy::Stop(why.clone()))), done(&why)]
            }
            Some(Policy::Stop(why)) => vec![done(&why)],
            Some(Policy::GoOn) if !runs => {
                note += "There is no policy yet: write one, `take N` or `stop WHY`.\n";
                Vec::new()
            }
            Some(policy) => {
                if policy != Policy::GoOn {
                    let change = match &policy {
                        Policy::Whole(source) | Policy::Patch(source) => {
                            Some(source.chars().take(CHANGE_CHARS).collect())
                        }
                        _ => None,
                    };
                    self.between(|it| it.before = std::mem::replace(&mut it.gave, change));
                }
                let policy = self.between(|it| it.gives(policy));
                vec![Ok(Given::Policy(policy))]
            }
            None if show.is_some() => Vec::new(),
            None => {
                note += &match (cut, untried || !look.is_empty()) {
                    (true, _) => format!(
                        "Your last answer was cut at {} tokens and nothing of it was read: write \
                         less, or change the policy in parts.\n",
                        self.max_output_tokens
                    ),
                    (false, true) => format!(
                        "Your last answer came to nothing: {}. A change goes in with a js block and no \
                         `try`.\n",
                        match recorded.is_some() {
                            true => "it asked for more after the last look",
                            false => "nothing is recorded that you could look at or `try` it on",
                        }
                    ),
                    (false, false) => {
                        "Nothing in your last answer could be read: answer with one js block, \
                              `go on`, `back N`, `take N`, `show NAME` or `stop WHY`.\n"
                            .into()
                    }
                };
                Vec::new()
            }
        };
        // What it did not say anything of goes on as it was.
        let gives = match gives.is_empty() && runs && !held {
            true => vec![Ok(Given::Policy(Policy::GoOn))],
            false => gives,
        };
        self.between(|it| {
            it.at_once = !note.is_empty();
            (it.note, it.again) = (note, again);
        });
        gives
    }

    async fn writes(
        &self,
        cx: &Cx,
        mut request: Request,
        studies: bool,
    ) -> Result<Written, NoAnswer> {
        if studies {
            // The one that writes, named here again, is not another.
            let other = (self.after_round.as_ref()).filter(|it| self.model.as_ref() != Some(it));
            if let Some(model) = other
                && let Ok(written) = cx.ask(model, request.clone()).await
            {
                return Ok(written);
            }
            request.effort = self.harder;
        }
        if let Some(model) = &self.model
            && let Ok(written) = cx.ask(model, request.clone()).await
        {
            return Ok(written);
        }
        cx.ask_own(request).await
    }

    /// What an answer asks to see or to try, before it says what becomes of the policy; `None` when it
    /// says that.
    async fn studies(
        &self,
        cx: &Cx,
        answer: &Answer,
        recorded: &Recorded,
        end: Option<Span>,
        study: &mut Study,
    ) -> Option<Looked> {
        if !answer.look.is_empty() {
            let mut all = Looked::default();
            for span in answer.look.iter().take(LOOKS) {
                let Looked { text, pictures, .. } = recorded.look(*span).await;
                all.text += &format!("{text}\n");
                all.pictures.extend(pictures);
            }
            return Some(all);
        }
        if let Some(name) = &answer.show
            && answer.give.is_none()
        {
            return Some(Looked {
                text: self.shows(cx, name).await,
                ..Looked::default()
            });
        }
        if answer.put && study.tried.is_none() {
            return Some(Looked {
                text: "There is nothing to put in: `try` a change first.\n".into(),
                ..Looked::default()
            });
        }
        let change = match answer.give.as_ref()? {
            Policy::Whole(source) => Change::Whole(source.clone()),
            Policy::Patch(source) => Change::Patch(source.clone()),
            _ => return None,
        };
        // After a round that was lost a change shows over its end first what it would have done.
        let span = answer.tries.or(end)?;
        if answer.tries.is_none() && study.tried == answer.give {
            return None;
        }
        let mut looked = recorded.tries(change, span).await;
        study.tried = match looked.ran {
            true => answer.give.clone(),
            false => None,
        };
        if looked.ran {
            looked.text += "\n`put` lets it in as it is. If this is not what it was to do there, in time, \
                            mend it or look further.\n";
        }
        Some(looked)
    }

    /// The source of a tool or of a kept policy, for the model.
    async fn shows(&self, cx: &Cx, name: &str) -> String {
        match cx.tool(name).await {
            Some(source) => format!("What you asked to see:\n```js\n{source}\n```\n"),
            None => format!("There is no tool, and no policy of before, called `{name}`.\n"),
        }
    }

    /// What the writer is told and shown.
    async fn asked(
        &self,
        info: &Info,
        missed: Option<&Stepped>,
        stand: &Stand,
        end: Option<(&Recorded, Span)>,
    ) -> Vec<Part> {
        let mut text = format!("Task: {}\n", info.goal);
        for said in &info.said {
            text += &format!("The user also said: {said}\n");
        }
        for heard in &info.heard {
            text += &format!("{heard}\n");
        }
        text += &format!(
            "The agent that does the task asks for a policy: {}\nWrite it for that alone, not for \
             the whole task: it returns done as soon as that is done, and the agent goes on with \
             the rest by itself.\n\n",
            self.wanted
        );
        let running = info.policy.as_ref().map(|running| {
            // How its rounds ended is studied once it has shown what it is worth; and where it is
            // recorded, that is looked at there.
            let on_trial = matches!(stand, Stand::OnTrial { .. });
            match on_trial || end.is_some() {
                true => {
                    let mut running = running.clone();
                    (running.rounds.iter_mut()).for_each(|round| round.end.clear());
                    Cow::Owned(running)
                }
                false => Cow::Borrowed(running),
            }
        });
        match &running {
            Some(running) => text += &policies::told(running),
            None => text += "There is no policy yet: write it.\n",
        }
        if let (Some(running), Stand::OnTrial { has }) = (&running, stand) {
            text += &format!(
                "Revision {} is on trial: it has played {has} of the {TRIAL} rounds it is judged by, and \
                 when another revision is worth more by then, the policy goes back to that one by itself. \
                 Until then change it only when it fails or does nothing.\n",
                running.revision
            );
        }
        for (why, change) in self.between(|it| it.taken_back.clone()) {
            text += &format!(
                "A change that was tried and taken back. {why} It was:\n```js\n{change}\n```\n"
            );
        }
        let learned = self.between(|it| it.learned.clone());
        if !learned.is_empty() {
            text += "What you found out, which goes into the policy with the next change:\n";
            text.extend(learned.iter().map(|one| format!("- {one}\n")));
        }
        if let Some(step) = missed {
            text += &format!(
                "Your last answer did not go in (`{}`): {}\n",
                step.line, step.text
            );
        }
        text += &self.between(|it| std::mem::take(&mut it.note));
        if let Some(running) = info.policy.as_ref().filter(|_| end.is_some())
            && self.between(|it| it.changes) >= IN_VAIN
            && let Some((best, after)) = in_vain(running)
        {
            text += &format!(
                "Revision {best} is still the one worth most, and none of the {after} after it made it \
                 better. Small changes bring nothing more: what loses the rounds is the way the policy goes \
                 about it. Write it anew now, as a whole, and another way: how it reads the screen, what it \
                 holds of it, how it decides and when it acts, from all that was learned. The one that is \
                 in plays on while you write.\n"
            );
        }
        let [width, height] = info.screen.size;
        text += &format!(
            "\nThe screenshot is {width}x{height} pixels; the policy's points and rectangles are \
             in its pixels.\n"
        );
        if self.observation != Observation::Screenshot {
            text += &info.screen.text;
        }
        let mut parts = vec![Part::Text(text)];
        if self.observation != Observation::A11yTree {
            parts.push(Part::Jpeg(info.screen.picture.clone()));
        }
        if self.observation != Observation::A11yTree
            && let Some(running) = &running
        {
            parts.extend(policies::shown(running).await.into_iter().map(Part::Jpeg));
        }
        if let Some((recorded, span)) = end {
            let Looked { text, pictures, .. } = recorded.look(span).await;
            parts.push(Part::Text(format!(
                "\nHow the last round of this revision ended.\n{text}"
            )));
            if self.observation != Observation::A11yTree {
                parts.extend(pictures.into_iter().map(Part::Jpeg));
            }
        }
        parts
    }

    /// Until it is to look again: as soon as it wanted to, and not before there is something to judge by.
    async fn waits(self: Arc<Self>, cx: Cx) {
        let (again, at_once) =
            self.between(|it| (it.again.take(), std::mem::take(&mut it.at_once)));
        if at_once {
            return;
        }
        if let Some(again) = again {
            tokio::select! {
                () = tokio::time::sleep(again) => {}
                () = cx.policy_said() => {}
            }
        }
        cx.policy_due().await;
    }
}

fn done(why: &str) -> Result<Given, NoAnswer> {
    let why = why.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(Given::Line(Line::from(&*format!("done {why}"))))
}

impl Round for PolicyWriter {
    fn name(&self) -> &str {
        "policy_writer"
    }

    fn think(self: Arc<Self>, cx: &Cx, info: Info) -> Option<Steps> {
        let looks = stream::once(self.clone().looks(cx.clone(), info));
        let waits = stream::once(self.waits(cx.clone())).filter_map(|()| async { None });
        Some(Box::pin(looks.flat_map(stream::iter).chain(waits)))
    }
}
