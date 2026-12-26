//! The speech model on this computer: which one a configuration means, its file's download and the
//! model in memory. The Mac's `LocalSpeech.swift` and `SpeechBridge.swift`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ra_embed::speech;
use ra_speech::{Catalog, HUGGING_FACE, Progress, SpeechModel, download};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::bridge::{Answer, Refused, Request};
use crate::chinese::Script;
use crate::invented::is_invented;

/// Hears the data of each `speech.download` event of the pages.
pub type Tell = Box<dyn Fn(Value) + Send + Sync>;

#[derive(Clone)]
pub struct Speech(Arc<Inner>);

struct Inner {
    /// Where the models' files are.
    folder: PathBuf,
    /// The system's preferred languages, the first one first.
    languages: Vec<String>,
    tell: Tell,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    wanted: Option<Wanted>,
    engine: Engine,
    /// Dropped, one ends its download; the part that is there stays.
    downloads: HashMap<String, oneshot::Sender<()>>,
    /// Those whose download the user stopped: only they begin it again, or the app's next start.
    stopped: HashSet<String>,
}

/// The model of the configuration, and what it is told of the user.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    id: String,
    name: String,
    language: Option<String>,
    chinese: Script,
    words: Vec<String>,
    invented: Vec<String>,
}

enum Engine {
    /// Why nothing is heard.
    Not(Wording),
    Ready(Arc<SpeechModel>),
}

impl Default for Engine {
    fn default() -> Self {
        Self::Not(say!("voice.none_chosen"))
    }
}

fn texts(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(String::from).collect()
}

fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    match megabytes >= 1000.0 {
        true => format!("{:.1} GB", megabytes / 1000.0),
        false => format!("{megabytes:.0} MB"),
    }
}

/// How much room there is where `folder` is, or is to be; null when the system does not say.
fn free(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|one| one.exists())?;
    fs4::available_space(there).ok()
}

impl Speech {
    pub fn new(folder: PathBuf, languages: Vec<String>, tell: Tell) -> Self {
        Self(Arc::new(Inner {
            folder,
            languages,
            tell,
            state: Mutex::default(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("no holder panics")
    }

    /// The pages' `speech.*`; none for another method.
    pub fn answer(&self, request: &Request) -> Option<Answer> {
        let id = request.text("id").unwrap_or_default();
        Some(match request.method.as_str() {
            "speech.models" => match texts(request.params.get("languages").unwrap_or_default()) {
                none if none.is_empty() => Err(Refused::invalid(say!("page.pick_language"))),
                languages => {
                    let mut all = speech::models(&languages, &self.0.folder);
                    all["free_bytes"] = json!(free(&self.0.folder));
                    let state = self.state();
                    for model in all["models"].as_array_mut().into_iter().flatten() {
                        let id = model["id"].as_str().unwrap_or_default();
                        model["under_way"] = json!(state.downloads.contains_key(id));
                    }
                    Ok(all)
                }
            },
            "speech.download" => {
                self.state().stopped.remove(id);
                self.download(id).map(|()| json!({}))
            }
            "speech.cancel" => {
                self.cancel(id);
                Ok(json!({}))
            }
            _ => return None,
        })
    }

    /// Ends the download of `id`, if one is under way.
    pub fn cancel(&self, id: &str) {
        let mut state = self.state();
        if state.downloads.remove(id).is_some() {
            state.stopped.insert(id.into());
        }
    }

    /// Has the model of this configuration ready, its file fetched first where it is not here.
    pub fn prepare(&self, config: &Value) {
        let voice = &config["voice"];
        let engine = voice["engine"].as_str().unwrap_or("local");
        let not = |why: Wording| {
            let mut state = self.state();
            state.wanted = None;
            state.engine = Engine::Not(why);
        };
        match engine {
            "local" => {}
            "off" => return not(say!("voice.off")),
            _ => {
                return not(say!("voice.only_local"));
            }
        }
        let system = json!(self.0.languages).to_string();
        let choice = speech::choice(&voice.to_string(), &system, &self.0.folder);
        let Some(model) = choice["model"].as_object() else {
            return not(choice["problem"].as_str().unwrap_or_default().into());
        };
        let text = |value: &Value| value.as_str().map(String::from);
        let wanted = Wanted {
            id: text(&model["id"]).unwrap_or_default(),
            name: text(&model["name"]).unwrap_or_default(),
            language: text(&voice["language"]).or_else(|| text(&model["language"])),
            chinese: Script::of(voice["language"].as_str(), &texts(&choice["languages"])),
            words: texts(&voice["words"]),
            invented: texts(&voice["invented"]),
        };
        {
            let mut state = self.state();
            if state.wanted.as_ref() == Some(&wanted) {
                return;
            }
            state.wanted = Some(wanted.clone());
            state.engine = Engine::Not(say!("voice.loading", name = &wanted.name));
        }
        if model["downloaded"] == true {
            let path = PathBuf::from(model["path"].as_str().unwrap_or_default());
            self.load(&path, wanted);
        } else if self.state().stopped.contains(&wanted.id) {
            let why = say!("voice.download_stopped");
            let not_here = say!("voice.not_here", name = &wanted.name, why = why);
            self.state().engine = Engine::Not(not_here);
        } else if let Err(refused) = self.download(&wanted.id) {
            not(refused.message);
        }
    }

    fn load(&self, path: &Path, wanted: Wanted) {
        let (all, path) = (self.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let model = SpeechModel::load(&path, wanted.language.as_deref(), &wanted.words);
            let mut state = all.state();
            // Another was chosen meanwhile.
            if state.wanted.as_ref() != Some(&wanted) {
                return;
            }
            state.engine = match model {
                Ok(model) => Engine::Ready(Arc::new(model)),
                Err(why) => Engine::Not(why),
            };
        });
    }

    fn download(&self, id: &str) -> Result<(), Refused> {
        let catalog = Catalog::bundled();
        let model = catalog.offered_model(id).ok_or_else(|| {
            Refused::invalid(format!("There is no speech model called {id} on offer."))
        })?;
        let (stop, stopped) = oneshot::channel();
        {
            let mut state = self.state();
            if state.downloads.contains_key(id) {
                return Ok(());
            }
            state.downloads.insert(id.into(), stop);
        }
        let (all, id) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            let mut told = None;
            let progress = |Progress { done, total }| {
                let percent = done * 100 / total.max(1);
                if told.replace(percent) != Some(percent) {
                    all.downloading(&id, done, total);
                }
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime on this thread can always be built");
            let url = model.url(HUGGING_FACE);
            let done = runtime.block_on(async {
                tokio::select! {
                    done = download(&url, model.file(), &all.0.folder, progress) => {
                        done.map_err(|error| error.words())
                    }
                    _ = stopped => Err(say!("voice.download_stopped")),
                }
            });
            all.downloaded(&id, done);
        });
        Ok(())
    }

    fn tell(&self, id: &str, state: &str, more: Value) {
        let mut event = json!({"id": id, "state": state});
        let fields = event.as_object_mut().expect("it is one");
        fields.extend(more.as_object().cloned().unwrap_or_default());
        (self.0.tell)(event);
    }

    fn downloading(&self, id: &str, done: u64, total: u64) {
        {
            let mut state = self.state();
            if let Some(wanted) = state.wanted.as_ref().filter(|wanted| wanted.id == id) {
                state.engine = Engine::Not(say!(
                    "voice.downloading",
                    name = &wanted.name,
                    done = size(done),
                    total = size(total),
                ));
            }
        }
        match done < total {
            true => self.tell(id, "downloading", json!({"done": done, "total": total})),
            false => self.tell(id, "checking", json!({})),
        }
    }

    fn downloaded(&self, id: &str, done: Result<PathBuf, Wording>) {
        let wanted = {
            let mut state = self.state();
            state.downloads.remove(id);
            let wanted = state.wanted.clone().filter(|wanted| wanted.id == id);
            if let Some(wanted) = &wanted {
                state.engine = Engine::Not(match &done {
                    Ok(_) => say!("voice.loading", name = &wanted.name),
                    Err(why) => say!("voice.not_here", name = &wanted.name, why = why),
                });
            }
            wanted
        };
        match done {
            Ok(path) => {
                self.tell(id, "ready", json!({}));
                if let Some(wanted) = wanted {
                    self.load(&path, wanted);
                }
            }
            Err(why) => self.tell(id, "failed", json!({"detail": why.shown()})),
        }
    }

    /// Whether something said now would be written down, or why not, in words for the user.
    pub fn is_ready(&self) -> Result<(), Wording> {
        match &self.state().engine {
            Engine::Ready(_) => Ok(()),
            Engine::Not(why) => Err(why.clone()),
        }
    }

    /// What was said in a recording, one channel of 16,000 samples a second; empty for nothing.
    pub fn write_down(&self, samples: &[f32]) -> Result<String, Wording> {
        let (model, wanted) = {
            let state = self.state();
            match (&state.engine, &state.wanted) {
                (Engine::Ready(model), Some(wanted)) => (model.clone(), wanted.clone()),
                (Engine::Not(why), _) => return Err(why.clone()),
                (Engine::Ready(_), None) => unreachable!("a model is ready for what is wanted"),
            }
        };
        let heard = model.transcribe(samples)?;
        let text = heard.text.trim();
        Ok(match is_invented(text, &wanted.invented) {
            true => String::new(),
            false => wanted.chinese.write(text, heard.language.as_deref()),
        })
    }
}
