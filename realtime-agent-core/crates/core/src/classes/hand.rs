//! `session.hand`: the small models that help with every action, whichever way the models work
//! together ([`super`]) and in Live too. What finds a thing on the screen, what checks an action
//! before it is done, what looks at its result, and what answers whether a task is over. None of
//! them is needed: with nothing filled in, no request is sent and none is changed.
//!
//! Settings shows them as a group of their own, from what is declared here.

use std::collections::BTreeMap;
use std::path::Path;

use ra_model::used;
use ra_words::{Wording, say};
use serde::de::{DeserializeOwned, Deserializer, Error as _};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

use super::files;
use super::text::Object;
use super::{Class, Kind, Lowered, Parameter, Values};
use crate::ability::AskConfig;
use crate::checks::{Binding, Capability, Require, Rule, Scope, Trigger};
use crate::page::{Item, Section};
use crate::{AgentConfig, Config, PointerConfig, Thresholds};

/// What the helpers are asked, by the names the records have for it.
pub(super) const POINT: &str = "normal.point";
pub(super) const AUDIT: &str = "normal.audit";
const OUTCOME: &str = "normal.outcome";

/// How long one of them has to answer.
const TIMEOUT_MS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandConfig {
    /// How the place of an action is found, in the order it is tried: the first that finds it is
    /// taken. For now what can be put in is `text` and models, one of each kind, between `name` and
    /// `own_point`.
    #[serde(deserialize_with = "finders")]
    pub find: Vec<Finder>,
    /// Asked before every action, Live's too, whether it is what the user asked for. One without
    /// the votes it needs is not done.
    #[serde(deserialize_with = "asked", serialize_with = "short")]
    pub check: Option<Asked>,
    /// Asked after every action, Live's too, whether it did what it was for, before the next one.
    #[serde(deserialize_with = "asked", serialize_with = "short")]
    pub verify: Option<Asked>,
    /// Answers short yes/no questions about the screen ([`Config::judge`]).
    #[serde(deserialize_with = "judge", serialize_with = "short_judge")]
    pub judge: Option<Judge>,
    /// The main model can put a question of its own to those of `check` and `verify`, and to the
    /// one that finds every click.
    pub may_ask: bool,
}

impl Default for HandConfig {
    fn default() -> Self {
        Self {
            find: USUAL.to_vec(),
            check: None,
            verify: None,
            judge: None,
            may_ask: true,
        }
    }
}

const USUAL: [Finder; 4] = [
    Finder::Number,
    Finder::Point,
    Finder::Name,
    Finder::OwnPoint,
];

/// One way to find where an action lands.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(into = "Value")]
pub enum Finder {
    /// The control with the number the model wrote.
    Number,
    /// The control at the point the model wrote.
    Point,
    /// The control the model named.
    Name,
    /// Where several controls fit as well, by name and by place, models say which is meant
    /// ([`Config::choose`]).
    Choose(AskConfig),
    /// Where the text on the picture says the name that no control has ([`Config::find_text`]).
    Text,
    /// A model looks for it on the picture, when nothing before it can say.
    Model(PointerConfig),
    /// A model looks for it on the picture before every click, and what it says counts.
    Always(PointerConfig),
    /// The point the model wrote, whatever is there.
    OwnPoint,
}

/// Who is asked one question, and how many of them have to say yes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    #[serde(deserialize_with = "askers")]
    pub ask: Vec<Asker>,
    pub votes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asker {
    pub model: String,
    /// What the records call it. Left out: `reviewer` or `verifier`, with a number after it from
    /// the second on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Added to what it is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Judge {
    pub model: String,
    /// [`Config::judge_thresholds`].
    #[serde(default = "yes")]
    pub yes: f64,
    #[serde(default = "no")]
    pub no: f64,
}

fn yes() -> f64 {
    Thresholds::default().yes
}

fn no() -> f64 {
    Thresholds::default().no
}

// MARK: As the file has them. A model with nothing more to say about it is its name.

fn read<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn asker(value: Value) -> Result<Asker, String> {
    match used::by_name(value)? {
        Value::String(model) => Ok(Asker::new(&model)),
        more => read(more),
    }
}

impl Asker {
    pub(super) fn new(model: &str) -> Self {
        Self {
            model: model.into(),
            name: None,
            instruction: None,
        }
    }

    fn short(&self) -> Value {
        used::written(match self {
            Self {
                model,
                name: None,
                instruction: None,
            } => json!(model),
            more => json!(more),
        })
    }
}

fn askers<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Asker>, D::Error> {
    let all = Vec::<Value>::deserialize(from)?.into_iter();
    all.map(asker)
        .collect::<Result<_, _>>()
        .map_err(D::Error::custom)
}

fn asked<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Asked>, D::Error> {
    let read = |value: Value| {
        let asked: Asked = match value.get("ask") {
            Some(_) => read(value)?,
            None => Asked {
                ask: vec![asker(value)?],
                votes: 1,
            },
        };
        match asked.ask.len() {
            0 => Err("ask names no model".into()),
            n if (1..=n).contains(&asked.votes) => Ok(asked),
            n => Err(format!("votes takes 1 to {n}, as many as are asked")),
        }
    };
    let value = Option::<Value>::deserialize(from)?;
    value
        .map(read)
        .transpose()
        .map_err(|e: String| D::Error::custom(e))
}

fn short<S: Serializer>(asked: &Option<Asked>, to: S) -> Result<S::Ok, S::Error> {
    let value = asked.as_ref().map(|asked| match &asked.ask[..] {
        [one] => one.short(),
        _ => json!({"ask": asked.ask.iter().map(Asker::short).collect::<Vec<_>>(), "votes": asked.votes}),
    });
    value.serialize(to)
}

fn judge<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Judge>, D::Error> {
    let read = |value| match used::by_name(value)? {
        Value::String(model) => Ok(Judge {
            model,
            yes: yes(),
            no: no(),
        }),
        more => read(more),
    };
    let value = Option::<Value>::deserialize(from)?;
    value.map(read).transpose().map_err(D::Error::custom)
}

fn short_judge<S: Serializer>(judge: &Option<Judge>, to: S) -> Result<S::Ok, S::Error> {
    let value = judge.as_ref().map(|judge| {
        used::written(if (judge.yes, judge.no) == (yes(), no()) {
            json!(judge.model)
        } else {
            json!(judge)
        })
    });
    value.serialize(to)
}

impl Finder {
    fn read(value: Value) -> Result<Self, String> {
        let mut more = match used::in_name(value)? {
            Value::String(word) => {
                let all = USUAL.iter().chain([&Self::Text]);
                return all
                    .clone()
                    .find(|f| f.word() == Some(&word))
                    .cloned()
                    .ok_or_else(|| {
                        let words: Vec<_> = all.filter_map(Self::word).collect();
                        format!(
                            "there is no {word}; there are {}, and a model as {{\"model\": NAME}}",
                            words.join(", ")
                        )
                    });
            }
            more => more,
        };
        if let Some(choose) = more.get("choose") {
            if more.as_object().is_some_and(|more| more.len() > 1) {
                return Err("{\"choose\": …} takes nothing beside it".into());
            }
            let choose = read(choose.clone()).map_err(|e| format!("{{\"choose\": …}}: {e}"))?;
            return Ok(Self::Choose(choose));
        }
        let always = more.as_object_mut().and_then(|more| more.remove("always"));
        match always {
            None | Some(Value::Bool(false)) => read(more).map(Self::Model),
            Some(Value::Bool(true)) => {
                if more.get("confirm").is_some() {
                    return Err("confirm goes with a model that is not always asked".into());
                }
                read(more).map(Self::Always)
            }
            Some(other) => Err(format!("always takes true or false, not {other}")),
        }
    }

    fn word(&self) -> Option<&'static str> {
        match self {
            Self::Number => Some("number"),
            Self::Point => Some("point"),
            Self::Name => Some("name"),
            Self::OwnPoint => Some("own_point"),
            Self::Text => Some("text"),
            Self::Choose(_) | Self::Model(_) | Self::Always(_) => None,
        }
    }
}

impl From<Finder> for Value {
    fn from(finder: Finder) -> Self {
        match &finder {
            Finder::Choose(asked) => json!({"choose": asked.short()}),
            Finder::Model(pointer) => used::written(json!(pointer)),
            Finder::Always(pointer) => {
                let mut all = json!(pointer);
                all["always"] = json!(true);
                used::written(all)
            }
            other => json!(other.word()),
        }
    }
}

fn finders<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Finder>, D::Error> {
    let all = Vec::<Value>::deserialize(from)?.into_iter();
    let all: Result<Vec<_>, _> = all.map(Finder::read).collect();
    let all = all.map_err(|e| D::Error::custom(format!("find: {e}")))?;
    let text = |f: &Finder| *f == Finder::Text;
    let choose = |f: &Finder| matches!(f, Finder::Choose(_));
    let always = |f: &Finder| matches!(f, Finder::Always(_));
    let model = |f: &Finder| matches!(f, Finder::Model(_));
    let of = |kind: fn(&Finder) -> bool| all.iter().filter(|f| kind(f)).count();
    let words = of(|f| f.word().is_some());
    let one_each = [of(text), of(choose), of(always), of(model)];
    // What the text says is asked for after the one question and before the other two.
    let in_place = all.iter().position(text).is_none_or(|at| {
        !all[..at].iter().any(|f| always(f) || model(f)) && !all[at..].iter().any(choose)
    });
    let ordered = all.starts_with(&USUAL[..3]) && all.ends_with(&USUAL[3..]);
    let usual = words == USUAL.len() + of(text) && one_each.iter().all(|n| *n <= 1);
    if ordered && in_place && usual {
        Ok(all)
    } else {
        Err(D::Error::custom(
            "find: for now it is number, point, name, then {\"choose\": MODEL}, text, a model and \
             one with \"always\": true where there are any, then own_point",
        ))
    }
}

/// The configuration's `session`, with `hand` as its helpers and every other byte as it was. What
/// is as it is without being said is not written.
fn written(session: &str, hand: &HandConfig) -> Result<String, String> {
    let session = Object::read(session)?;
    let there = session.get("hand").filter(|text| *text != "null");
    let mut text = there.unwrap_or("{}").to_owned();
    let read = |text| serde_json::from_str::<HandConfig>(text);
    let [now, usual] = [
        read(&text).map_err(|e| format!("hand: {e}"))?,
        HandConfig::default(),
    ];
    let [now, usual, new] = [json!(now), json!(usual), json!(hand)];
    for (name, value) in new.as_object().expect("it has fields") {
        if now[name] != *value {
            let said = (usual[name] != *value).then(|| value.to_string());
            text = Object::read(&text)?.with(name, said.as_deref());
        }
    }
    let empty = Object::read(&text)?.is_empty();
    Ok(session.with("hand", (!empty).then_some(text.as_str())))
}

// MARK: What the session makes of them

impl HandConfig {
    fn pointer(&self) -> Option<&PointerConfig> {
        self.find.iter().find_map(|finder| match finder {
            Finder::Model(pointer) => Some(pointer),
            _ => None,
        })
    }

    /// Who says which of several controls is meant.
    pub fn choose(&self) -> Option<&AskConfig> {
        self.find.iter().find_map(|finder| match finder {
            Finder::Choose(asked) => Some(asked),
            _ => None,
        })
    }

    /// Whether the text on the picture is looked at.
    fn text(&self) -> bool {
        self.find.contains(&Finder::Text)
    }

    /// Every model named here, whatever it is asked: each is asked about pictures of the screen.
    pub fn models(&self) -> impl Iterator<Item = &str> {
        let found = self.find.iter().flat_map(|finder| match finder {
            Finder::Always(pointer) | Finder::Model(pointer) => vec![&pointer.model],
            Finder::Choose(asked) => asked.ask.iter().collect(),
            _ => Vec::new(),
        });
        let checks = [&self.check, &self.verify].into_iter().flatten();
        let checks = checks.flat_map(|asked| asked.ask.iter().map(|asker| &asker.model));
        let judge = self.judge.iter().map(|judge| &judge.model);
        found.chain(checks).chain(judge).map(String::as_str)
    }

    fn always(&self) -> Option<&PointerConfig> {
        self.find.iter().find_map(|finder| match finder {
            Finder::Always(pointer) => Some(pointer),
            _ => None,
        })
    }

    fn finding(
        choose: Option<AskConfig>,
        text: bool,
        always: Option<PointerConfig>,
        pointer: Option<PointerConfig>,
    ) -> Vec<Finder> {
        let mut find = USUAL.to_vec();
        let more = [
            choose.map(Finder::Choose),
            text.then_some(Finder::Text),
            always.map(Finder::Always),
            pointer.map(Finder::Model),
        ];
        find.splice(3..3, more.into_iter().flatten());
        find
    }

    /// Everything filled in, for the records.
    pub(super) fn record(&self) -> Value {
        let mut whole = json!(self);
        whole["judge"] = json!(self.judge);
        whole
    }

    /// Adds the helpers to the session's agents, and what they are asked. An agent is there, and
    /// a question is asked, only for a model that is filled in. The ways for ordinary tasks come
    /// before it and Live's after, whose agent may be let ask them too.
    pub(super) fn lower(&self, into: &mut Lowered) {
        let first = into.agents.len();
        let mut tools = BTreeMap::new();
        let find = self.always().map(|pointer| Asked {
            ask: vec![Asker::new(&pointer.model)],
            votes: 1,
        });
        // Live's own actions are checked too. It finds things for itself.
        for (asked, usual, tool, key, capability, on, scope) in [
            (
                &self.check,
                "reviewer",
                "check",
                AUDIT,
                Capability::Judge,
                Trigger::ActionProposed,
                Scope::Both,
            ),
            (
                &self.verify,
                "verifier",
                "verify",
                OUTCOME,
                Capability::Verify,
                Trigger::ActionResult,
                Scope::Both,
            ),
            (
                &find,
                "locator",
                "find",
                POINT,
                Capability::Locate,
                Trigger::TargetKnown,
                Scope::Normal,
            ),
        ] {
            let Some(asked) = asked else { continue };
            // One agent for both checks when one model does them.
            let there = into.agents[first..].to_vec();
            let mut targets: Vec<String> = Vec::new();
            for (i, asker) in asked.ask.iter().enumerate() {
                let same = there.iter().find(|a| {
                    a.model == asker.model
                        && a.instruction == asker.instruction
                        && asker.name.as_ref().is_none_or(|name| *name == a.name)
                        && !targets.contains(&target(&a.name))
                });
                let name = match same {
                    Some(same) => same.name.clone(),
                    None => {
                        let name = asker.name.clone().unwrap_or_else(|| numbered(usual, i));
                        into.agents.push(AgentConfig {
                            instruction: asker.instruction.clone(),
                            ..AgentConfig::new(&name, &asker.model, false)
                        });
                        name
                    }
                };
                targets.push(target(&name));
            }
            let require = match asked.ask.len() {
                1 => Require::One,
                _ => Require::AtLeast(asked.votes),
            };
            into.checks.bindings.insert(
                key.into(),
                Binding {
                    capability,
                    targets,
                    timeout_ms: TIMEOUT_MS,
                },
            );
            into.checks.rules.push(Rule {
                scope,
                on,
                ask: key.into(),
                require,
            });
            tools.insert(tool.to_owned(), key.to_owned());
        }
        let main = into.agents.iter().find(|a| a.may_act && a.live.is_none());
        let main = main.filter(|main| !into.own_hand.contains(&main.name));
        if let Some(main) = main.filter(|_| self.may_ask && !tools.is_empty()) {
            into.checks.tools.insert(main.name.clone(), tools);
        }
    }
}

fn target(agent: &str) -> String {
    format!("agent:{agent}")
}

/// The configuration at `path` with these helpers.
pub fn save(path: &Path, hand: &HandConfig) -> Result<(), String> {
    let wrong = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
    let after = Object::read(&text).and_then(|whole| {
        let session = whole.get("session").ok_or("there is no session in it")?;
        Ok(whole.with("session", Some(&written(session, hand)?)))
    });
    files::replace(path, &text, &after.map_err(wrong)?)
}

/// `reviewer`, then `reviewer-2` and so on.
fn numbered(usual: &str, i: usize) -> String {
    match i {
        0 => usual.into(),
        i => format!("{usual}-{}", i + 1),
    }
}

impl Config {
    /// Puts what `hand` says where the session reads it, but for the agents, which are `lowered`
    /// already.
    pub(super) fn hold(&mut self, hand: HandConfig) -> Result<(), String> {
        let there = [
            self.judge.is_some(),
            self.pointer.is_some(),
            self.every_click.is_some(),
            self.choose.is_some(),
            self.find_text,
        ];
        if there.contains(&true) {
            return Err(
                "the configuration has session.hand, so judge, pointer, every_click, choose \
                 and find_text have no place beside it"
                    .into(),
            );
        }
        if let Some(judge) = &hand.judge {
            self.judge = Some(judge.model.clone());
            self.judge_thresholds = Thresholds {
                yes: judge.yes,
                no: judge.no,
            };
        }
        self.pointer = hand.pointer().cloned();
        self.every_click = hand.always().cloned();
        self.choose = hand.choose().cloned();
        self.find_text = hand.text();
        self.held = Some(hand);
        Ok(())
    }

    /// The helpers of a session whose agents are written out.
    pub(crate) fn helped(mut self) -> Result<Self, String> {
        let Some(hand) = self.hand.take() else {
            return Ok(self);
        };
        let mut lowered = Lowered {
            agents: std::mem::take(&mut self.agents),
            members: self.members.take(),
            inner: std::mem::take(&mut self.inner),
            checks: self.checks.take().unwrap_or_default(),
            code: std::mem::take(&mut self.code),
            takes: self.takes,
            open: std::mem::take(&mut self.open),
            own_hand: std::mem::take(&mut self.own_hand),
            blocks: None,
        };
        hand.lower(&mut lowered);
        self.hold(hand)?;
        Ok(self.made(lowered))
    }

    /// The session of these agents, who may ask each other nothing.
    pub(super) fn made(mut self, lowered: Lowered) -> Self {
        self.agents = lowered.agents;
        self.members = lowered.members;
        self.inner = lowered.inner;
        self.checks = Some(lowered.checks).filter(|plan| *plan != Default::default());
        self.code = lowered.code;
        self.takes = lowered.takes;
        self.open = lowered.open;
        self.own_hand = lowered.own_hand;
        self
    }
}

// MARK: In Settings

/// The questions that several can answer, and how many of them have to agree.
const CHECKS: [(&str, &str); 2] = [("check", "check_votes"), ("verify", "verify_votes")];

/// When the one model that points is asked: [`Finder::Model`], or [`Finder::Always`].
const FIND_WHEN: [&str; 2] = ["missing", "every_click"];

/// What Settings calls the model of [`Finder::Choose`].
pub fn choose_title() -> Wording {
    say!("helper.choose")
}

fn title(name: &str) -> Wording {
    say!(&format!("helper.{name}"))
}

fn info(name: &str) -> Wording {
    say!(&format!("helper.{name}_info"))
}

impl HandConfig {
    /// The helpers as Settings shows them: with the values each takes, like a class of
    /// [`super`], though no file picks it. A question that several answer is a list there.
    pub fn declared(&self) -> Class {
        let model = |name: &str, kind: Kind, called: &str| {
            Parameter::new(name, kind, title(called), info(called)).or_none(say!("class.none"))
        };
        let picture = |name: &str, called: &str| model(name, Kind::PictureModel, called);
        let (mut params, mut shown, mut more) = (Vec::new(), Vec::new(), Vec::new());
        if self.pointer().is_some() && self.always().is_some() {
            // Two different ones, which only a file can say.
            for (name, called) in [("find", "find_missing"), ("find_always", "find_always")] {
                params.push(Parameter {
                    title: title(called),
                    ..picture(name, "find")
                });
                shown.push(Item::new(name));
            }
        } else {
            params.push(picture("find", "find"));
            shown.push(Item::new("find"));
            let when = Parameter {
                choices: FIND_WHEN.map(str::to_owned).into(),
                ..Parameter::new("find_when", Kind::Enum, title("find_when"), "")
            };
            params.push(when.starts_as(FIND_WHEN[0]));
            shown.push(Item {
                labels: FIND_WHEN.map(|when| (when.to_owned(), title(when))).into(),
                ..Item::new("find_when").with("find")
            });
        }
        let text = Parameter::new("text", Kind::Flag, title("text"), "");
        params.push(text.starts_as(false));
        for ((name, votes), asked) in CHECKS.into_iter().zip([&self.check, &self.verify]) {
            // What was done is what most want looked at.
            let place = match name {
                "verify" => &mut shown,
                _ => &mut more,
            };
            place.push(Item::new(name));
            let Some(several) = asked.as_ref().filter(|asked| asked.several()) else {
                params.push(picture(name, name));
                continue;
            };
            let list = Parameter::new(name, Kind::Members, title(name), info(name));
            params.push(list.or_none(say!("class.none")));
            let least = Parameter::new(votes, Kind::Count, title(votes), "");
            let most = several.ask.len() as f64;
            params.push(least.starts_as(several.votes).between(1.0, most));
            place.push(Item::new(votes).with(name));
        }
        params.push(model("judge", Kind::JudgeModel, "judge"));
        more.push(Item::new("judge"));
        // Several that are asked at once stay as the file has them.
        if self.choose().is_none_or(|asked| asked.ask.len() == 1) {
            params.push(model("choose", Kind::JudgeModel, "choose"));
            more.push(Item::new("choose"));
        }
        params.push(Parameter::new("may_ask", Kind::Flag, title("may_ask"), "").starts_as(true));
        more.push(Item::new("may_ask"));
        Class {
            id: "hand".into(),
            version: 1,
            modes: Vec::new(),
            title: say!("block.small"),
            info: Wording::default(),
            params,
            page: vec![
                // It says what the main model is shown.
                Section::new("", [Item::new("text")]).folded(),
                Section::new(say!("block.small"), shown),
                Section::new(say!("block.small"), more).folded(),
            ],
            lower: |_, _| {},
            code: None,
        }
    }

    /// The values of what [`Self::declared`] shows.
    pub fn values(&self) -> BTreeMap<String, Value> {
        let mut values = BTreeMap::from([("may_ask".to_owned(), json!(self.may_ask))]);
        if self.text() {
            values.insert("text".into(), json!(true));
        }
        let mut set = |name: &str, value: Value| _ = values.insert(name.into(), value);
        let [pointer, always] = [self.pointer(), self.always()].map(|it| it.map(|p| &p.model));
        if pointer.is_none() && always.is_some() {
            set("find_when", json!(FIND_WHEN[1]));
        }
        for (name, model) in [
            ("find", pointer.or(always)),
            ("find_always", always.filter(|_| pointer.is_some())),
            (
                "choose",
                (self.choose().filter(|a| a.ask.len() == 1)).map(|a| &a.ask[0]),
            ),
            ("judge", self.judge.as_ref().map(|j| &j.model)),
        ] {
            if let Some(model) = model {
                set(name, used::written(json!(model)));
            }
        }
        for ((name, votes), usual, asked) in [
            (CHECKS[0], "reviewer", &self.check),
            (CHECKS[1], "verifier", &self.verify),
        ] {
            match asked {
                None => {}
                Some(asked) if asked.several() => {
                    let named = asked.ask.iter().enumerate().map(|(i, asker)| {
                        let name = asker.name.clone().unwrap_or_else(|| numbered(usual, i));
                        Asker {
                            name: Some(name),
                            ..asker.clone()
                        }
                        .short()
                    });
                    set(name, json!(named.collect::<Vec<_>>()));
                    set(votes, json!(asked.votes));
                }
                Some(asked) => set(name, asked.ask[0].short()),
            }
        }
        values
    }

    /// With other `values`, which passed [`Self::declared`]. What Settings does not show stays.
    pub fn with(&self, values: &Values) -> Self {
        // How a model is asked goes with it, whenever that is.
        let there = [self.pointer(), self.always()].into_iter().flatten();
        let how = |model: String| {
            let same = there.clone().find(|there| there.model == model);
            let how = same.or(self.pointer()).or(self.always());
            how.map_or_else(
                || PointerConfig::new(model.clone()),
                |how| PointerConfig {
                    model: model.clone(),
                    ..how.clone()
                },
            )
        };
        let every = values.text("find_when") == FIND_WHEN[1];
        let find = values.model("find").map(how);
        let (always, pointer) = match every {
            true => (find, None),
            false => (values.model("find_always").map(how), find),
        };
        // Nobody is asked about what one that is always asked finds.
        let always = always.map(|always| PointerConfig {
            confirm: true,
            ..always
        });
        let choose = match self.choose() {
            Some(several) if several.ask.len() > 1 => Some(several.clone()),
            there => values.model("choose").map(|model| match there {
                Some(asked) => AskConfig {
                    ask: vec![model],
                    ..asked.clone()
                },
                None => AskConfig::of([model]),
            }),
        };
        let asked = |name: &str, votes: &str| match values.get(name)? {
            Value::Array(list) => {
                let ask = list.iter().map(|one| asker(one.clone()).expect("a member"));
                let ask: Vec<Asker> = ask.collect();
                let votes = (values.count(votes) as usize).clamp(1, ask.len());
                Some(Asked { ask, votes })
            }
            model => Some(Asked {
                ask: vec![asker(model.clone()).expect("a name")],
                votes: 1,
            }),
        };
        Self {
            find: Self::finding(choose, values.flag("text"), always, pointer),
            check: asked("check", "check_votes"),
            verify: asked("verify", "verify_votes"),
            judge: values.model("judge").map(|model| Judge {
                model,
                yes: self.judge.as_ref().map_or_else(yes, |j| j.yes),
                no: self.judge.as_ref().map_or_else(no, |j| j.no),
            }),
            may_ask: values.flag("may_ask"),
        }
    }
}

impl Asked {
    /// Whether it takes a list to show it, and not the name of a model.
    fn several(&self) -> bool {
        !matches!(
            &self.ask[..],
            [Asker {
                name: None,
                instruction: None,
                ..
            }]
        )
    }
}
