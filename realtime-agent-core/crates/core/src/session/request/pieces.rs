//! The pieces of an agent's request: [`Session::compose`] puts them together for an agent with a
//! model, and `info.rs` gives them one by one to a team that thinks up its steps itself.

use bytes::Bytes;
use ra_commands::Points;
use ra_model::{Model, Observation, Part};
use ra_protocol::{FrameId, Frontmost, Micros, Party, Point};
use tokio::time::Instant;

use crate::config::AgentConfig;
use crate::prompt::{self, Controls, Now};
use crate::session::screen::looks::Showed;
use crate::session::screen::recent;
use crate::session::task::{awaited, began, keep_going, persistent};
use crate::session::{Seen, Session, live, policy};

/// What goes with the screen in one request.
pub(in crate::session) struct Beside<'a> {
    /// What `recent` gave.
    pub(in crate::session) sheet: Option<&'a recent::Sheet>,
    /// The screen when the user began their words.
    pub(in crate::session) began: Option<&'a began::Began>,
    /// What was asked to be seen.
    pub(in crate::session) showed: Showed,
    /// Who holds the right to act, in words.
    pub(in crate::session) holder: String,
    pub(in crate::session) local: String,
}

/// The screen one is made on.
pub(in crate::session) struct On<'a> {
    /// The frame that brought its picture.
    pub(in crate::session) picture: FrameId,
    pub(in crate::session) image: [u32; 2],
    pub(in crate::session) age_ms: u64,
    pub(in crate::session) frontmost: Option<&'a Frontmost>,
    pub(in crate::session) controls: Controls<'a>,
    pub(in crate::session) pointer: Option<Point>,
}

/// The end of the instructions of an agent's request to this model: what its own configuration adds.
pub(in crate::session) fn of_its_own(model: &dyn Model) -> String {
    let told = model.instruction();
    told.map_or_else(String::new, |told| format!("\n\n{told}"))
}

/// How long before `now` a frame was captured, by the shell's clock and then by ours.
fn age_ms(captured_us: Micros, sent_us: Micros, received: Instant, now: Instant) -> u64 {
    let in_transit_ms = sent_us.saturating_sub(captured_us) / 1000;
    in_transit_ms + (now - received).as_millis() as u64
}

impl live::Basis {
    pub(in crate::session) fn age_ms(&self, now: Instant) -> u64 {
        age_ms(self.captured_us, self.sent_us, self.received, now)
    }
}

impl Session {
    /// The task in the user's words, with the tasks before it, what they said to it since, what else
    /// is `told`, and the part of it that is meant.
    pub(in crate::session) fn lead(
        &self,
        task: &str,
        said: &[String],
        told: &str,
        part: &str,
    ) -> String {
        let mut lead = self.memories_told();
        lead.push_str(&self.earlier.told());
        lead.push_str(&format!("Task: {task}\n"));
        // What the user said since stays in every request: the replies it came with age out.
        for said in said {
            lead.push_str(&format!("The user also said: {said}\n"));
        }
        lead.push_str(told);
        lead.push_str(part);
        lead.push('\n');
        lead
    }

    /// Who holds the right to act, for agent `i`.
    pub(in crate::session) fn holder_told(&self, i: usize, acting: bool) -> String {
        if self.has_right(i) {
            format!("You hold the right to act.{}", self.stands_told())
        } else if acting {
            "You are about to get the right to act; your actions run once you have it.".to_string()
        } else {
            match self.right.holder() {
                Party::Agent { name } => {
                    format!("`{name}` holds the right to act; you cannot act.")
                }
                _ => "You cannot act.".to_string(),
            }
        }
    }

    /// The newest screen.
    pub(in crate::session) fn on_the_newest<'a>(&'a self, frame: &'a Seen, now: Instant) -> On<'a> {
        On {
            picture: self.world.picture,
            image: frame.meta.geometry.image,
            age_ms: age_ms(frame.meta.captured_us, frame.sent_us, frame.received, now),
            frontmost: frame.meta.frontmost.as_ref(),
            controls: self.controls(),
            pointer: frame.meta.pointer,
        }
    }

    /// What agent `i` is told of what this session has, after its instructions.
    pub(in crate::session) fn told_of_the_session(&self, i: usize, acting: bool) -> String {
        let mut system = String::new();
        if acting && self.config.policy.is_some() {
            system.push_str(policy::ACTOR);
        }
        let rules = self.rules();
        if acting && rules.kept_to_its_list {
            system.push_str(keep_going::LIST);
        }
        if acting && rules.waits_long {
            system.push_str(persistent::ACTOR);
            if self.judge.is_some() {
                system.push_str(&self.config.told(awaited::ACTOR));
                if self.config.persistent_watches > 1 {
                    system.push_str(&awaited::several(self.config.persistent_watches));
                }
            }
        }
        if acting && self.has_list() {
            system.push_str(ra_commands::goals::GRAMMAR);
            system.push('\n');
        }
        if acting && self.has_cli_agents() {
            system.push_str(&self.jobs_told());
        }
        if self.reads_pages {
            system.push_str(&self.page_told());
        }
        system.push_str(&self.looks_told());
        if acting {
            system.push_str(&self.memory_told());
        }
        if let Some(tools) = self.tools_for(i) {
            for tool in tools.keys() {
                let form = if tool == "select" {
                    r#"{"question":"...","candidates":["id1","id2"]}"#
                } else {
                    "QUESTION"
                };
                system.push_str(&format!("\nconsult {tool} {form} - read-only. End this reply and use its answer with the next screenshot."));
            }
        }
        system
    }

    /// The instructions of agent `i` for a model that is shown this of the screen, with `more`
    /// after them.
    pub(in crate::session) fn instructions(
        &self,
        i: usize,
        acting: bool,
        others: &[(&str, bool)],
        observation: Observation,
        more: &str,
    ) -> String {
        let agent = &self.agents[i];
        let config = AgentConfig {
            observation: Some(observation),
            ..agent.config.clone()
        };
        // One that was given work and may act has the same instructions with the hand and
        // without.
        let works = self.members.ends(i).is_some();
        let own = match works && !agent.config.may_act {
            true => prompt::looks_on(&config),
            false => prompt::system(
                &config,
                acting || works,
                !self.path(i).locate.is_empty(),
                others,
                &self.config,
                self.platform,
            ),
        };
        own + more
    }

    /// The screen `on` for a model that writes `points` and is shown this of it, with `picture`
    /// where that is one: the text with the screenshot says how. `text` goes before it.
    pub(in crate::session) fn screen_parts(
        &self,
        mut text: String,
        on: &On<'_>,
        beside: &Beside<'_>,
        points: Points,
        observation: Observation,
        picture: Option<Bytes>,
    ) -> Vec<Part> {
        let mut parts = Vec::new();
        let sheet = beside.sheet;
        let pictures = [
            sheet.map(|sheet| (format!("{}\n", sheet.text), Some(sheet.jpeg.clone()))),
            (beside.began).and_then(|began| self.began_parts(began, points, on.picture)),
        ];
        // A model that takes no picture gets none of these either.
        for (words, jpeg) in pictures
            .into_iter()
            .flatten()
            .filter(|(_, p)| picture.is_some() || p.is_none())
        {
            text.push_str(&words);
            if let Some(jpeg) = jpeg {
                parts.push(Part::Text(std::mem::take(&mut text)));
                parts.push(Part::Jpeg(jpeg));
            }
        }
        text.push_str(&prompt::now(&Now {
            local: &beside.local,
            image: on.image,
            points,
            age_ms: on.age_ms,
            frontmost: on.frontmost,
            controls: on.controls,
            observation,
            held: &self.world.held,
            holder: &beside.holder,
            pointer: on.pointer,
        }));
        parts.push(Part::Text(text));
        if let Some(picture) = picture {
            parts.push(Part::Jpeg(picture));
            parts.extend(beside.showed.parts());
        }
        parts
    }
}
