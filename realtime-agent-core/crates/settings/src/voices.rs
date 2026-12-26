//! Who talks with the user in Live when the model that is chosen for it has no key: another voice
//! whose key is there, for as long as that is so. Nothing is written for it, and the team's own model
//! talks again in the first session that starts once its key is there.

use std::path::Path;

use ra_core::Config;
use ra_model::{Account, ModelConfig, Said, called, used::Used};
use ra_words::say;

use crate::catalogue::{Catalogue, Switched, known};

fn has_key(model: &ModelConfig) -> bool {
    let key = model.known().key;
    key.is_none_or(|key| ra_model::keys::find(&key).is_some())
}

/// The one of `models` that talks in the place of `chosen`, the first in the app's list that can; none
/// while the key of that is there, or nobody else's either.
pub(crate) fn instead<'a>(chosen: &str, models: &[&'a ModelConfig]) -> Option<&'a ModelConfig> {
    let own = models.iter().find(|model| model.name == chosen)?;
    if has_key(own) {
        return None;
    }
    let others = models.iter().filter(|model| model.provider.is_live());
    let others = others.filter(|model| has_key(model));
    // One that is not in the list comes last.
    let place = |model: &&&ModelConfig| Said::place(&model.model).unwrap_or(usize::MAX);
    others.min_by_key(place).copied()
}

/// Lets that one talk in this session, whose configuration is at `beside` or next to it; a model of
/// an account that the configuration has no entry of joins `models`.
pub(crate) fn stand_in(
    session: &mut Config,
    models: &mut Vec<ModelConfig>,
    beside: &Path,
    switched: &Switched,
) {
    let mut agents = session.agents.iter_mut();
    let Some(agent) = agents.find(|agent| agent.live.is_some()) else {
        return;
    };
    let chosen = Used::model_of(&agent.model).to_owned();
    if models
        .iter()
        .all(|model| model.name != chosen || has_key(model))
    {
        return;
    }
    let catalogue = Catalogue::read(beside, models, switched);
    let new = catalogue.entries(models).into_iter();
    let new = new.map(|entry| serde_json::from_value(entry).expect("an entry of our own"));
    let new: Vec<ModelConfig> = new.collect();
    let there = models.iter().chain(&new);
    let there: Vec<_> = there
        .filter(|one| !catalogue.is_off(&one.name) || one.name == chosen)
        .collect();
    let Some(other) = instead(&chosen, &there).cloned() else {
        return;
    };
    agent.model.clone_from(&other.name);
    if models.iter().all(|model| model.name != other.name) {
        models.push(other.with_profile());
    }
}

/// The voices the app knows, as its list has them, and `chosen` with them: what a key is wanted for.
pub(crate) fn all(chosen: &ModelConfig) -> String {
    let mut voices: Vec<(usize, String)> = Vec::new();
    for account in Account::all() {
        for listed in known(account).iter().filter(|listed| listed.live) {
            if let Some(place) = Said::place(&listed.id) {
                let title = called(&listed.id);
                let of = account.company.clone();
                let of = of.unwrap_or_else(|| account.title.shown());
                voices.push((place, say!("live.voice_of", title = title, of = of).shown()));
            }
        }
    }
    voices.sort_by_key(|(place, _)| *place);
    let mut voices: Vec<_> = voices.into_iter().map(|(_, voice)| voice).collect();
    if Said::place(&chosen.model).is_none() {
        voices.push(chosen.called().into());
    }
    voices.join(&say!("live.voice_and").shown())
}
