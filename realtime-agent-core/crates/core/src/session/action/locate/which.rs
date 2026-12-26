//! Which of several controls a target is, asked of whom [`crate::Config::choose`] names: one
//! question (`crate::which`), and its sure answer is taken. Unsure, none of them, late, failed,
//! or nobody to ask now: as if nobody were configured.

use serde_json::json;

use super::{NOWHERE, Session, Wait};
use crate::ability::{Answer, NoAnswer};
use crate::locate::Fit;
use crate::session::checks::asks::{Purpose, Put, said};
use crate::which::{self, MOST, Several};

impl Session {
    /// Asks which of the controls that fit the target `id` is. False when that cannot be asked.
    pub(super) fn ask_which(&mut self, id: u64) -> bool {
        let Some((ability, wait)) = self.locates.choose.clone() else {
            return false;
        };
        let out = &self.locates.out[&id];
        let controls = &out.flow.several;
        // Their places are those of a screen laid out so.
        let frame = self.world.frame.as_ref();
        let Some(frame) = frame.filter(|frame| frame.meta.geometry == out.geometry) else {
            return false;
        };
        if controls.len() > MOST || self.over_budget() || self.screen_hidden() {
            return false;
        }
        let task = self.task.as_ref().filter(|_| self.live());
        let wants: Vec<String> = match task {
            Some(task) => (std::iter::once(&task.text).chain(&task.user).cloned()).collect(),
            None => self.live_request().into_iter().collect(),
        };
        let last = self.agents[out.agent].mind.last.as_ref();
        let inquiry = Several {
            wants: &wants,
            before: &last.map_or(Vec::new(), |last| self.results(last).0),
            line: &out.line,
            said: &out.flow.want.said,
            at: Some(out.flow.want.at).filter(|at| *at != NOWHERE),
            controls,
            window: out.flow.window(),
            image: out.geometry.image,
        }
        .inquiry(&frame.jpeg);
        let put = Put {
            agents: vec![out.agent; ability.bills(&inquiry).len()],
            ability,
            inquiry,
            basis: out.frame,
            limit: Some(wait),
            purpose: Purpose::Which {
                target: id,
                said: out.flow.want.said.clone(),
            },
            step: None,
        };
        let question = self.put_question(put);
        let out = self.locates.out.get_mut(&id).expect("seen above");
        out.wait = Wait::Asked(question);
        true
    }

    /// There is an answer which of them the target `id` is, or there will be none.
    pub(in crate::session) fn which_answered(
        &mut self,
        id: u64,
        answers: Result<Vec<Answer>, NoAnswer>,
    ) {
        // The budget may have run out with the answer, and all is then taken back.
        let Some(out) = self.locates.out.get_mut(&id) else {
            return;
        };
        out.wait = Wait::Nothing;
        let which = answers.as_ref().ok();
        let which = which.and_then(|answers| which::chosen(&answers[0]));
        let next = out.flow.chosen(which);
        let record = json!({
            "kind": "locate",
            "event": "which",
            "said": out.flow.want.said,
            "of": out.flow.several.iter().map(Fit::name).collect::<Vec<_>>(),
            "chosen": which.and_then(|k| out.flow.several.get(k)),
            "answer": said(&answers),
        });
        self.record(record);
        self.locate_next(id, next);
    }
}
