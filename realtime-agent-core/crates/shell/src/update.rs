//! An update: a newer version of the app that is published, and its file. Every system asks here,
//! and GitHub's list of the releases says it; `data/releases.json` has where that list is, what the
//! `scripts/package.sh` of each system call their files, and when the app looks by itself. Nothing
//! about the user or the computer goes with a request. What is done with an update is the shell's:
//! the Mac's puts it in place, the others open its page (docs/code/bridge.md, "A newer version").

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use ra_protocol::app_files::AppFile;
use ra_speech::{DownloadError, ModelFile, Progress, download};
use ra_words::{Wording, say};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bridge::{Answer, Refused, Request};
use crate::config::Folder;
use crate::settings;
use crate::sign_in::runtime;

/// Where the app is published. Data, one file for all systems.
const RELEASES: &str = include_str!("../data/releases.json");

/// An answer that takes longer is none.
const ANSWERS_IN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Releases {
    /// GitHub's list of them, as its interface gives it.
    pub list: String,
    pub after_start_s: u64,
    pub every_s: u64,
    /// The name of the file for a system and its processor, as Rust calls the two.
    pub files: BTreeMap<String, String>,
}

impl Releases {
    pub fn known() -> Self {
        serde_json::from_str(RELEASES).expect("a test reads the file")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// `0.1.1`.
    pub version: String,
    /// Its page: what is new, and the files.
    pub page: String,
    address: String,
    file: ModelFile,
}

impl Update {
    /// Of its file, in bytes.
    pub fn size(&self) -> u64 {
        self.file.size
    }
}

#[derive(Clone)]
pub struct Updates(Arc<Inner>);

struct Inner {
    releases: Releases,
    running: Option<Version>,
    folder: Folder,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// When it looks by itself the next time.
    next: Option<SystemTime>,
    update: Option<Update>,
    /// How much of its file is here, once it is being fetched.
    came: Option<Progress>,
}

impl Updates {
    /// For the app that runs as version `running`, with its configuration in `folder`. For a build
    /// without a version nothing is newer.
    pub fn new(releases: Releases, running: &str, folder: Folder) -> Self {
        Self(Arc::new(Inner {
            releases,
            running: version(running),
            folder,
            state: Mutex::default(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("no holder panics")
    }

    /// The update there is, as of the last look.
    pub fn update(&self) -> Option<Update> {
        self.state().update.clone()
    }

    pub fn came(&self) -> Option<Progress> {
        self.state().came
    }

    /// Looks, on a thread of its own, when that is due by the time of day `now`: a computer that sleeps
    /// stops every other clock. To be called again and again; while the app is `busy` nothing begins.
    /// That nothing could be found out is told to nobody.
    pub fn tick(&self, now: SystemTime, busy: bool) {
        let after = |seconds| now + Duration::from_secs(seconds);
        let Releases {
            after_start_s,
            every_s,
            ..
        } = self.0.releases;
        {
            let mut state = self.state();
            let next = *state.next.get_or_insert(after(after_start_s));
            if busy || now < next {
                return;
            }
            let on = settings::values(&self.0.folder.read_if_there())["look_for_updates"] == true;
            // Turned on, it looks soon.
            state.next = Some(after(if on { every_s } else { after_start_s }));
            if !on {
                return;
            }
        }
        let this = self.clone();
        std::thread::spawn(move || this.look());
    }

    /// Looks now, whatever the switch says, and waits for the answer.
    pub fn look(&self) -> Result<(), Wording> {
        let all = runtime().block_on(published(&self.0.releases.list));
        let all = all.ok_or_else(|| say!("update.not_known"))?;
        let update = self.newest(all);
        self.state().update = update;
        Ok(())
    }

    /// The highest version above the one that runs, of those that have a file for this system.
    fn newest(&self, all: Vec<Release>) -> Option<Update> {
        let running = self.0.running?;
        let here = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let name = self.0.releases.files.get(&here)?;
        let all = all.into_iter().filter(|one| !one.draft && !one.prerelease);
        let newer = all.filter_map(|one| {
            let number = version(&one.tag_name).filter(|number| *number > running)?;
            let [major, minor, patch] = number;
            let version = format!("{major}.{minor}.{patch}");
            let name = dotted(&name.replace("{version}", &version));
            let mut assets = one.assets.into_iter();
            let asset = assets.find(|asset| dotted(&asset.name) == name)?;
            // Without its hash there is nothing to compare what came with, and it is refused.
            let digest = asset.digest.unwrap_or_default();
            let update = Update {
                version,
                page: one.html_url,
                address: asset.browser_download_url,
                file: ModelFile {
                    filename: asset.name,
                    size: asset.size,
                    sha256: digest.trim_start_matches("sha256:").into(),
                },
            };
            Some((number, update))
        });
        newer
            .max_by_key(|(number, _)| *number)
            .map(|(_, update)| update)
    }

    /// Fetches the file of the update there is, and says where it is and which version. It has the
    /// SHA-256 that GitHub gives for it, or it is not kept.
    pub fn download(&self) -> Result<(PathBuf, String), Wording> {
        let update = self.update().ok_or_else(|| say!("update.not_known"))?;
        let folder = self.0.folder.at(AppFile::Updates);
        let progress = |progress| self.state().came = Some(progress);
        let got = download(&update.address, &update.file, &folder, progress);
        let got = runtime().block_on(got);
        self.state().came = None;
        let file = got.map_err(|error| match error {
            DownloadError::Refused { status } => {
                say!("update.refused", status = u32::from(status))
            }
            DownloadError::WrongFile => say!("update.wrong_file"),
            DownloadError::Disk { folder, detail } => {
                let folder = folder.display().to_string();
                say!("update.not_saved", folder = folder, why = detail)
            }
            DownloadError::Connection { .. } | DownloadError::Busy => error.words(),
        })?;
        Ok((file, update.version))
    }

    /// `update.get`, for a shell that opens the update's page.
    pub fn view(&self) -> Value {
        let newer = self.update().map(|update| update.version);
        json!({"newer": newer, "installs": false, "step": null})
    }

    /// The pages' methods that need no shell; none for another.
    pub fn answer(&self, request: &Request) -> Option<Answer> {
        Some(match request.method.as_str() {
            "update.get" => Ok(self.view()),
            "update.look" => self.look().map(|()| self.view()).map_err(Refused::failed),
            _ => return None,
        })
    }
}

type Version = [u32; 3];

/// `0.1.1`, also with a `v` before it; none for anything else.
fn version(text: &str) -> Option<Version> {
    let numbers = text.strip_prefix('v').unwrap_or(text).split('.');
    let numbers: Option<Vec<u32>> = numbers.map(|number| number.parse().ok()).collect();
    numbers?.try_into().ok()
}

/// A file's name as GitHub keeps it: a dot where there was a space, or another sign it does not take.
fn dotted(name: &str) -> String {
    let taken = |sign: char| sign.is_ascii_alphanumeric() || "._-".contains(sign);
    name.replace(|sign| !taken(sign), ".")
}

/// What is read of one of GitHub's releases.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// `sha256:…`; none for a file from before GitHub said it.
    digest: Option<String>,
    browser_download_url: String,
}

/// The releases of `list`; none when it cannot be found out, for whatever reason: no network, a
/// repository that is not public, too many who ask from one address.
async fn published(list: &str) -> Option<Vec<Release>> {
    let client = reqwest::Client::builder()
        // GitHub answers nobody without a name.
        .user_agent("lighten")
        .timeout(ANSWERS_IN)
        .build()
        .expect("a client with a name and a limit builds");
    let answer = client.get(list).send().await.ok()?;
    let answer = answer.error_for_status().ok()?.bytes().await.ok()?;
    serde_json::from_slice(&answer).ok()
}
