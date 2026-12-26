//! How the file of a team changes when Settings changes one of its values: each value has its place
//! in the file by its name on the page (`entry.rs`), and everything else stays as it is. And the file for
//! somebody else, in which everything that counts is written out.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ra_core::PolicyConfig;
use ra_core::classes::blocks::{Fields, LiveBlock};
use ra_core::classes::files::{self, SHIPPED, Shipped};
use ra_core::classes::{Class, File, HandConfig, Mode, PartOf, Picked};
use ra_model::Observation;
use ra_model::used::{self, Used};
use ra_words::{Wording, say};
use serde_json::{Map, Value, json};

use crate::entry::{CLI_AGENTS, HAND, LIMITS, LIVE, POLICY, hand_field};
use crate::team::Sheet;

impl Sheet {
    /// `picked` with these values in place of its own, and without its own for the names of `reset`:
    /// there the session's count again, or the default.
    pub(crate) fn changed(
        &self,
        mut picked: Picked,
        change: Map<String, Value>,
        reset: Vec<String>,
    ) -> Result<Picked, String> {
        let change = change.into_iter().map(|(name, value)| (name, Some(value)));
        let changes = change.chain(reset.into_iter().map(|name| (name, None)));
        for (name, value) in changes {
            let value = value.map(tidy);
            let (block, own) = name.split_once('.').unwrap_or(("", &name));
            match block {
                HAND => self.change_helpers(&mut picked.file, own, value)?,
                POLICY => put(&mut picked.file.policy, own, value),
                LIMITS => {
                    let (kind, most) = own.split_once('.').ok_or_else(|| nothing(&name))?;
                    let limits = picked.file.limits.get_or_insert_default();
                    let mut of = limits.remove(kind).and_then(|of| of.as_object().cloned());
                    put(&mut of, most, value);
                    limits.extend(of.map(|of| (kind.to_owned(), of.into())));
                    picked.file.limits.take_if(|limits| limits.is_empty());
                }
                LIVE => {
                    let class = self.live_class(&picked);
                    // One of another class than the file's own starts anew.
                    let live = picked
                        .file
                        .live
                        .take()
                        .filter(|live| live.class == class.id);
                    let mut live = live.unwrap_or_else(|| LiveBlock {
                        class: class.id.clone(),
                        version: class.version,
                        params: BTreeMap::new(),
                    });
                    match value.filter(|value| !value.is_null()) {
                        Some(value) => _ = live.params.insert(own.into(), value),
                        None => _ = live.params.remove(own),
                    }
                    picked.file.live = Some(live).filter(|live| !live.params.is_empty());
                }
                CLI_AGENTS => {
                    let there = self.session.cli_agents.agents.iter();
                    let all = || there.map(|agent| agent.name.clone()).collect::<Vec<_>>();
                    let mut names = picked.file.cli_agents.take().unwrap_or_else(all);
                    match value {
                        // Which ones is one setting: back to all there are.
                        None => continue,
                        Some(Value::Bool(true)) if !names.iter().any(|one| one == own) => {
                            names.push(own.into());
                        }
                        Some(Value::Bool(false)) => names.retain(|one| one != own),
                        Some(_) => {}
                    }
                    picked.file.cli_agents = Some(names);
                }
                _ => {
                    let class = picked.file.class(picked.mode)?;
                    let param = class.param(&name).ok_or_else(|| nothing(&name))?;
                    // None of one that may be left out is left out.
                    let out = |value: &Value| value.is_null() && param.none.is_some();
                    match value.filter(|value| !out(value)) {
                        Some(value) => _ = picked.file.params.insert(name, value),
                        None => _ = picked.file.params.remove(&name),
                    }
                }
            }
        }
        Ok(picked)
    }

    /// `picked` as a team of another class, for what its own does in one way alone: with its main model and
    /// all else that the other knows by the same name, and with what its file says beside. A model that finds
    /// things or judges for it becomes the part that does so there.
    pub(crate) fn remade(&self, picked: Picked, class: &Class) -> Result<Picked, String> {
        let was = picked.file.class(picked.mode)?;
        let values: BTreeMap<_, _> = was.filled(&picked.file.params).into();
        let hand = picked.file.helpers(self.session.hand.as_ref())?.values();
        let mut file = File::new(&class.id, class.version, BTreeMap::new());
        let main = was.main(picked.mode).zip(class.main(picked.mode));
        for param in &class.params {
            let value = match (param.of, main) {
                (_, Some((own, its))) if its.name == param.name => values.get(&own.name).cloned(),
                (Some(PartOf::Finder), _) => hand.get("find").map(asks),
                (Some(PartOf::Judge), _) => hand.get("judge").map(asks),
                _ => values.get(&param.name).cloned(),
            };
            let value = value.filter(|value| param.check(value).is_ok());
            file.params
                .extend(value.map(|value| (param.name.clone(), value)));
        }
        let from = picked.file;
        file.policy = from.policy;
        file.live = from.live;
        file.limits = from.limits;
        file.cli_agents = from.cli_agents;
        Ok(Picked { file, ..picked })
    }

    /// Several of its values are parts of one field of `session.hand`, which is written whole.
    fn change_helpers(
        &self,
        file: &mut File,
        name: &str,
        value: Option<Value>,
    ) -> Result<(), String> {
        let session = self.session.hand.clone().unwrap_or_default();
        let back = value.is_none();
        let field = hand_field(name);
        // One that is a field by itself goes back whole, with how sure it has to be and who votes.
        if back && name == field && field != "find" {
            put(&mut file.hand, field, None);
            return Ok(());
        }
        let has = |hand: &Fields| hand.contains_key(field);
        if back && !file.hand.as_ref().is_some_and(has) {
            return Ok(());
        }
        let own = file.helpers(Some(&session))?;
        // What goes back is as the session has it, with all that the page does not show.
        let now = if back { &session } else { &own };
        let value = value.or_else(|| session.values().remove(name));
        let mut values = own.values();
        match value.filter(|value| !value.is_null()) {
            Some(value) => _ = values.insert(name.into(), value),
            None => _ = values.remove(name),
        }
        let class = now.declared();
        let param = match class.param(name) {
            Some(param) => param,
            // The session has nothing of the kind.
            None if back => return Ok(()),
            None => return Err(nothing(name)),
        };
        if let Some(value) = values.get(name) {
            param.check(value)?;
        }
        let new = now.with(&class.filled(&values));
        let [new, session] = [json!(new), json!(session)];
        let own = Some(new[field].clone()).filter(|new| !back || *new != session[field]);
        put(&mut file.hand, field, own);
        Ok(())
    }

    /// The file of a team for somebody else: everything that counts with it here, said, and each
    /// model with its provider's id and with how it is used. With the names of the files that go with it.
    pub(crate) fn exported(&self, picked: &Picked) -> Result<(File, Vec<String>), String> {
        let class = picked.file.class(picked.mode)?;
        let live = picked.live(self.live()).map(|live| {
            let class = live.file.known();
            let params = match &class {
                Ok(class) => filled(class, &live.file.params),
                Err(_) => live.file.params,
            };
            LiveBlock {
                class: live.file.class,
                version: live.file.version,
                params,
            }
        });
        let there = self.session.cli_agents.agents.iter();
        let all = || there.map(|agent| agent.name.clone()).collect();
        let hand: HandConfig = picked.file.helpers(self.session.hand.as_ref())?;
        let policy: PolicyConfig = picked.file.policies(self.session.policy.as_ref())?;
        let mut policy = fields(json!(policy));
        policy.retain(|_, value| !value.is_null());
        let limits = picked.file.put_over(self.session.clone())?.limits;
        let whole = File {
            title: picked.file.title.clone(),
            info: picked.file.info.clone(),
            hand: Some(fields(json!(hand))),
            policy: Some(policy),
            live,
            limits: Some(fields(json!(limits))),
            cli_agents: Some(picked.file.cli_agents.clone().unwrap_or_else(all)),
            ..File::new(
                &class.id,
                class.version,
                filled(&class, &picked.file.params),
            )
        };
        let mut whole = whole.without_the_user_s();
        let mut ids = BTreeMap::new();
        whole.change_models(&mut |value| self.write_out(value, &mut ids));
        whole.models = ids;
        let mut beside: Vec<_> = whole.others(&self.there());
        beside.retain(|name| self.there().team(name).is_ok_and(|team| team.is_some()));
        beside.extend(crate::python::file_of(&class.id).map(str::to_owned));
        Ok((whole, beside))
    }

    /// Puts what somebody else needs for the team `name` into a folder of its own among the
    /// teams' files, and says where in there its file is.
    pub(crate) fn give(&self, name: &str) -> Result<String, String> {
        let folder = format!("given/{name}");
        let into = self.folder.join(&folder);
        let wrong = |e: std::io::Error| format!("{}: {e}", into.display());
        // What was given before is not what it is now.
        if into.exists() {
            std::fs::remove_dir_all(&into).map_err(wrong)?;
        }
        std::fs::create_dir_all(&into).map_err(wrong)?;
        let (mut left, mut done) = (vec![name.to_owned()], Vec::new());
        while let Some(name) = left.pop() {
            if done.contains(&name) {
                continue;
            }
            // A class of such a file is named after it, `coach@coach.py`, and is a team.
            if name.ends_with(files::PYTHON) && crate::python::file_of(&name).is_none() {
                std::fs::copy(self.folder.join(&name), into.join(&name)).map_err(wrong)?;
            } else {
                let (file, beside) = self.exported(&self.picked(&name)?)?;
                files::save(&into, &name, &file)?;
                left.extend(beside);
            }
            done.push(name);
        }
        Ok(format!("{folder}/{name}.json"))
    }

    /// The file of a team of the user's own.
    fn own(&self, name: &str) -> Result<(File, PathBuf), String> {
        let none = || format!("{name} is no team of yours");
        match files::find(Some(&self.folder), name)? {
            (file, Some(path)) if Shipped::find(name).is_none() => Ok((file, path)),
            _ => Err(none()),
        }
    }

    /// The user calls a team of theirs `title`, and says that it does `info`. Its file keeps its name, by
    /// which others have it as a part.
    pub(crate) fn rename(&self, name: &str, title: String, info: String) -> Result<(), String> {
        let (file, _) = self.own(name)?;
        let given = |text: String| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let title = given(title).ok_or("it needs a name")?;
        let same = |other: &String| other != name && self.called(other).as_ref() == Some(&title);
        if self.all().iter().any(same) {
            return Err(say!("wrong.team_there", name = title).shown());
        }
        let file = File {
            title: Some(title.into()),
            info: given(info).map(Wording::from),
            ..file
        };
        files::save(&self.folder, name, &file)
    }

    /// The names of the app's teams and of those there are files of.
    fn all(&self) -> Vec<String> {
        let shipped = SHIPPED.iter().map(|one| one.name.to_owned());
        shipped.chain(files::names(&self.folder)).collect()
    }

    fn called(&self, name: &str) -> Option<String> {
        let (file, _) = files::find(Some(&self.folder), name).ok()?;
        let class = file.known().ok()?;
        Some(files::titled(name, &file, &class).0.shown())
    }

    /// The file of a team that can be deleted: one of the user's own that has a part in no other.
    pub(crate) fn removable(&self, name: &str) -> Result<PathBuf, String> {
        let (_, path) = self.own(name)?;
        let has_it = |other: &&String| {
            *other != name
                && files::find(Some(&self.folder), other)
                    .is_ok_and(|(file, _)| file.others(&self.there()).iter().any(|one| one == name))
        };
        match self.all().iter().find(has_it) {
            Some(other) => {
                let of = self.called(other).unwrap_or_else(|| other.clone());
                Err(say!("wrong.team_in_use", of = of).shown())
            }
            None => Ok(path),
        }
    }

    /// Says of a model in a file how it is used here, and notes its provider's id.
    fn write_out(&self, value: &mut Value, ids: &mut BTreeMap<String, String>) {
        let Ok(mut named) = used::in_name(value.clone()) else {
            return;
        };
        let place = match named.get_mut("model") {
            Some(model) => model,
            None => &mut named,
        };
        let Some(name) = place.as_str().map(str::to_owned) else {
            return;
        };
        let used = Used::of(&name).unwrap_or(Used {
            model: name,
            observation: None,
            effort: None,
            fast: None,
        });
        let Some(model) = self.models.iter().find(|model| model.name == used.model) else {
            return;
        };
        ids.insert(model.name.clone(), model.model.clone());
        let whole = model.clone().with_profile();
        let pace = whole.known().faster.map(|pace| pace.on);
        let decides = model.provider.decides();
        let seen = whole
            .observation
            .unwrap_or_else(|| Observation::usual(&model.model));
        let used = Used {
            observation: used.observation.or(Some(seen)).filter(|_| !decides),
            effort: used.effort.or(whole.effort).filter(|_| !decides),
            fast: used.fast.or(pace),
            ..used
        };
        *place = used.name().into();
        *value = used::written(named);
    }
}

fn filled(class: &Class, params: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    class.filled(params).into()
}

fn fields(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

/// The part that asks this model, as a value of the kind `part`.
fn asks(model: &Value) -> Value {
    json!({"part": "model", "model": model})
}

/// Puts a value into a block, or takes it out; an empty block is none.
fn put(block: &mut Option<Fields>, name: &str, value: Option<Value>) {
    let fields = block.get_or_insert_default();
    match value {
        Some(value) => _ = fields.insert(name.into(), value),
        None => _ = fields.remove(name),
    }
    block.take_if(|fields| fields.is_empty());
}

/// A model of which nothing is said is its name alone, and an option that is null is left out.
fn tidy(value: Value) -> Value {
    match value {
        Value::Object(mut one) if one.contains_key("model") => {
            one.retain(|_, value| !value.is_null());
            match one.len() {
                1 => one.remove("model").unwrap_or_default(),
                _ => one.into(),
            }
        }
        Value::Array(all) => {
            // A member of a list has a name of its own beside the model.
            all.into_iter().map(tidy).collect()
        }
        value => value,
    }
}

fn nothing(name: &str) -> String {
    format!("there is no value called {name}")
}

/// A file for Live alone comes in as the usual team with that Live.
/// What only the user says is not in it.
pub(crate) fn as_a_team(file: File, class: &Class) -> File {
    let file = file.without_the_user_s();
    if class.modes.contains(&Mode::Normal) {
        return file;
    }
    let one = ra_core::classes::files::SHIPPED[0].file();
    File {
        title: file.title.clone(),
        info: file.info.clone(),
        models: file.models.clone(),
        live: Some(file.into()),
        ..one
    }
}
