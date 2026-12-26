//! The way to the app: its MCP socket, which it opens while "MCP server" is on in its
//! Settings. Whether other programs may control this computer is the user's to say in the app, so
//! this command never turns that on: it says where the switch is. The app itself it starts.

use std::path::Path;
use std::time::Duration;

use ra_protocol::app_files::{AppFile, home};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

use crate::{End, NO_APP, failed};

/// How long the app has to start and open its socket.
const STARTS: Duration = Duration::from_secs(15);

#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;
#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

#[cfg(unix)]
async fn open(socket: &Path) -> std::io::Result<Stream> {
    Stream::connect(socket).await
}

#[cfg(windows)]
async fn open(pipe: &Path) -> std::io::Result<Stream> {
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(pipe) {
            // Another client came a moment before: the app makes the next end of it.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            opened => return opened,
        }
    }
}

/// The app at `socket`, or the user's own, which is started when it is not running.
pub async fn connect(socket: Option<&Path>) -> Result<Stream, End> {
    let absent = |why: String| End { code: NO_APP, why };
    if let Some(socket) = socket {
        let opened = open(socket).await;
        return opened
            .map_err(|error| absent(format!("nothing answers at {}: {error}", socket.display())));
    }
    let home = home().unwrap_or_default();
    let socket = ra_protocol::mcp::place(&home);
    if let Ok(stream) = open(&socket).await {
        return Ok(stream);
    }
    let config = std::fs::read(AppFile::Config.within(&home))
        .map_err(|_| absent("Lighten is not set up on this computer: open the app once".into()))?;
    let config: Value = serde_json::from_slice(&config).unwrap_or_default();
    if config["mcp"] != true {
        return Err(absent(
            "Lighten takes no commands from other programs yet.\nTurn it on in the app: \
             Settings, Advanced, \"MCP server\". Then try again."
                .into(),
        ));
    }
    start().map_err(absent)?;
    let end = Instant::now() + STARTS;
    while Instant::now() < end {
        if let Ok(stream) = open(&socket).await {
            return Ok(stream);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(absent(format!(
        "Lighten did not answer within {} s. Open it and see whether it asks for something",
        STARTS.as_secs()
    )))
}

/// Starts the app this command came with, through the system and in the background: the app is then
/// a process of its own, with the permissions granted to it and none of the terminal's.
#[cfg(target_os = "macos")]
fn start() -> Result<(), String> {
    let own = std::env::current_exe().and_then(|own| own.canonicalize());
    let own = own.unwrap_or_default();
    let app = (own.ancestors()).find(|folder| folder.extension().is_some_and(|e| e == "app"));
    let mut open = std::process::Command::new("/usr/bin/open");
    open.arg("-g");
    match app {
        Some(app) => open.arg(app),
        None => open.args(["-b", "io.github.realtimeagents.agent"]),
    };
    let opened = open.status().is_ok_and(|status| status.success());
    opened
        .then_some(())
        .ok_or_else(|| "Lighten is not running and could not be started".into())
}

/// The same through Explorer: the app has the user's own rights also from an administrator's
/// terminal, and does not end with the program that started this one.
#[cfg(windows)]
fn start() -> Result<(), String> {
    let own = std::env::current_exe().unwrap_or_default();
    // Out of `bin` ([`ra_protocol::mcp::command`]).
    let folder = own.ancestors().nth(2).unwrap_or(&own);
    let app = folder.join("Lighten.exe");
    // How Explorer ends says nothing of it.
    let begun = app.is_file()
        && std::process::Command::new("explorer")
            .arg(app)
            .spawn()
            .is_ok();
    begun
        .then_some(())
        .ok_or_else(|| "Lighten is not running and could not be started".into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start() -> Result<(), String> {
    Err("Lighten is not running: start it, then try again".into())
}

/// Copies the standard input to the app and the app to the standard output, for an MCP client that
/// starts this command. Once the input ends the app is told so, and answers what is under way.
pub async fn relay(socket: Option<&Path>) -> Result<(), End> {
    let (mut from_app, mut to_app) = tokio::io::split(connect(socket).await?);
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut tokio::io::stdin(), &mut to_app).await;
        let _ = match cfg!(windows) {
            // A pipe has no half that closes: the app takes a write of nothing for the input's end.
            true => to_app.write(&[]).await.map(drop),
            false => to_app.shutdown().await,
        };
    });
    let mut out = tokio::io::stdout();
    let mut piece = [0; 64 * 1024];
    loop {
        match from_app.read(&mut piece).await {
            Ok(0) => return Ok(()),
            Ok(read) => {
                let written = out.write_all(&piece[..read]).await;
                written.map_err(|error| failed(format!("the client is gone: {error}")))?;
                let _ = out.flush().await;
            }
            Err(error) => return Err(failed(format!("the app is gone: {error}"))),
        }
    }
}
