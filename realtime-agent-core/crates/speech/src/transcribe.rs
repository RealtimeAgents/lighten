//! A model file in memory, writing down speech.

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};

use ra_words::{Wording, say};
use transcribe_cpp::{Feature, RunOptions, Session};

use crate::languages::resolve_model_language;
use crate::picks::Tier;

/// What a model wrote down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    /// The language it is in: the one the model was told, as it was told ("zh-CN"), or else the
    /// one it heard ("zh"); none when it was not told and cannot tell.
    pub language: Option<String>,
}

/// A transcription model in memory, through transcribe.cpp: with the GPU through Metal on a
/// Mac, on the CPU elsewhere. Loaded once; one recording is written down at a time, and a second
/// call waits for the first.
pub struct SpeechModel {
    session: Arc<Mutex<Session>>,
    options: RunOptions,
    language: Option<String>,
    takes_hint: bool,
    backend: String,
}

impl SpeechModel {
    /// Loads the model file at `path`, and starts a run of it over a tone on a thread of its own,
    /// so that the first recording is written down as fast as the ones after it. The model is
    /// returned while that run goes on: a recording given meanwhile is written down after it.
    /// - `language`: the language spoken as the user set it, a tag such as "zh-CN"; none leaves
    ///   it to the model, which tells it anew for each recording when it can.
    /// - `words`: names the user says often, for a model that takes them as a hint (whisper,
    ///   Qwen3-ASR, Fun-ASR, Parakeet TDT); other models are given none.
    ///
    /// Fails with words for the user when the file does not load as a transcription model or the
    /// model does not speak `language`.
    pub fn load(
        path: &Path,
        language: Option<&str>,
        words: &[String],
    ) -> Result<SpeechModel, Wording> {
        let file = path.display().to_string();
        let model = transcribe_cpp::Model::load(path).map_err(|error| {
            let why = error.to_string();
            say!("speech.not_loaded", file = file.as_str(), why = why)
        })?;
        let capabilities = model.capabilities().map_err(|error| {
            let why = error.to_string();
            say!("speech.no_speech_model", file = file.as_str(), why = why)
        })?;
        let code = match language {
            // A model that names no languages takes any.
            Some(language) if !capabilities.languages.is_empty() => Some(
                resolve_model_language(&capabilities.languages, language)
                    .ok_or_else(|| say!("speech.unknown_language", language = language))?
                    .to_string(),
            ),
            _ => language.map(str::to_string),
        };
        let takes_hint = model.supports(Feature::Vocabulary);
        let options = RunOptions {
            language: code,
            vocabulary: if takes_hint {
                words.to_vec()
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let session = model
            .session()
            .map_err(|error| say!("speech.not_started", why = error.to_string()))?;
        let session = Arc::new(Mutex::new(session));
        // The first run after loading takes 0.1 to 1 s longer than those after it, and 0.4 to
        // 3 s longer the first time after an install, when the system compiles the Metal
        // pipelines the model uses (measured on an M1 Pro). So it is made here and not over the
        // first thing the user says: over two seconds of a quiet tone, and what it writes down
        // is of no use. It is made on a thread of its own, so that the user can start speaking
        // as soon as the file is in memory; what they say is written down once this run is
        // over, which it mostly is before they have finished.
        let (warming, tone_options) = (Arc::clone(&session), options.clone());
        let (began, begun) = mpsc::channel();
        std::thread::spawn(move || {
            let mut session = warming
                .lock()
                .expect("nothing has run with the session yet");
            let _ = began.send(());
            let tone: Vec<f32> = (0..2 * 16_000)
                .map(|i| 0.05 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 16_000.0).sin())
                .collect();
            let _ = session.run(&tone, &tone_options);
        });
        // Until that thread holds the session: a recording given at once then comes after the tone.
        let _ = begun.recv();
        Ok(SpeechModel {
            session,
            options,
            language: language.map(str::to_string),
            takes_hint,
            backend: model.backend(),
        })
    }

    /// Writes down `samples`, mono at 16 kHz, each from -1 to 1. Fails with the reason in words.
    pub fn transcribe(&self, samples: &[f32]) -> Result<Heard, Wording> {
        let mut session = self
            .session
            .lock()
            .expect("a run does not panic: the engine answers with an error");
        let transcript = session
            .run(samples, &self.options)
            .map_err(|error| say!("voice.not_written", why = error.to_string()))?;
        Ok(Heard {
            text: transcript.text,
            language: self.language.clone().or(transcript.language),
        })
    }

    /// Whether the model was given the user's words as a hint.
    pub fn takes_hint(&self) -> bool {
        self.takes_hint
    }

    /// Where it runs: "metal", "cpu" and so on, as transcribe.cpp names it.
    pub fn backend(&self) -> &str {
        &self.backend
    }
}

impl Tier {
    /// This machine's: [`Tier::Accelerated`] on a Mac, where transcribe.cpp runs on the GPU
    /// through Metal, and [`Tier::Cpu`] elsewhere, where this crate builds it for the CPU alone.
    ///
    /// The engine is not asked. Its answer starts its Metal backend, which compiles shaders for
    /// 23 s where the system has none cached (M1 Pro) and makes a caller wait for a model that
    /// is loading; a shell asks this on its main thread, for the list of models in Settings.
    pub fn of_this_machine() -> Tier {
        if cfg!(target_os = "macos") {
            Tier::Accelerated
        } else {
            Tier::Cpu
        }
    }
}
