//! The C side of speech on the shell's machine (`ra-speech`): see the `ra_speech_*` functions in
//! `include/ra_embed.h`.

use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use ra_speech::{
    Catalog, HUGGING_FACE, Model, Progress, Role, Row, SpeechModel, Tier, choose, download,
    is_whole, language_to_tell, spoken_languages,
};
use ra_words::{Wording, say};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::ffi::{border, c_string, nothing};

/// # Safety
/// `text` is null or a NUL-terminated string.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's promise. A string that is not UTF-8 is read as none.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

/// Where a model's file is in `folder`, whether it is there whole, and how much of it an earlier
/// download left.
fn file_json(model: &Model, folder: &Path) -> Value {
    let file = model.file();
    let path = folder.join(&file.filename);
    let part = folder.join(format!("{}.part", file.filename));
    json!({
        "bytes": file.size,
        "path": path,
        "downloaded": is_whole(&path, file),
        "part_bytes": std::fs::metadata(part).map_or(0, |meta| meta.len()),
    })
}

/// The setup bridge's `speech.models` answer (docs/code/bridge.md) for `languages`.
pub fn models(languages: &[String], folder: &Path) -> Value {
    let catalog = Catalog::bundled();
    let picks = catalog.picks(languages);
    let groups = catalog.groups(languages, Tier::of_this_machine(), &picks);
    let rows = groups
        .picks
        .iter()
        .chain(&groups.others)
        .chain(&groups.partial);
    let models: Vec<Value> = rows
        .map(|row: &Row| {
            let errors: serde_json::Map<String, Value> = languages
                .iter()
                .filter_map(|language| {
                    let error = catalog.error(row.model, language)?;
                    Some((language.clone(), json!(error)))
                })
                .collect();
            let mut value = file_json(row.model, folder);
            value["id"] = json!(row.model.id);
            value["name"] = json!(row.model.name);
            value["description"] = json!(described(row.model));
            value["size_mb"] = json!((row.model.file().size as f64 / 1e6).round() as u64);
            value["errors"] = Value::Object(errors);
            value["wait_s"] = json!(row.wait_seconds);
            value["missing"] = json!(row.missing);
            let most = catalog.methodology.max_language_error_percent;
            let weak = languages.iter().filter(|language| {
                let error = catalog.error(row.model, language);
                error.is_some_and(|error| error > most)
            });
            value["weak"] = json!(weak.collect::<Vec<_>>());
            value
        })
        .collect();
    let picks: serde_json::Map<String, Value> = picks
        .iter()
        .map(|pick| {
            let role = match pick.role {
                Role::Recommended => "recommended",
                Role::Faster => "faster",
                Role::MoreAccurate => "accurate",
            };
            (role.to_string(), json!(pick.model.id))
        })
        .collect();
    json!({"models": models, "picks": picks})
}

/// What the model is, in the user's language where there are words for it (`speech_is` in the words,
/// by the model's id).
fn described(model: &Model) -> String {
    let id = model.id.to_lowercase();
    let id = id.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let key = ra_words::on(std::env::consts::OS, &format!("speech_is.{id}"));
    let words = say!(&key);
    match *words == *key {
        true => model.description.clone(),
        false => words.shown(),
    }
}

/// # Safety
/// The two are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_models(
    languages_json: *const c_char,
    models_dir: *const c_char,
) -> *mut c_char {
    let failed = |_| c_string(&json!({"models": [], "picks": {}}).to_string());
    border(failed, || {
        // SAFETY: the caller's promise.
        let (languages, folder) = unsafe { (text(languages_json), text(models_dir)) };
        let languages: Vec<String> = languages
            .and_then(|languages| serde_json::from_str(languages).ok())
            .unwrap_or_default();
        c_string(&models(&languages, Path::new(folder.unwrap_or_default())).to_string())
    })
}

/// The model the `local` engine runs for a configuration's `voice` section.
pub fn choice(voice: &str, system_languages: &str, folder: &Path) -> Value {
    let catalog = Catalog::bundled();
    let voice: Value = serde_json::from_str(voice).unwrap_or(Value::Null);
    let voice = if voice.is_null() { json!({}) } else { voice };
    let system: Vec<String> = serde_json::from_str(system_languages).unwrap_or_default();
    let mut answer = json!({"languages": spoken_languages(&voice, &system)});
    match choose(catalog, &voice, &system) {
        Ok(choice) => {
            let mut model = file_json(choice.model, folder);
            model["id"] = json!(choice.model.id);
            model["name"] = json!(choice.model.name);
            // What to tell the model when the user set no `voice.language`.
            model["language"] = json!(language_to_tell(choice.model, &choice.languages));
            answer["model"] = model;
        }
        Err(problem) => {
            answer["model"] = Value::Null;
            answer["problem"] = json!(problem.shown());
        }
    }
    answer
}

/// # Safety
/// The three are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_choice(
    voice_json: *const c_char,
    system_languages_json: *const c_char,
    models_dir: *const c_char,
) -> *mut c_char {
    let failed = |problem: Wording| {
        let answer = json!({"languages": [], "model": null, "problem": problem.shown()});
        c_string(&answer.to_string())
    };
    border(failed, || {
        // SAFETY: the caller's promise.
        let (voice, system, folder) = unsafe {
            (
                text(voice_json).unwrap_or("{}"),
                text(system_languages_json).unwrap_or("[]"),
                text(models_dir).unwrap_or_default(),
            )
        };
        c_string(&choice(voice, system, Path::new(folder)).to_string())
    })
}

pub type RaSpeechDownloadFn = extern "C" fn(context: *mut c_void, json: *const u8, len: usize);

/// What the header calls `ra_speech_download`: a download on a thread of its own.
pub struct RaSpeechDownload {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// What a download tells the shell, in the order it happens.
#[derive(Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum DownloadStep {
    Progress { done: u64, total: u64 },
    Done { path: PathBuf },
    Failed { detail: String },
}

/// The shell's callback and the pointer it wants back, used from the download's thread as the
/// header allows.
struct Steps {
    function: RaSpeechDownloadFn,
    context: *mut c_void,
}

unsafe impl Send for Steps {}

impl Steps {
    fn tell(&self, step: &DownloadStep) {
        let json = serde_json::to_vec(step).expect("a step is plain JSON");
        (self.function)(self.context, json.as_ptr(), json.len());
    }
}

fn run_download(
    url: String,
    model: &'static Model,
    folder: PathBuf,
    steps: Steps,
    stopped: oneshot::Receiver<()>,
) {
    let downloads = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| say!("speech.download_not_started", why = error.to_string()))
            .and_then(|runtime| {
                runtime.block_on(async {
                    let downloading =
                        download(&url, model.file(), &folder, |Progress { done, total }| {
                            steps.tell(&DownloadStep::Progress { done, total })
                        });
                    tokio::select! {
                        done = downloading => done.map(Some).map_err(|error| error.words()),
                        // Stopped, or the handle let go of: the shell hears nothing more, and the
                        // part stays for the next download to go on from.
                        _ = stopped => Ok(None),
                    }
                })
            })
    };
    match border(Err, downloads) {
        Ok(Some(path)) => steps.tell(&DownloadStep::Done { path }),
        Ok(None) => {}
        Err(detail) => steps.tell(&DownloadStep::Failed {
            detail: detail.shown(),
        }),
    }
}

/// # Safety
/// As the header says: the strings are NUL-terminated, `server` may be null, and `context` may
/// be used from another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_download_start(
    model_id: *const c_char,
    models_dir: *const c_char,
    server: *const c_char,
    progress: RaSpeechDownloadFn,
    context: *mut c_void,
) -> *mut RaSpeechDownload {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise about the strings.
            let (id, folder, server) = unsafe { (text(model_id), text(models_dir), text(server)) };
            let (Some(model), Some(folder)) = (
                id.and_then(|id| Catalog::bundled().offered_model(id)),
                folder,
            ) else {
                return std::ptr::null_mut();
            };
            let url = model.url(server.unwrap_or(HUGGING_FACE));
            let folder = PathBuf::from(folder);
            let steps = Steps {
                function: progress,
                context,
            };
            let (stop, stopped) = oneshot::channel();
            match std::thread::Builder::new()
                .name("ra-speech-download".into())
                .spawn(move || run_download(url, model, folder, steps, stopped))
            {
                Ok(thread) => Box::into_raw(Box::new(RaSpeechDownload {
                    stop: Some(stop),
                    thread: Some(thread),
                })),
                Err(_) => std::ptr::null_mut(),
            }
        },
    )
}

/// # Safety
/// `download` came from [`ra_speech_download_start`]; it is not used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_download_stop(download: *mut RaSpeechDownload) {
    border(drop, || {
        if download.is_null() {
            return;
        }
        // SAFETY: the caller's promise; taking the box back frees it at the end of the call.
        let mut download = unsafe { Box::from_raw(download) };
        drop(download.stop.take());
        if let Some(thread) = download.thread.take() {
            let _ = thread.join();
        }
    })
}

/// What the header calls `ra_speech_model`.
pub struct RaSpeechModel(SpeechModel);

/// # Safety
/// `path` is a NUL-terminated string; `language` and `words_json` are null or NUL-terminated
/// strings; `error` is null or points to a pointer that can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_load(
    path: *const c_char,
    language: *const c_char,
    words_json: *const c_char,
    error: *mut *mut c_char,
) -> *mut RaSpeechModel {
    // SAFETY: the caller's promise about `error`.
    let failed = |reason: Wording| unsafe { nothing(error, &reason) };
    border(failed, || {
        // SAFETY: the caller's promise about the strings.
        let (path, language, words) = unsafe { (text(path), text(language), text(words_json)) };
        let words: Vec<String> = words
            .and_then(|words| serde_json::from_str(words).ok())
            .unwrap_or_default();
        match SpeechModel::load(Path::new(path.unwrap_or_default()), language, &words) {
            Ok(model) => Box::into_raw(Box::new(RaSpeechModel(model))),
            Err(reason) => failed(reason),
        }
    })
}

/// # Safety
/// `model` came from [`ra_speech_load`] and was not freed; `samples` is valid for `count`
/// floats, or `count` is 0; `error` is null or points to a pointer that can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_transcribe(
    model: *const RaSpeechModel,
    samples: *const f32,
    count: usize,
    error: *mut *mut c_char,
) -> *mut c_char {
    // SAFETY: the caller's promise about `error`.
    let failed = |reason: Wording| unsafe { nothing(error, &reason) };
    border(failed, || {
        // SAFETY: the caller's promise.
        let (model, samples) = unsafe {
            (
                &(*model).0,
                if samples.is_null() || count == 0 {
                    &[][..]
                } else {
                    std::slice::from_raw_parts(samples, count)
                },
            )
        };
        match model.transcribe(samples) {
            Ok(heard) => {
                c_string(&json!({"text": heard.text, "language": heard.language}).to_string())
            }
            Err(reason) => failed(reason),
        }
    })
}

/// # Safety
/// `model` came from [`ra_speech_load`] and no call on it is under way; it is not used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_speech_free(model: *mut RaSpeechModel) {
    border(drop, || {
        if !model.is_null() {
            // SAFETY: the caller's promise; taking the box back frees it at the end of the call.
            drop(unsafe { Box::from_raw(model) });
        }
    })
}
