//! What each model is shown of the screen: what its own configuration says (`observation`),
//! whichever agent it is asked for. An agent's is in its configuration; that of its backup is
//! resolved here.

use ra_model::{Model, Observation, Part, Role, Turn};

use crate::config::AgentConfig;

/// Why a model that is shown the picture alone has no `find`.
pub(in crate::session) const NO_FIND: &str = "answers from the list of controls, and you are shown the picture \
                                  alone: point at what you see";

/// What `backup` is shown in place of the agent's `own` model: what its configuration says, and
/// when that says nothing, what is set for the agent and not for its model.
pub(in crate::session) fn backup(
    agent: &AgentConfig,
    own: &dyn Model,
    backup: &dyn Model,
) -> Observation {
    let set = agent
        .observation
        .filter(|&seen| own.observation() != Some(seen));
    backup.observation().or(set).unwrap_or_default()
}

/// A request's text for a model that is shown the picture alone: what a search found
/// ([`crate::prompt::found`]) is of the list of controls.
pub(in crate::session) fn without_finds(turns: &mut [Turn], text: &mut String) {
    let said = turns.iter_mut().filter(|turn| turn.role == Role::User);
    let texts = said
        .flat_map(|turn| &mut turn.parts)
        .filter_map(|part| match part {
            Part::Text(text) => Some(text),
            Part::Jpeg(_) => None,
        });
    for text in texts.chain([text]) {
        if !text.contains(FOUND) {
            continue;
        }
        let lines = text.split_inclusive('\n');
        *text = lines
            .map(|line| match line.split_once(FOUND) {
                Some((find, _)) => format!(
                    "{find} -> what it found is in the list of controls, which you are not \
                     shown: go by the screenshot\n"
                ),
                None => line.to_string(),
            })
            .collect();
    }
}

/// How the result of a search that found something begins, after its line.
const FOUND: &str = " -> found #";
