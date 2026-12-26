//! When the screen is hidden from the models: while a password manager is in front, or the
//! system says that a password is typed. The Mac's `Shell/ScreenPrivacy.swift`.

use std::sync::LazyLock;

use ra_protocol::{Frontmost, Micros};
use ra_words::{Wording, say};
use serde::Deserialize;
use serde_json::Value;

const FILE: &str = include_str!("../data/password-managers.json");

/// The apps whose windows are never shown: the app's own list and the configuration's
/// (`safety.password_managers`).
#[derive(Debug, Clone, Deserialize)]
pub struct PasswordManagers {
    /// Whole names.
    names: Vec<String>,
    /// Words in an app's name or id.
    words: Vec<String>,
}

static STANDARD: LazyLock<PasswordManagers> =
    LazyLock::new(|| serde_json::from_str(FILE).expect("a test reads the file"));

impl PasswordManagers {
    pub fn read(config: &Value) -> Self {
        let mut all = STANDARD.clone();
        let added = config["safety"]["password_managers"].as_array();
        let added = added.into_iter().flatten().filter_map(Value::as_str);
        // An empty word is in every name.
        let added = added.map(|word| word.trim().to_lowercase());
        all.words.extend(added.filter(|word| !word.is_empty()));
        all
    }

    pub fn has(&self, front: &Frontmost) -> bool {
        let name = front.app.to_lowercase();
        let id = front
            .bundle_id
            .as_deref()
            .unwrap_or_default()
            .to_lowercase();
        self.names.contains(&name)
            || (self.words.iter()).any(|word| name.contains(word) || id.contains(word))
    }

    /// Whether the app of this id is one, as far as its id says.
    pub fn has_id(&self, id: &str) -> bool {
        let id = id.to_lowercase();
        self.words.iter().any(|word| id.contains(word))
    }

    /// Why the screen is hidden with this app in front, if it is.
    pub fn reason(&self, front: Option<&Frontmost>) -> Option<Wording> {
        let front = front.filter(|front| self.has(front))?;
        Some(say!("why.password_manager", app = &front.app))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Hidden(Wording),
    Shown,
}

/// Whether frames show the screen, from one frame to the next.
#[derive(Debug, Default)]
pub struct Privacy {
    told: Option<Wording>,
    safe_since: Option<Micros>,
}

impl Privacy {
    pub fn is_hidden(&self) -> bool {
        self.told.is_some()
    }

    /// Whether the frame captured at `captured_us` is hidden, and what of it is new. `reason`: why
    /// the screen is not shown now.
    pub fn look(
        &mut self,
        reason: Option<Wording>,
        captured_us: Micros,
        now_us: Micros,
    ) -> (bool, Option<Change>) {
        if let Some(why) = reason {
            self.safe_since = None;
            let new = self.told.as_ref() != Some(&why);
            self.told = Some(why.clone());
            return (true, new.then_some(Change::Hidden(why)));
        }
        if self.told.is_none() {
            return (false, None);
        }
        // Captured before the screen was found safe, it may show what was hidden.
        if captured_us < *self.safe_since.get_or_insert(now_us) {
            return (true, None);
        }
        *self = Self::default();
        (false, Some(Change::Shown))
    }
}
