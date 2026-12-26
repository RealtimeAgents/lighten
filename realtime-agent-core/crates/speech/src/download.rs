//! A model file from Hugging Face into a folder.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ra_words::{Wording, say};
use reqwest::StatusCode;
use reqwest::header::RANGE;
use sha2::{Digest, Sha256};
use tokio::fs::{self, File};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::catalog::ModelFile;

/// Where the catalog's files are: `{HUGGING_FACE}/{repository}/resolve/{revision}/{filename}`.
pub const HUGGING_FACE: &str = "https://huggingface.co";

/// Progress is reported each time this many more bytes have come, and at the end: a model is
/// hundreds of megabytes and comes in pieces of a few kilobytes.
const REPORT_EVERY: u64 = 1 << 20;

/// How far a download is, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// Why a download did not end with the file in place, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// The server could not be reached, or the connection broke or stalled. What came is kept,
    /// and the next download of the file goes on from there.
    Connection {
        done: u64,
        total: u64,
        detail: Wording,
    },
    /// The server answered with an error status.
    Refused { status: u16 },
    /// The whole file came and is not the one the catalog names: it was deleted.
    WrongFile,
    /// The folder could not be written to.
    Disk { folder: PathBuf, detail: String },
    /// Another download of the same file is under way: another copy of the app has its part.
    Busy,
}

impl DownloadError {
    /// What the user is told.
    pub fn words(&self) -> Wording {
        match self {
            DownloadError::Connection {
                done,
                total,
                detail,
            } => say!(
                "speech.broke_off",
                done = megabytes(*done),
                total = megabytes(*total),
                why = detail
            ),
            DownloadError::Refused { status } => {
                say!("speech.refused", status = u32::from(*status))
            }
            DownloadError::WrongFile => say!("speech.wrong_file"),
            DownloadError::Busy => say!("speech.busy"),
            DownloadError::Disk { folder, detail } => {
                let folder = folder.display().to_string();
                say!("speech.not_saved", folder = folder, why = detail)
            }
        }
    }
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words())
    }
}

impl std::error::Error for DownloadError {}

/// Downloads `file` from `url` into `folder` and returns where it is.
///
/// The bytes go to `<filename>.part` first; a part left by a download that broke off or was
/// stopped is gone on from with a Range request. The whole file must have the catalog's size and
/// SHA-256 before it is renamed to its own name; one that does not is deleted. A file already in
/// place with the catalog's size is returned at once; one of another size is not the model (a
/// copy that broke off) and is fetched anew. The part is this download's alone while it runs:
/// a second one, of another copy of the app, is refused with [`DownloadError::Busy`]. `progress` hears the bytes so far, once at the start (a resumed
/// download starts above 0), then after each megabyte and at the end. To stop the download,
/// drop the future: the part stays for the next one.
pub async fn download(
    url: &str,
    file: &ModelFile,
    folder: &Path,
    mut progress: impl FnMut(Progress),
) -> Result<PathBuf, DownloadError> {
    let target = folder.join(&file.filename);
    if is_whole(&target, file) {
        return Ok(target);
    }
    let disk = |error: std::io::Error| DownloadError::Disk {
        folder: folder.to_path_buf(),
        detail: error.to_string(),
    };
    fs::create_dir_all(folder).await.map_err(disk)?;
    let part = folder.join(format!("{}.part", file.filename));
    let total = file.size;
    // Held to the end of this download: the system gives the lock to one holder at a time, and
    // lets go of it when the file is closed, also when the app ends without a word.
    // Everything goes through this one: on Windows the lock keeps out even this process's others.
    let held = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part)
        .map_err(disk)?;
    match held.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Err(DownloadError::Busy),
        Err(std::fs::TryLockError::Error(error)) => return Err(disk(error)),
    }
    let mut done = held.metadata().map_err(disk)?.len();
    if done > total {
        held.set_len(0).map_err(disk)?;
        done = 0;
    }
    let mut out = File::from_std(held);
    let mut hash = Sha256::new();
    // To the end of what is there, where the rest goes.
    hash_file(&mut out, &mut hash).await.map_err(disk)?;
    progress(Progress { done, total });

    if done < total {
        let cut = |done: u64, error: reqwest::Error| DownloadError::Connection {
            done,
            total,
            detail: describe(&error),
        };
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            // A connection that has given nothing for this long is dead; the part is kept.
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("a client with timeouts builds");
        let mut request = client.get(url);
        if done > 0 {
            request = request.header(RANGE, format!("bytes={done}-"));
        }
        let mut response = request.send().await.map_err(|error| cut(done, error))?;
        match response.status() {
            StatusCode::PARTIAL_CONTENT if done > 0 => {}
            // The server sent the whole file: it starts again.
            StatusCode::OK => {
                done = 0;
                hash = Sha256::new();
                out.set_len(0).await.map_err(disk)?;
                out.rewind().await.map_err(disk)?;
            }
            status => {
                return Err(DownloadError::Refused {
                    status: status.as_u16(),
                });
            }
        }
        let mut reported = done;
        let ended = loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                ended => break ended,
            };
            out.write_all(&chunk).await.map_err(disk)?;
            hash.update(&chunk);
            done += chunk.len() as u64;
            if done - reported >= REPORT_EVERY {
                progress(Progress { done, total });
                reported = done;
            }
        };
        // Also of a transfer that broke off: a thread of tokio's writes, and until it has, the part
        // is shorter than is said here and its lock is held against the next try.
        out.flush().await.map_err(disk)?;
        ended.map_err(|error| cut(done, error))?;
        if done < total {
            return Err(DownloadError::Connection {
                done,
                total,
                detail: say!("speech.connection_broke"),
            });
        }
        if reported != done {
            progress(Progress { done, total });
        }
    }

    let sha256: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if done != total || sha256 != file.sha256.to_lowercase() {
        fs::remove_file(&part).await.map_err(disk)?;
        return Err(DownloadError::WrongFile);
    }
    fs::rename(&part, &target).await.map_err(disk)?;
    Ok(target)
}

/// Whether the file at `path` is there with the size the catalog gives for `file`. Its bytes
/// were checked against the catalog's SHA-256 before it was given its name; a file of another
/// size under that name was put there some other way, and is not the model.
pub fn is_whole(path: &Path, file: &ModelFile) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == file.size)
}

/// Feeds the bytes of the file, from its start to its end, to `hash`.
async fn hash_file(file: &mut File, hash: &mut Sha256) -> std::io::Result<()> {
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        hash.update(&buffer[..read]);
    }
}

/// What went wrong with a request, in a few words.
fn describe(error: &reqwest::Error) -> Wording {
    if error.is_timeout() {
        say!("speech.connection_stalled")
    } else if error.is_connect() {
        say!("speech.not_reached")
    } else {
        say!("speech.connection_broke")
    }
}

/// Bytes as megabytes, or gigabytes from a thousand megabytes on: "312 MB", "2.35 GB".
fn megabytes(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    if megabytes >= 1000.0 {
        format!("{:.2} GB", megabytes / 1000.0)
    } else {
        format!("{megabytes:.0} MB")
    }
}
