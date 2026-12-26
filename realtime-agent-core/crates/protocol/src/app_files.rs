//! Every file and folder the app keeps, and which of three parts of its folder each is in: what makes
//! the app the user's own, which "Export configuration…" takes along; the keys, which never leave; and
//! what it can make or fetch again, or what is of this computer only. Whoever keeps something new names it here:
//! tests fail for a file that the app left without a name, and for a name that docs/install/files.md does not
//! explain.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A part of the app's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// `config/`: what the user set and what grew from their use. It has no path of this computer in it.
    Config,
    /// The folder itself: a key or a sign-in, where the user has them kept in a file.
    Keys,
    /// `data/`.
    Data,
}

/// One of them, as the shells that are not in Rust ask for it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppFile {
    /// The configuration.
    Config,
    /// How the models work together, and teams in Python.
    Teams,
    /// The policies and the tools that models wrote.
    Tools,
    /// What is remembered of the user.
    Memory,
    /// The keys and the ChatGPT sign-in, with `"secrets": "file"`.
    Secrets,
    /// The sessions' records.
    Records,
    SpeechModels,
    /// The profile of the browser for jobs on web pages, with the sign-ins in it.
    Browser,
    /// The sums of the day and the month.
    Spent,
    /// Which models each account said it has.
    ModelLists,
    /// How far the setup is.
    Setup,
    AvatarPlace,
    /// What the system lets the app do, for a script on another computer.
    Permissions,
    /// Held by the one app that acts.
    Acting,
    /// Where other programs reach the app.
    Mcp,
    /// A newer version while it is fetched.
    Updates,
    /// The app as it was before the last update.
    Previous,
    /// What the web view keeps for itself, of an app with a folder of its own.
    Web,
    /// The configuration as it was last exported.
    Exported,
    /// A file with a configuration that was looked at, taken apart, until the user says yes.
    Looked,
    /// The configurations that gave way to an imported one.
    Before,
}

impl AppFile {
    pub const ALL: [Self; 21] = [
        Self::Config,
        Self::Teams,
        Self::Tools,
        Self::Memory,
        Self::Secrets,
        Self::Records,
        Self::SpeechModels,
        Self::Browser,
        Self::Spent,
        Self::ModelLists,
        Self::Setup,
        Self::AvatarPlace,
        Self::Permissions,
        Self::Acting,
        Self::Mcp,
        Self::Updates,
        Self::Previous,
        Self::Web,
        Self::Exported,
        Self::Looked,
        Self::Before,
    ];

    /// What it is called in its part's folder, or the way to it from there.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Config => "config.json",
            Self::Teams => "teams",
            Self::Tools => "tools",
            Self::Memory => "memory.jsonl",
            Self::Secrets => "secrets.json",
            Self::Records => "sessions",
            Self::SpeechModels => "models",
            Self::Browser => "browser",
            Self::Spent => "spent.json",
            Self::ModelLists => "model-lists.json",
            Self::Setup => "setup.json",
            Self::AvatarPlace => "avatar-place.json",
            Self::Permissions => "permissions.json",
            Self::Acting => "acting.lock",
            Self::Mcp => "mcp/mcp.sock",
            Self::Updates => "updates",
            Self::Previous => "Lighten-previous.app",
            // On every system that of the first one's web view: under another name the pages would
            // find nothing of what they kept.
            Self::Web => "WebView2",
            Self::Exported => "exported",
            Self::Looked => "looked-at",
            Self::Before => "config-before",
        }
    }

    pub const fn part(self) -> Part {
        match self {
            Self::Config | Self::Teams | Self::Tools | Self::Memory => Part::Config,
            Self::Secrets => Part::Keys,
            _ => Part::Data,
        }
    }

    /// Where it is, of the app whose folder is `home`.
    pub fn within(self, home: &Path) -> PathBuf {
        self.part().within(home).join(self.name())
    }

    /// Where it is, of the app whose configuration file is at `config`, or anything that lies beside
    /// that. A configuration that is in no app's folder, as one that is written for a trial, has all
    /// of it beside itself.
    pub fn beside(self, config: &Path) -> PathBuf {
        let folder = config.parent().unwrap_or(Path::new(""));
        match folder.file_name() == Some(OsStr::new(Part::Config.name())) {
            true => self.within(folder.parent().unwrap_or(Path::new(""))),
            false => folder.join(self.name()),
        }
    }
}

impl Part {
    /// What its folder in the app's is called; nothing for the keys, which lie in that itself.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Keys => "",
            Self::Data => "data",
        }
    }

    pub fn within(self, home: &Path) -> PathBuf {
        match self.name() {
            "" => home.into(),
            name => home.join(name),
        }
    }
}

/// Where the records go of the app whose configuration file is at `config`, which says `named`: a
/// name alone is a folder beside what else the app keeps, so that no path of one computer stands in the file.
pub fn records(named: &Path, config: &Path) -> PathBuf {
    AppFile::Records
        .beside(config)
        .with_file_name("")
        .join(named)
}

/// The user's app's own folder: `~/Library/Application Support/Lighten`, `%APPDATA%\Lighten`,
/// `~/.config/lighten` or what `$XDG_CONFIG_HOME` says; none where the system has none for them.
pub fn home() -> Option<PathBuf> {
    match cfg!(target_os = "linux") {
        true => Some(dirs::config_dir()?.join("lighten")),
        false => Some(dirs::data_dir()?.join("Lighten")),
    }
}
