//! What the user is asked about policies, where they are ([`PolicyConfig::ask_to_write`]): whether one
//! is written, before an agent that asked for one gets it, and whether one that is over is kept.
//!
//! Neither question (`session/user/questions.rs`) holds a task up for good. Without an answer the policy is
//! written; and one that is over waits in the shelf ([`shelf::waiting`]) for as long as they like, with
//! its question on the card until the next task begins, while the task goes on.

use ra_policy::shelf::{self, Told};
use ra_protocol::PolicyAnswer;
use ra_words::say;
use serde_json::json;
use tokio::time::Instant;

use super::{Engine, Kept, PolicyConfig, kept};
use crate::progress::PolicyWord;
use crate::session::Session;
use crate::session::request::tell::Whom;
use crate::session::user::questions::About;

/// To an agent that asks for one all the same.
pub(super) const DECLINED: &str = "the user was asked before and said not now: go on by yourself, step by \
                                   step, and ask for no policy again in this task";
/// Why none comes at once when the user answers the question in words: whose agent reads them.
const IN_WORDS: &str = "the user was asked whether one is to be written, and said something in place of \
                        pressing a button. If their words are a yes, ask for it again, and it is \
                        written at once; if they are a no, ask for none again in this task";

#[derive(Default)]
pub(super) struct Asks {
    /// The user wants none written in this task.
    declined: bool,
    /// The user answered the question of this agent's in words, and whether it has them.
    in_words: Option<(usize, bool)>,
    /// The kept one the user chose in the place of a new one, by its number for the agent.
    chosen: Option<u64>,
}

impl Asks {
    pub(super) fn declined(&self) -> bool {
        self.declined
    }

    pub(super) fn chosen(&mut self) -> Option<u64> {
        self.chosen.take()
    }

    /// Agent `i` is about to be asked: what it has read of the user's words by the next time is no
    /// longer their answer.
    pub(super) fn is_asked(&mut self, i: usize) {
        self.in_words = match self.in_words {
            Some((agent, false)) if agent == i => Some((i, true)),
            Some((agent, true)) if agent == i => None,
            other => other,
        };
    }
}

impl Session {
    // ---- before ----

    /// Agent `i` asks for a policy, as `text` says: puts it to the user first, where they are asked.
    pub(super) fn policy_to_write(&mut self, i: usize, text: &str) {
        let policy = self.config.policy.as_ref().expect("the caller saw it");
        let task = self.task.as_ref().expect("a reply is read for a task");
        let said = self
            .policy
            .asks
            .in_words
            .take()
            .is_some_and(|(agent, _)| agent == i);
        if policy.ask_to_write != Some(true) || !self.config.attended || task.by_client || said {
            return;
        }
        let kept = policy.told_from().map_or(Vec::new(), kept::list);
        let whole = format!("{}\n{}", task.text, task.user.join("\n"));
        let fits = kept::fits(&kept, text, &whole);
        let offered = fits.map(|at| (at as u64 + 1, Box::new(Told::of(kept[at].clone()))));
        self.told_of(i, kept);
        self.puts_to_the_user(About::PolicyWrite {
            agent: i,
            text: text.into(),
            kept: offered,
        });
    }

    /// Whether the agents do nothing with the mouse and the keyboard until the user has said whether a
    /// policy is kept, or has had the time to.
    pub(in crate::session) fn policy_leaves_the_hand(&self) -> bool {
        let keeps = |about: &About| matches!(about, About::PolicyKeep { .. });
        self.questions.has_a_turn(keeps)
    }

    /// The user has said whether one is written for agent `i`, or has not for so long. `kept`: the
    /// number of the one that was offered.
    pub(in crate::session) fn policy_written_or_not(
        &mut self,
        i: usize,
        kept: Option<u64>,
        word: PolicyWord,
    ) {
        let task = self.task.as_mut().expect("the question is of a task");
        // The time it stood was the user's.
        task.idle_since = Instant::now();
        self.agents[i].mind.wakes();
        match word {
            PolicyWord::Said(PolicyAnswer::NotNow) => {
                let (_, asked) = (self.policy.asked.take()).expect("the question was about it");
                let note = format!(
                    "The user was asked whether a policy is to be written for what you asked \
                     (`{asked}`), and said not now. Go on by yourself, step by step, and ask for \
                     none again in this task."
                );
                self.tell(Whom::Agent(i), note);
                self.policy.asks.declined = true;
            }
            PolicyWord::Said(PolicyAnswer::UseKept) => {
                self.policy.asks.chosen = kept;
            }
            _ => {}
        }
    }

    /// The user says something while they are asked whether one is written: the agent reads whether
    /// that is a yes, as it does with what it asks itself.
    pub(in crate::session) fn policy_hears(&mut self) {
        if !self.policy_unasked() {
            return;
        }
        let (agent, asked) = (self.policy.asked.take()).expect("the question was about it");
        self.policy.left = Some((asked, IN_WORDS.into()));
        self.policy.asks.in_words = Some((agent, false));
    }

    /// What the question was about does not come any more. Returns whether the user had seen it.
    pub(super) fn policy_unasked(&mut self) -> bool {
        self.take_back_questions(|about| matches!(about, About::PolicyWrite { .. }))
    }

    // ---- after ----

    /// What later policies may use of the one that is over, which `engine` ran: itself, for what it
    /// was asked for, and its functions that say what they do. Where the user is asked, all of it
    /// waits for their word.
    pub(super) fn policy_kept(&mut self, engine: &Engine) {
        let policy = self.config.policy.as_ref();
        let Some((policy, folder)) = policy.and_then(|it| Some((it, it.folder.clone()?))) else {
            return;
        };
        let asks = policy.ask_to_keep == Some(true) && self.config.attended;
        let days = policy.waits_days;
        let slot = self.policy.slot.as_ref().expect("the caller has one");
        let day = self.day();
        let task = self.task.as_ref().map_or("", |task| task.text.trim());
        let of = kept::Of {
            wanted: (asks || slot.acts > 0).then_some(&slot.wanted),
            by: &slot.by,
            day: &day,
            task: task.lines().next().unwrap_or_default(),
            from: slot.from.as_deref(),
        };
        if asks {
            // Those whose time is up are nothing to compare with.
            shelf::waiting(&folder, days);
        }
        let made = kept::keep(engine, &folder, of, asks);
        self.record(match &made {
            Ok(made) => json!({
                "kind": "policy", "event": if asks { "waits" } else { "kept" }, "tools": made.tools,
                "policy": made.policy.as_ref()
                    .map(|it| json!({"for": it.wanted, "score": it.score})),
            }),
            Err(error) => {
                json!({"kind": "policy", "event": "not_kept", "why": error.to_string()})
            }
        });
        if let Some((policy, before)) = made.ok().and_then(|made| Some((made.policy?, made.before)))
            && asks
        {
            self.policy_to_keep(slot.task, policy, before);
        }
    }

    /// Asks whether `policy` is kept, that worked for the task `of`. One that no task is under way for
    /// any more is asked about in Settings alone.
    fn policy_to_keep(&mut self, of: Option<u64>, policy: Kept, before: Option<Kept>) {
        let task = self.task.as_ref().filter(|task| of == Some(task.id));
        let Some(task) = task else {
            // Live's own, which has no task on the card.
            if of.is_none() {
                self.notice(say!("notice.policy_over", title = &policy.title));
            }
            return;
        };
        self.puts_to_the_user(About::PolicyKeep {
            task: task.id,
            name: policy.name.clone(),
            policy: Box::new(Told::of(policy)),
            before: before.map(|before| Box::new(Told::of(before))),
        });
    }

    /// The kept policy of this name is begun from.
    pub(super) fn policy_used(&self, name: &str) {
        let policy = self.config.policy.as_ref();
        if let Some(folder) = policy.and_then(PolicyConfig::told_from) {
            // It says no more than when that was.
            let _ = kept::used(folder, name, &self.day());
        }
    }

    pub(in crate::session) fn day(&self) -> String {
        let now = self.clock.local();
        now.split_whitespace().next().unwrap_or_default().into()
    }

    /// The user has said whether the policy of this name is kept, that waits in the shelf. Settings may
    /// have been asked first.
    pub(in crate::session) fn policy_decided(&mut self, name: &str, keeps: bool) {
        let config = self.config.policy.as_ref();
        let Some(folder) = config.and_then(|policy| policy.folder.as_ref()) else {
            return;
        };
        if (shelf::waiting(folder, u64::MAX).iter()).any(|it| it.name == name)
            && let Err(why) = shelf::decide(folder, name, keeps)
        {
            self.notice(say!("notice.policy_not_kept", why = why.to_string()));
        }
    }
}
