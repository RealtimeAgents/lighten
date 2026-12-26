//! Who can stand where a model is picked, and how each can be used there: `models` of
//! `team.get` (docs/code/bridge.md). A model is known to the user by its real name,
//! and how it is used are values it takes itself, as a part of a team has some.

use std::collections::BTreeMap;

use ra_core::classes::{Kind, Parameter};
use ra_core::page::{Item, Section};
use ra_model::{Account, Effort, Faster, ModelConfig, Observation, Said, used};
use ra_words::{Wording, say};
use serde_json::{Map, Value, json};

use crate::catalogue::Offer;
use crate::entry::{POLICY, param_shown, section_shown};
use crate::team::Sheet;
use crate::voices;

const SEES: &str = used::HOW[0];
const EFFORT: &str = used::HOW[1];
const FAST: &str = used::HOW[2];

/// How much a model thinks, as Settings offers it. A file can say any of [`Effort`].
const EFFORTS: [Effort; 4] = [Effort::None, Effort::Low, Effort::Medium, Effort::High];
const SEEN: [Observation; 4] = [
    Observation::ScreenshotA11yTree,
    Observation::Screenshot,
    Observation::A11yTree,
    Observation::Som,
];

/// Whether a model is given pictures of the screen.
pub(crate) fn sees(model: &ModelConfig) -> bool {
    let usual = || Observation::usual(&model.model);
    model.observation.unwrap_or_else(usual) != Observation::A11yTree
}

/// How a model in this place can be used otherwise than it is; none for a value that names no model.
pub(crate) fn options(prefix: &str, param: &Parameter) -> Option<Vec<&'static str>> {
    Some(match param.kind {
        // They look at the picture with whoever writes policies.
        Kind::PictureModel if prefix == POLICY && param.name == "model" => used::HOW.into(),
        // Asked about a picture, whatever the model is given otherwise.
        Kind::PictureModel | Kind::JudgeModel => vec![EFFORT, FAST],
        Kind::Models | Kind::OrderedModels | Kind::Members => used::HOW.into(),
        kind if kind.one_model() => used::HOW.into(),
        _ => return None,
    })
}

/// Whether a model can stand in a place of this kind: a Live one where one talks or acts by itself,
/// one that only decides where yes or no is asked, and nowhere one that is asked and cannot answer.
fn fits(kind: Kind, model: &ModelConfig) -> bool {
    let provider = model.provider;
    if provider.decides() {
        return kind == Kind::JudgeModel;
    }
    match kind {
        Kind::AnyModel => true,
        Kind::LiveModel => provider.is_live(),
        Kind::PictureModel | Kind::JudgeModel => !provider.is_live() && sees(model),
        Kind::Models | Kind::OrderedModels | Kind::Members => provider.answers(),
        _ => !provider.is_live(),
    }
}

/// `model` without how it is used: entries that are equal so are one model to the user.
fn plain(model: &ModelConfig) -> ModelConfig {
    let tier = Faster::of(model.provider, &model.base_url);
    ModelConfig {
        name: String::new(),
        title: None,
        observation: None,
        effort: None,
        extra: match tier {
            Some(tier) => tier.asked(model.extra.as_ref(), false),
            None => model.extra.clone(),
        },
        ..model.clone()
    }
}

/// What the user tells the models of a list apart by, worked out once for all of them.
pub(crate) struct Told {
    /// By name: the first entry of the same model, which may be itself, and the title.
    models: BTreeMap<String, (String, String)>,
}

impl Told {
    pub fn of(models: &[ModelConfig]) -> Self {
        let mut firsts: Vec<&ModelConfig> = Vec::new();
        let mut seen: BTreeMap<&str, Vec<(ModelConfig, &ModelConfig)>> = BTreeMap::new();
        let mut same = Vec::new();
        for model in models {
            let (alike, own) = (seen.entry(&model.model).or_default(), plain(model));
            let first = alike.iter().find(|(other, _)| *other == own);
            same.push(match first {
                Some((_, first)) => *first,
                None => {
                    alike.push((own, model));
                    firsts.push(model);
                    model
                }
            });
        }
        let title = |model: &ModelConfig| model.called().to_owned();
        let with_place = |model: &ModelConfig| format!("{} · {}", model.called(), model.from());
        let count = |of: &dyn Fn(&ModelConfig) -> String| {
            let mut count: BTreeMap<String, usize> = BTreeMap::new();
            for model in &firsts {
                *count.entry(of(model)).or_default() += 1;
            }
            count
        };
        let (titles, places) = (count(&title), count(&with_place));
        // A second one of the same title has also where it is reached, and one that is there twice
        // even so what its entry calls it. One that is another once more is that to the user.
        let shown = |of: &ModelConfig| {
            let (title, with_place) = (title(of), with_place(of));
            match (titles[&title] > 1, places[&with_place] > 1) {
                (false, _) => title,
                (true, false) => with_place,
                (true, true) => format!("{with_place} · {}", of.name),
            }
        };
        let told = models.iter().zip(same);
        let told = told.map(|(model, of)| (model.name.clone(), (of.name.clone(), shown(of))));
        Self {
            models: told.collect(),
        }
    }

    /// What the user reads for one of them: its title, where it is reached, the entry it is once
    /// more. Of one that is talked with its provider's id of it, `who` gets what is said and shown
    /// (what the user's yes is kept for), that company, what it costs, and which voices there
    /// are.
    fn shown(&self, model: &ModelConfig) -> Map<String, Value> {
        let (first, title) = &self.models[&model.name];
        let same = Some(first).filter(|first| **first != model.name);
        let mut shown = json!({"title": title, "from": model.from(), "same_as": same});
        if model.provider.is_live() {
            let account = Account::of(model);
            let company = account.and_then(|account| account.company.as_ref());
            let costs = Said::of(&model.model).and_then(Said::talk_costs);
            shown["model"] = json!(model.model);
            shown["who"] = json!(account.map_or_else(|| model.from(), |it| it.id.clone()));
            shown["voices"] = json!(voices::all(model));
            shown["company"] = json!(company);
            shown["talk_costs"] = json!(costs.map(Wording::shown));
        }
        shown.as_object().cloned().unwrap_or_default()
    }

    /// The same, and what is known of the model.
    pub fn known(&self, model: &ModelConfig) -> Value {
        let mut known = json!(model.known());
        let fields = known.as_object_mut().expect("it has fields");
        fields.extend(self.shown(model));
        known
    }
}

/// The ways a model can be used, with what it does when nobody says. What it sees few people change.
fn how(model: &ModelConfig) -> (Vec<Parameter>, Vec<Section>) {
    let (mut params, mut items, mut more) = (Vec::new(), Vec::new(), Vec::new());
    let title = |name: &str| say!(&format!("use.{name}"));
    let words = |words: &[String], end: &str| -> BTreeMap<String, Wording> {
        let words = words.iter();
        words
            .map(|word| (word.clone(), say!(&format!("use.{word}{end}"))))
            .collect()
    };
    let choice = |name: &str, choices: Vec<String>, default: Option<String>| {
        let param = Parameter {
            choices: choices.clone(),
            default: default.as_ref().map(|default| json!(default)),
            ..Parameter::new(name, Kind::Enum, title(name), "")
        };
        let item = Item {
            labels: words(&choices, ""),
            short: words(&choices, "_short"),
            ..Item::new(name)
        };
        (param, item)
    };
    let known = model.known();
    // One that takes no pictures has nothing to choose from.
    if !model.provider.decides() && known.pictures != Some(false) {
        let word = |seen: &Observation| {
            let word = json!(seen);
            word.as_str().expect("a word").to_owned()
        };
        let own = model
            .observation
            .unwrap_or_else(|| Observation::usual(&model.model));
        let (param, item) = choice(SEES, SEEN.iter().map(word).collect(), Some(word(&own)));
        params.push(param);
        more.push(item);
    }
    let own = model.clone().with_profile().effort;
    let takes = |effort: &Effort| model.efforts().is_none_or(|all| all.contains(effort));
    let mut efforts: Vec<_> = EFFORTS.into_iter().filter(takes).collect();
    if !model.provider.decides() && !model.provider.is_live() && !efforts.is_empty() {
        efforts.extend(own.filter(|own| !efforts.contains(own)));
        efforts.sort();
        let efforts = efforts
            .iter()
            .map(|effort| effort.word().to_owned())
            .collect();
        let own = own.map(|own| own.word().to_owned());
        let (param, item) = choice(EFFORT, efforts, own.clone());
        params.push(match own {
            Some(_) => param,
            None => param.or_none(title("effort_none")),
        });
        items.push(item);
    }
    if let Some(pace) = known.faster {
        let param = Parameter::new(FAST, Kind::Flag, title(FAST), pace.costs);
        params.push(param.starts_as(pace.on));
        items.push(Item {
            short: [("true".to_owned(), title("fast_short"))].into(),
            ..Item::new(FAST)
        });
    }
    let page = [Section::new("", items), Section::new("", more).folded()];
    (
        params,
        page.into_iter()
            .filter(|one| !one.items.is_empty())
            .collect(),
    )
}

impl Sheet {
    /// What the user reads for the model of this name; a name nothing has is itself.
    pub(crate) fn title(&self, name: &str) -> String {
        let told = self.told.models.get(name);
        told.map_or_else(|| name.into(), |(_, title)| title.clone())
    }

    /// The names of those that can be picked for `param`, one of the group `prefix`: whoever is on
    /// for the menus and can do this, and the one that has the place now. A model is there once: as
    /// the entry that has the place, or the first that can.
    pub(crate) fn offered(
        &self,
        prefix: &str,
        param: &Parameter,
        value: Option<&Value>,
    ) -> Vec<&str> {
        let writes = prefix == POLICY;
        let has = value.map(|value| param.named(value)).unwrap_or_default();
        let has = |of: &str| has.iter().any(|(_, _, name)| *name == of);
        let can = self.models.iter().filter(|model| {
            fits(param.kind, model)
                && (!writes || model.provider.answers())
                && (has(&model.name) || !self.catalogue.is_off(&model.name))
        });
        let mut offered: Vec<&str> = can.map(|model| model.name.as_str()).collect();
        let first = |name: &str| self.told.models[name].0.as_str();
        let mut once: BTreeMap<&str, &str> = BTreeMap::new();
        for name in &offered {
            let one = once.entry(first(name)).or_insert(name);
            if has(name) && !has(one) {
                *one = name;
            }
        }
        offered.retain(|name| has(name) || once[first(name)] == *name);
        offered
    }

    /// Everybody there is, as Settings shows them.
    pub(crate) fn offers(&self) -> Vec<Value> {
        let offers = self.models.iter().map(|model| {
            let (params, page) = how(model);
            let page: Vec<_> = page.iter().map(|one| section_shown(one, "")).collect();
            let mut offer = self.told.shown(model);
            let of = self.catalogue.of(model);
            let more = json!({
                "name": model.name, "model": model.model,
                "can": of.map(Offer::can).unwrap_or_default(),
                "speed": of.and_then(Offer::speed), "cost": of.and_then(Offer::cost),
                "source": Account::of(model).map(|account| &account.id),
                "params": params.iter().map(param_shown).collect::<Vec<_>>(), "page": page,
            });
            offer.extend(more.as_object().cloned().unwrap_or_default());
            offer.into()
        });
        offers.collect()
    }
}
