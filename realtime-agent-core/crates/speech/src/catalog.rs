use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// The catalog this crate was built with, as shipped.
const BUNDLED: &str = include_str!("../catalog.json");

/// The speech models transcribe.cpp publishes, with the choice of the ones worth offering
/// (`curated`) and what each was measured to do: its error per language and its speed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    /// The transcribe.cpp release the facts and measurements come from.
    pub transcribe_cpp: String,
    /// The numbers the picks are made with.
    pub methodology: Methodology,
    /// The id of the model that tells spoken languages apart, for models that cannot.
    pub language_detector: String,
    /// Every published model, of every role.
    pub models: Vec<Model>,
    /// What each model was measured to do, by model id.
    pub results: HashMap<String, Results>,
}

/// The numbers the picks are made with. Waits are the seconds after a dictation of
/// `dictation_seconds`; errors are word errors, or character errors for languages written without
/// spaces, in percent.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Methodology {
    pub dictation_seconds: f64,
    /// A model three times as fast may make this share more errors (0.2 is 20 %).
    pub speed_trade_error_share: f64,
    /// Added to every error before errors are compared, in percentage points.
    pub error_offset_percent: f64,
    /// Waits up to this many seconds all count as the same.
    pub instant_wait_seconds: f64,
    /// How much the worst of the chosen languages weighs against their geometric mean, 0 to 1.
    pub worst_language_weight: f64,
    /// The share taken off a streaming model's error.
    pub streaming_error_discount: f64,
    pub overall_max_wait_seconds: f64,
    /// A model with more errors than this in one of the chosen languages is not usable for them.
    pub max_language_error_percent: f64,
    pub note_min_error_percent: f64,
    pub experimental_max_error_percent: f64,
    pub fast_cpu_max_wait_seconds: f64,
    pub accurate_max_wait_seconds: f64,
}

/// One published model.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// The Hugging Face repository's name without "-gguf"; stable. What `voice.local.model` in
    /// the configuration names.
    pub id: String,
    /// The name shown to the user.
    pub name: String,
    /// One line about it, for curated models; empty for the rest.
    pub description: String,
    /// The Hugging Face repository the files are in.
    pub repository: String,
    /// The commit the files and their hashes are pinned to.
    pub revision: String,
    /// The SPDX id of the model weights' licence, or "other".
    pub license: String,
    /// The architecture transcribe.cpp loads it as.
    pub family: String,
    /// Its spoken languages, in its own codes.
    pub languages: Vec<String>,
    pub capabilities: Capabilities,
    /// The key in `files` of the default file, the one that was measured.
    pub quant: String,
    /// What it is for: "asr" transcribes; the others detect languages, voices or turns.
    pub role: String,
    /// Chosen to be shown and recommended.
    pub curated: bool,
    /// The oldest transcribe.cpp release that can load its files.
    pub min_engine: Option<String>,
    /// Every published file, by quantization.
    pub files: HashMap<String, ModelFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub streaming: bool,
    pub translate: bool,
    /// Tells by itself which of its languages it hears.
    pub language_detection: bool,
    pub timestamps: bool,
}

/// One file of a model.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModelFile {
    /// Its name in the repository, and on disk.
    pub filename: String,
    /// Its exact size in bytes.
    pub size: u64,
    /// The SHA-256 of its bytes, in lower-case hex.
    pub sha256: String,
}

/// What a model was measured to do.
#[derive(Debug, Deserialize)]
pub struct Results {
    /// The error per language, keyed by [`language_identity`](crate::language_identity).
    pub accuracy: HashMap<String, Accuracy>,
    pub performance: Performance,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accuracy {
    /// Word or character error, in percent.
    pub error: f64,
    /// The lower bound of its 95 % confidence interval, when measured.
    pub ci_lower: Option<f64>,
}

/// Seconds of speech written down per second, on the machine the catalog was measured on (an
/// AMD Ryzen 4750U laptop): with its GPU, and on its CPU alone.
#[derive(Debug, Deserialize)]
pub struct Performance {
    pub accelerated: Option<f64>,
    pub cpu: Option<f64>,
}

impl Catalog {
    /// The catalog this crate was built with.
    pub fn bundled() -> &'static Catalog {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            serde_json::from_str(BUNDLED).expect("the bundled catalog.json is the shape above")
        })
    }

    /// The model of this id, offered or not.
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The models offered to the user, in the catalog's order: the curated transcription models
    /// the linked transcribe.cpp can load.
    pub fn offered(&self) -> Vec<&Model> {
        let engine = transcribe_cpp::compiled_version();
        self.models
            .iter()
            .filter(|model| model.curated && model.role == "asr")
            .filter(|model| {
                model
                    .min_engine
                    .as_deref()
                    .is_none_or(|needed| version_key(needed) <= version_key(&engine))
            })
            .collect()
    }

    /// The offered model of this id.
    pub fn offered_model(&self, id: &str) -> Option<&Model> {
        self.offered().into_iter().find(|model| model.id == id)
    }
}

impl Model {
    /// The default file, the one that was measured and the one offered.
    pub fn file(&self) -> &ModelFile {
        self.files
            .get(&self.quant)
            .expect("every model of the bundled catalog has its default file")
    }

    /// Where the default file is: `{base}/{repository}/resolve/{revision}/{filename}`, `base`
    /// being [`HUGGING_FACE`](crate::HUGGING_FACE) or a server that answers the same paths.
    pub fn url(&self, base: &str) -> String {
        format!(
            "{base}/{}/resolve/{}/{}",
            self.repository,
            self.revision,
            self.file().filename
        )
    }
}

/// "0.4.1" as numbers, a leading "v" and anything after the third number left out.
fn version_key(version: &str) -> [u64; 3] {
    let mut key = [0; 3];
    let parts = version
        .trim()
        .trim_start_matches('v')
        .split(['.', '+', '-']);
    for (slot, part) in key.iter_mut().zip(parts) {
        *slot = part.parse().unwrap_or(0);
    }
    key
}
