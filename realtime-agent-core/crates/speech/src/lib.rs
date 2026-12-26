//! Speech to text on the user's machine, with no platform code, so every shell gets the same.
//!
//! - [`Catalog`]: the speech models on offer, with what each was measured to do per language.
//! - [`Catalog::picks`] and [`Catalog::groups`]: the three models recommended for the languages
//!   the user speaks (Recommended, Faster, More accurate) and the rest in order.
//! - [`choose`]: which model a configuration's `voice` section means.
//! - [`download`]: a model file from Hugging Face into a folder, resumed after a cut, checked
//!   against the catalog's SHA-256.
//! - [`SpeechModel`]: a model file in memory, turning 16 kHz mono samples into text.

mod catalog;
mod download;
mod languages;
mod picks;
mod transcribe;
mod voice;

pub use catalog::{
    Accuracy, Capabilities, Catalog, Methodology, Model, ModelFile, Performance, Results,
};
pub use download::{DownloadError, HUGGING_FACE, Progress, download, is_whole};
pub use languages::{is_traditional, language_identity, language_to_tell, suggested_languages};
pub use picks::{Groups, Pick, Role, Row, Tier};
pub use transcribe::{Heard, SpeechModel};
pub use voice::{Choice, choose, spoken_languages};
