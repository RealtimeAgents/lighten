//! What Settings draws of a team (`team.get`, docs/code/bridge.md): the values of its
//! class, and those of the blocks its file may have beside them, each as one more value on the page,
//! `policy.model`, by the place it has in the file. Nothing here knows a team, and the page knows no
//! value.

use std::collections::BTreeMap;

use ra_core::classes::blocks::LiveBlock;
use ra_core::classes::{
    Block, Class, File, HandConfig, Kind, Mode, Parameter, PartOf, Picked, Values,
};
use ra_core::page::{Item, MINUTES, Section};
use ra_core::{Config, PolicyConfig, TaskLimits};
use ra_words::{Wording, say};
use serde_json::{Map, Value, json};

use crate::offers;
use crate::team::{Sheet, Standin};

/// One group of a team's settings: a block, or the values of its class.
#[derive(Default)]
struct Group {
    /// What comes before its names.
    prefix: &'static str,
    params: Vec<Parameter>,
    page: Vec<Section>,
    /// What heads the columns of its open sections, whose items then fill one row after the other.
    columns: Vec<Wording>,
    /// What counts, and what would if the file said nothing.
    values: BTreeMap<String, Value>,
    usual: BTreeMap<String, Value>,
    /// The names of those that the file says itself.
    said: Vec<String>,
}

pub(crate) const HAND: &str = "hand";
pub(crate) const POLICY: &str = "policy";
pub(crate) const LIVE: &str = "live";
pub(crate) const LIMITS: &str = "limits";
pub(crate) const CLI_AGENTS: &str = "cli_agents";

/// The example of a team whose parts are a choice, and its class.
const OPEN: (&str, &str) = ("one_model.py", "one-model");

/// The field of `session.hand` that a value of [`HandConfig::declared`] is a part of.
pub(crate) fn hand_field(name: &str) -> &str {
    match name {
        "find" | "find_always" | "find_when" | "choose" | "text" => "find",
        name => name.strip_suffix("_votes").unwrap_or(name),
    }
}

/// The two kinds of task that have limits, and what is limited.
const KINDS: [&str; 2] = ["ordinary", "persistent"];
const MOST: [(&str, Option<&str>); 3] = [
    ("rounds", None),
    ("minutes", Some(MINUTES)),
    ("usd", Some("usd")),
];

fn first_live() -> std::sync::Arc<Class> {
    let mut all = ra_core::classes::all().into_iter();
    let first = all.find(|class| class.modes.contains(&Mode::Live));
    first.expect("the app has one")
}

impl Sheet {
    /// A team as Settings draws it. `others`: the teams that can do a part in it. `parts`: those there are
    /// to pick from.
    pub(crate) fn entry(
        &self,
        picked: &Picked,
        class: &Class,
        others: &[Standin],
        parts: &[std::sync::Arc<ra_core::classes::Part>],
    ) -> Value {
        let (name, file) = (picked.name.as_str(), &picked.file);
        let made = class.lowered(picked.mode, &file.params, &self.there());
        // If its own code cannot say what it is made of, it is shown without switches. A session with it does not
        // start for that either, and gives the reason.
        let made = made.unwrap_or_default();
        let mut groups = vec![Group {
            prefix: "",
            params: class.params.clone(),
            page: class.page.clone(),
            values: class.filled(&file.params).into(),
            usual: class.filled(&BTreeMap::new()).into(),
            said: file.params.keys().cloned().collect(),
            ..Group::default()
        }];
        groups.push(match made.takes.live {
            true => self.live_of(picked),
            // Its switch stands there, and why it cannot be turned on.
            false => Group {
                prefix: LIVE,
                page: vec![Section::new(say!("block.live"), []).about(say!("block.no_live"))],
                ..Group::default()
            },
        });
        if made.has(Block::Policy) {
            groups.push(self.policies_of(file));
        }
        if made.has(Block::Hand) && !made.by_own_hand() {
            groups.push(self.helpers_of(file));
        }
        if made.has(Block::CliAgents) {
            groups.push(self.cli_agents_of(file));
        }
        groups.push(self.limits_of(file));

        // Beside the models, whoever does not lead back to this one.
        let teams = (others.iter()).filter(|team| {
            !team.of.iter().any(|of| of == name) && (team.thinks || !class.thinks())
        });
        let teams: Vec<_> = teams.map(|team| &team.shown).collect();
        let mut params = Vec::new();
        let (mut values, mut usual, mut said) = (Map::new(), Map::new(), Vec::new());
        for group in &groups {
            for param in &group.params {
                let mut shown = param_shown(param);
                shown["name"] = json!(named(group.prefix, &param.name));
                if param.kind.does_a_part() || param.kind == Kind::Members {
                    shown["teams"] = json!(teams);
                }
                if param.max_of.is_some() {
                    shown["max"] = json!(param.within(&group.values).max);
                }
                if param.kind == Kind::Part {
                    shown["usual"] = param.of.map(as_usual).into();
                    let own = param.others(parts);
                    shown["choices"] = own.iter().map(|part| part_shown(part, self)).collect();
                }
                if let Some(options) = offers::options(group.prefix, param) {
                    shown["options"] = json!(options);
                    let value = group.values.get(&param.name);
                    shown["models"] = json!(self.offered(group.prefix, param, value));
                }
                params.push(shown);
            }
            for (from, into) in [(&group.values, &mut values), (&group.usual, &mut usual)] {
                let own = from.iter();
                into.extend(own.map(|(name, value)| (named(group.prefix, name), value.clone())));
            }
            said.extend(group.said.iter().map(|name| named(group.prefix, name)));
        }
        let (title, info) = ra_core::classes::files::titled(name, file, class);
        let main = class.main(picked.mode);
        let shipped = ra_core::classes::files::Shipped::find(name);
        let shipped = shipped.is_some_and(|shipped| shipped.file().class == file.class);
        let problems: BTreeMap<_, _> = (self.problems(class, picked).into_iter())
            .map(|(name, wrong)| (name, wrong.shown()))
            .collect();
        // One model alone does its work in the example too, and there its memory is a choice.
        let alone = class.code.is_none() && made.agents.len() == 1;
        let open = alone.then(|| json!({"example": OPEN.0, "class": OPEN.1}));
        let own = !shipped && name != class.id;
        json!({
            "open": open, "removable": own && picked.path.is_some(),
            "name": name, "title": title.shown(), "info": info.shown(),
            "file": picked.path, "own": own,
            "main": main.map(|p| &p.name), "takes": made.takes, "own_hand": made.by_own_hand(),
            "params": params, "page": page_of(&groups, main.map(|p| p.name.as_str())), "values": values, "usual": usual, "said": said,
            "problems": problems,
        })
    }

    fn helpers_of(&self, file: &File) -> Group {
        let hand = file.helpers(self.session.hand.as_ref());
        let session = self.session.hand.clone().unwrap_or_default();
        // One that does not read is said beside it; what the session has is shown then.
        let hand = hand.unwrap_or_else(|_| session.clone());
        let class = hand.declared();
        let own = file.hand.as_ref();
        let own = |name: &&String| own.is_some_and(|own| own.contains_key(hand_field(name)));
        let values: BTreeMap<_, _> = filled(&class, hand.values());
        let usual = filled(&class, session.values());
        Group {
            prefix: HAND,
            said: values
                .keys()
                .chain(usual.keys())
                .filter(own)
                .cloned()
                .collect(),
            values,
            usual,
            params: class.params,
            page: class.page,
            ..Group::default()
        }
    }

    fn policies_of(&self, file: &File) -> Group {
        let session = File::new("", 0, BTreeMap::new());
        let session = session
            .policies(self.session.policy.as_ref())
            .expect("it is as it was read");
        let policy = file.policies(self.session.policy.as_ref());
        let policy = policy.unwrap_or_else(|_| session.clone());
        let values = |policy: &PolicyConfig| {
            let whole = json!(policy);
            let named = ["on", "model", "after_round"].into_iter();
            named
                .map(|name| (name.to_owned(), whole[name].clone()))
                .collect()
        };
        let own = file.policy.iter().flat_map(|own| own.keys());
        // Left out, it is another's model: that of the agent who asks, which a session calls so.
        let writer = |name: &str, same: &str, words: Wording| {
            let title = say!(&format!("block.policy_{name}"));
            Parameter::new(name, Kind::PictureModel, title, "").or_as(same, words)
        };
        let model = Item {
            title: Some(say!("class.works")),
            ..Item::new("model").with("on")
        };
        Group {
            prefix: POLICY,
            params: vec![
                Parameter::new(
                    "on",
                    Kind::Flag,
                    say!("block.policy_on"),
                    say!("block.policy_on_info"),
                )
                .starts_as(false),
                writer("model", "main", say!("class.as_main")),
                writer(
                    "after_round",
                    "model",
                    say!("block.policy_after_round_none"),
                ),
            ],
            page: vec![
                Section::new(say!("block.policy"), [Item::new("on"), model]),
                Section::new(say!("block.policy"), [Item::new("after_round").with("on")]).folded(),
            ],
            values: values(&policy),
            usual: values(&session),
            said: own.cloned().collect(),
            ..Group::default()
        }
    }

    /// The class for Live that this team has, or the first there is.
    pub(crate) fn live_class(&self, picked: &Picked) -> std::sync::Arc<Class> {
        let live = picked.live(self.live());
        let own = picked.file.live.clone().map(File::from);
        let known = (live.map(|live| live.file).or(own)).and_then(|file| file.known().ok());
        known.unwrap_or_else(first_live)
    }

    /// Live as the app has it, where neither the session nor a team says anything of it.
    pub(crate) fn usual_live(&self) -> LiveBlock {
        let class = first_live();
        File::new(&class.id, class.version, BTreeMap::new()).into()
    }

    fn live_of(&self, picked: &Picked) -> Group {
        let class = self.live_class(picked);
        let session = self.live().filter(|live| live.file.class == class.id);
        let session = session.map(|live| live.file.params).unwrap_or_default();
        let own = picked
            .file
            .live
            .as_ref()
            .filter(|live| live.class == class.id);
        let own = own
            .map(|LiveBlock { params, .. }| params.clone())
            .unwrap_or_default();
        let mut whole = session.clone();
        whole.extend(own.clone());
        let values: BTreeMap<_, _> = class.filled(&whole).into();
        Group {
            prefix: LIVE,
            params: class.params.clone(),
            page: class.page.clone(),
            values,
            usual: class.filled(&session).into(),
            said: own.into_keys().collect(),
            ..Group::default()
        }
    }

    fn limits_of(&self, file: &File) -> Group {
        let limits = self.limits();
        let whole = |limits: &TaskLimits| -> BTreeMap<String, Value> {
            let whole = json!(limits);
            let all = KINDS
                .iter()
                .flat_map(|kind| MOST.map(|(most, _)| (kind, most)));
            let value = |kind: &str, most: &str| match &whole[kind][most] {
                none if none.as_f64().is_none_or(|most| most == 0.0) => Value::Null,
                most => most.clone(),
            };
            all.map(|(kind, most)| (format!("{kind}.{most}"), value(kind, most)))
                .collect()
        };
        let own = file.put_over(limits.clone()).unwrap_or(limits);
        let said = file.limits.iter().flatten().flat_map(|(kind, own)| {
            let own = own.as_object().into_iter().flatten();
            own.map(move |(most, _)| format!("{kind}.{most}"))
        });
        let param = |kind: &str, most: &str| {
            let of = match most {
                "rounds" => Kind::Count,
                _ => Kind::Number,
            };
            let title = say!(&format!("block.{kind}_{most}"));
            let least = if of == Kind::Count { 1.0 } else { 0.01 };
            Parameter {
                min: Some(least),
                ..Parameter::new(&format!("{kind}.{most}"), of, title, "")
            }
            .or_none(say!("block.no_limit"))
        };
        // A row for what is limited, and in it a field for each kind of task.
        let items = MOST.iter().flat_map(|(most, unit)| {
            KINDS.map(|kind| {
                let item = Item::new(&format!("{kind}.{most}"));
                match unit {
                    Some(unit) => item.unit(unit),
                    None => item,
                }
            })
        });
        let values = whole(&own.limits);
        Group {
            prefix: LIMITS,
            params: (KINDS.iter())
                .flat_map(|kind| MOST.map(|(most, _)| param(kind, most)))
                .collect(),
            page: vec![Section::new(say!("block.limits"), items)],
            columns: KINDS.map(|kind| say!(&format!("block.{kind}"))).into(),
            values,
            usual: whole(&self.session.limits),
            said: said.collect(),
        }
    }

    /// Those that are set up, each by its name. The page has the others that the app knows beside them.
    fn cli_agents_of(&self, file: &File) -> Group {
        let there = &self.session.cli_agents.agents;
        let own = file.cli_agents.iter().flatten();
        // One that only the file knows: it came from another computer.
        let gone: Vec<_> = (own.clone())
            .filter(|name| there.iter().all(|agent| agent.name != **name))
            .collect();
        let on = |name: &String| match &file.cli_agents {
            Some(own) => own.contains(name),
            None => true,
        };
        let names = there
            .iter()
            .map(|agent| &agent.name)
            .chain(gone.iter().copied());
        let flag = |name: &String| {
            let info = match gone.contains(&name) {
                true => say!("block.cli_agent_gone"),
                false => Wording::default(),
            };
            Parameter::new(name, Kind::Flag, name, info)
        };
        let values = names.clone().map(|name| (name.clone(), json!(on(name))));
        let usual = there.iter().map(|agent| (agent.name.clone(), json!(true)));
        Group {
            prefix: CLI_AGENTS,
            params: names.clone().map(flag).collect(),
            page: vec![Section::new(
                say!("block.cli_agents"),
                names.clone().map(|name| Item::new(name)),
            )],
            values: values.collect(),
            usual: usual.collect(),
            said: match file.cli_agents {
                Some(_) => names.cloned().collect(),
                None => Vec::new(),
            },
            ..Group::default()
        }
    }

    /// What is wrong with each value of the file `picked`, by its name on the page.
    pub(crate) fn problems(&self, class: &Class, picked: &Picked) -> BTreeMap<String, Wording> {
        let file = &picked.file;
        let mut all = self.wrong(class, &file.params, picked);
        let mut add = |prefix: &str, found: BTreeMap<String, Wording>| {
            all.extend(
                found
                    .into_iter()
                    .map(|(name, wrong)| (named(prefix, &name), wrong)),
            );
        };
        if picked.mode == Mode::Live {
            return all;
        }
        match file.helpers(self.session.hand.as_ref()) {
            Ok(hand) if file.hand.is_some() => add(HAND, self.helpers_wrong(&hand, picked)),
            Ok(_) => {}
            Err(why) => add("", [(HAND.into(), why.into())].into()),
        }
        match file.policies(self.session.policy.as_ref()) {
            Ok(_) if file.policy.is_none() => {}
            Ok(policy) => {
                let group = self.policies_of(file);
                let whole = json!(policy);
                let own = group.params.iter().filter_map(|param| {
                    let value = whole.get(&param.name).filter(|value| !value.is_null())?;
                    self.model_wrong(param, value, picked)
                });
                add(POLICY, own.collect());
            }
            Err(why) => add("", [(POLICY.into(), why.into())].into()),
        }
        if file.live.is_some()
            && let Some(live) = picked.live(self.live())
        {
            match live.file.class(Mode::Live) {
                Ok(class) => add(LIVE, self.wrong(&class, &live.file.params, picked)),
                Err(why) => add("", [(LIVE.into(), why.into())].into()),
            }
        }
        let wrong = self.limits_wrong(file);
        let whole = File {
            limits: file.limits.clone(),
            ..File::new("", 0, BTreeMap::new())
        };
        let whole = whole.put_over(self.limits());
        // What is no value of the page is said of them all.
        if wrong.is_empty()
            && let Err(why) = whole.and_then(|it| it.limits.check())
        {
            add("", [(LIMITS.into(), why.into())].into());
        }
        add(LIMITS, wrong);
        all
    }

    /// The limits every team has, in a session of their own.
    fn limits(&self) -> Config {
        Config {
            limits: self.session.limits.clone(),
            ..Config::single("")
        }
    }

    /// What is wrong with the limits a file says, by name. Nothing and 0 are none.
    fn limits_wrong(&self, file: &File) -> BTreeMap<String, Wording> {
        let class = Class {
            id: LIMITS.into(),
            version: 1,
            modes: Vec::new(),
            title: Wording::default(),
            info: Wording::default(),
            params: self.limits_of(file).params,
            page: Vec::new(),
            lower: |_, _| {},
            code: None,
        };
        let said = file.limits.iter().flatten().flat_map(|(kind, own)| {
            let own = own.as_object().into_iter().flatten();
            let own = own.filter(|(_, most)| !most.is_null() && most.as_f64() != Some(0.0));
            // A team that was given away has 36 as 36.0.
            let whole = |most: &Value| match most.as_f64() {
                Some(n) if n.fract() == 0.0 => json!(n as i64),
                _ => most.clone(),
            };
            own.map(move |(name, most)| (format!("{kind}.{name}"), whole(most)))
        });
        class.problems(&said.collect())
    }

    /// What is wrong with the helpers' values, by name.
    fn helpers_wrong(&self, hand: &HandConfig, picked: &Picked) -> BTreeMap<String, Wording> {
        let class = hand.declared();
        let values = hand.values();
        let mut wrong = self.wrong(&class, &values, picked);
        for param in &class.params {
            let named = values.get(&param.name).map(|value| param.named(value));
            let blind = named.into_iter().flatten().find_map(|(_, _, name)| {
                let model = self.models.iter().find(|model| model.name == name)?;
                (!offers::sees(model)).then(|| model.called())
            });
            if let Some(blind) = blind {
                let why = say!("wrong.blind", name = blind);
                wrong.entry(param.name.clone()).or_insert(why);
            }
        }
        wrong
    }
}

/// The sections of a group that stand open.
fn open(group: &Group) -> impl Iterator<Item = &Section> {
    group.page.iter().filter(|section| !section.folded)
}

/// The sections of all of them, one after the other. What several have under one heading is one
/// section. What is folded under none is about the main model, and in Live about Live: it gets that
/// one's heading.
fn page_of(groups: &[Group], main: Option<&str>) -> Vec<Value> {
    let has_main = |one: &&Section| one.items.iter().any(|item| Some(&*item.param) == main);
    let of_main = open(&groups[0]).find(has_main);
    let mut page: Vec<(&Wording, bool, Value)> = Vec::new();
    for group in groups {
        let first = open(group).next();
        let home = of_main.filter(|_| group.prefix != LIVE).or(first);
        for section in &group.page {
            let title = match home {
                Some(home) if section.folded && section.title.trim().is_empty() => &home.title,
                _ => &section.title,
            };
            let mut shown = section_shown(section, group.prefix);
            shown["title"] = json!(title.shown());
            if !section.folded && !group.columns.is_empty() {
                shown["columns"] = group.columns.iter().map(Wording::shown).collect();
            }
            // The page puts its switches to one card.
            if first.is_some_and(|first| std::ptr::eq(first, section))
                && [LIVE, CLI_AGENTS].contains(&group.prefix)
            {
                shown["block"] = json!(group.prefix);
            }
            let same = |(there, folded, _): &&mut (&Wording, bool, Value)| {
                (*there, *folded) == (title, section.folded)
            };
            match page.iter_mut().find(same) {
                Some((_, _, there)) => {
                    let more = shown["items"].as_array_mut().expect("it has items");
                    items_of(there).append(more);
                }
                None => page.push((title, section.folded, shown)),
            }
        }
    }
    let mut page: Vec<_> = page.into_iter().map(|(_, _, shown)| shown).collect();
    // What is read off the screen stands beside what the model is shown of it.
    let text = json!(named(HAND, "text"));
    for section in &mut page {
        items_of(section).sort_by_key(|item| item["param"] != text);
    }
    page.retain(|shown| shown["items"] != json!([]) || shown.get("block").is_some());
    page
}

fn items_of(section: &mut Value) -> &mut Vec<Value> {
    section["items"].as_array_mut().expect("it has items")
}

fn filled(class: &Class, values: BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let filled: Values = class.filled(&values);
    filled.into()
}

pub(crate) fn named(prefix: &str, name: &str) -> String {
    match prefix {
        "" => name.into(),
        prefix => format!("{prefix}.{name}"),
    }
}

/// What the part is called on the page and how it works when none is picked.
fn as_usual(of: PartOf) -> Value {
    let (title, info) = match of {
        PartOf::Memory => (say!("class.memory"), say!("class.memory_usual")),
        PartOf::View => (say!("class.view"), say!("class.view_usual")),
        PartOf::Finder => (say!("class.finder"), say!("class.finder_usual")),
        PartOf::Judge => (say!("class.says_done"), say!("class.says_done_usual")),
    };
    json!({"title": title.shown(), "info": info.shown()})
}

/// A parameter as the page reads it: its words are the user's.
pub(crate) fn param_shown(param: &Parameter) -> Value {
    let mut shown = json!(param);
    shown["title"] = json!(param.title.shown());
    shown["info"] = json!(param.info.shown());
    if let Some(none) = &param.none {
        shown["none"] = json!(none.shown());
    }
    shown
}

pub(crate) fn section_shown(section: &Section, prefix: &str) -> Value {
    let items = section.items.iter().map(|item| {
        let mut shown = json!(item);
        shown["param"] = json!(named(prefix, &item.param));
        if let Some(title) = &item.title {
            shown["title"] = json!(title.shown());
        }
        if let Some(info) = &item.info {
            shown["info"] = json!(info.shown());
        }
        for (field, words) in [("labels", &item.labels), ("short", &item.short)] {
            if !words.is_empty() {
                let words = words.iter().map(|(value, words)| (value, words.shown()));
                shown[field] = json!(words.collect::<BTreeMap<_, _>>());
            }
        }
        if let Some(when) = &item.when {
            shown["when"]["param"] = json!(named(prefix, &when.param));
        }
        shown
    });
    let mut shown = json!({"title": section.title.shown(), "items": items.collect::<Vec<_>>()});
    if !section.info.is_empty() {
        shown["info"] = json!(section.info.shown());
    }
    if section.folded {
        shown["folded"] = json!(true);
    }
    shown
}

/// A part that can be picked, with its values.
fn part_shown(part: &Class, sheet: &Sheet) -> Value {
    let params = part.params.iter().map(|param| {
        let mut shown = param_shown(param);
        if let Some(options) = offers::options("", param) {
            shown["options"] = json!(options);
            shown["models"] = json!(sheet.offered("", param, None));
        }
        shown
    });
    json!({
        "name": part.id, "title": part.title.shown(), "info": part.info.shown(),
        "params": params.collect::<Vec<_>>(),
        "page": part.page.iter().map(|one| section_shown(one, "")).collect::<Vec<_>>(),
    })
}
