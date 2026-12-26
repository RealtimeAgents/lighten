//! The app's way in for the other programs of its user: each connection is an MCP client, whose lines
//! go to the core and which gets the core's. It is a socket, or on Windows a pipe, that nobody else can
//! open ([`ra_protocol::mcp::place`]). The Mac's `Shell/McpSocket.swift`.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use bytes::Bytes;
use ra_embed::ShellEvent;
use ra_words::{Wording, say};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::executor::Core;

/// The lines for each client, by the number of its connection.
type Clients = Arc<Mutex<HashMap<u64, UnboundedSender<String>>>>;

/// Dropped, it ends every connection, and tells the core so.
pub struct Server {
    core: Arc<dyn Core>,
    clients: Clients,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serves at `place` from now on; or why not, for the user.
    pub fn start(place: &Path, core: Arc<dyn Core>) -> Result<Self, Wording> {
        let not = |error: io::Error| match error.kind() {
            io::ErrorKind::AddrInUse => say!("mcp.served_elsewhere"),
            _ => say!("mcp.not_served", why = error.to_string()),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .map_err(not)?;
        let mut listener = {
            let _entered = runtime.enter();
            way::Listener::open(place).map_err(not)?
        };
        let clients = Clients::default();
        let (stop, stopped) = oneshot::channel::<()>();
        let (all, hears) = (clients.clone(), core.clone());
        let thread = std::thread::spawn(move || {
            let accepts = async move {
                while let Ok(stream) = listener.accept().await {
                    tokio::spawn(serve(stream, all.clone(), hears.clone()));
                }
            };
            runtime.block_on(async {
                tokio::select! {
                    () = accepts => {}
                    _ = stopped => {}
                }
            });
        });
        Ok(Self {
            core,
            clients,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Writes the line to that client, after what was sent to it before. One that is gone takes nothing.
    pub fn reply(&self, connection: u64, line: String) {
        let clients = self.clients.lock().expect("no holder panics");
        if let Some(client) = clients.get(&connection) {
            let _ = client.send(line);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            // One that panicked has said so.
            let _ = thread.join();
        }
        let clients = std::mem::take(&mut *self.clients.lock().expect("no holder panics"));
        for connection in clients.into_keys() {
            let gone = ShellEvent::McpClosed { connection };
            self.core.send(gone, Bytes::new());
        }
    }
}

/// One client, to its end.
async fn serve(stream: impl AsyncRead + AsyncWrite, clients: Clients, core: Arc<dyn Core>) {
    // Across servers: the core may still hear of the last clients of one before this.
    static CLIENTS: AtomicU64 = AtomicU64::new(1);
    let connection = CLIENTS.fetch_add(1, Ordering::Relaxed);
    let all = || clients.lock().expect("no holder panics");
    let (reply, mut replies) = unbounded_channel();
    all().insert(connection, reply);
    let (from, mut to) = tokio::io::split(stream);
    tokio::select! {
        () = hears(BufReader::new(from), connection, &core) => {}
        () = answers(&mut to, &mut replies) => {}
    }
    // Its end is told once: here, or by a server that is closed.
    if all().remove(&connection).is_some() {
        core.send(ShellEvent::McpClosed { connection }, Bytes::new());
    }
    // What was sent to it before.
    answers(&mut to, &mut replies).await;
}

async fn hears(mut from: impl AsyncBufReadExt + Unpin, connection: u64, core: &Arc<dyn Core>) {
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).await.is_ok() && line.ends_with(b"\n") {
        let text = String::from_utf8_lossy(&line);
        let line_of_it = ShellEvent::McpLine {
            connection,
            line: text.trim_end_matches(['\n', '\r']).into(),
        };
        core.send(line_of_it, Bytes::new());
        line.clear();
    }
}

async fn answers(to: &mut (impl AsyncWrite + Unpin), replies: &mut UnboundedReceiver<String>) {
    while let Some(line) = replies.recv().await {
        if to.write_all(format!("{line}\n").as_bytes()).await.is_err() {
            return;
        }
    }
}

#[cfg(unix)]
mod way {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use tokio::net::{UnixListener, UnixStream};

    pub struct Listener(UnixListener, PathBuf);

    impl Listener {
        pub fn open(place: &Path) -> io::Result<Self> {
            let folder = place.parent().unwrap_or(place);
            fs::create_dir_all(folder)?;
            // It keeps others out also in the moment before the socket does.
            fs::set_permissions(folder, Permissions::from_mode(0o700))?;
            if std::os::unix::net::UnixStream::connect(place).is_ok() {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            // A run that ended without closing left it.
            if place.exists() {
                fs::remove_file(place)?;
            }
            let listener = UnixListener::bind(place)?;
            fs::set_permissions(place, Permissions::from_mode(0o600))?;
            Ok(Self(listener, place.into()))
        }

        pub async fn accept(&mut self) -> io::Result<UnixStream> {
            self.0.accept().await.map(|(stream, _)| stream)
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.1);
        }
    }
}

#[cfg(windows)]
mod way {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};

    use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub struct Listener {
        place: PathBuf,
        next: NamedPipeServer,
    }

    impl Listener {
        pub fn open(place: &Path) -> io::Result<Self> {
            /// A client of a server that was just closed holds its end of the pipe a moment longer.
            const HELD: Duration = Duration::from_secs(2);
            let began = Instant::now();
            loop {
                match pipe(place, true) {
                    Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                        if began.elapsed() > HELD {
                            return Err(io::ErrorKind::AddrInUse.into());
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    made => {
                        let place = place.into();
                        return made.map(|next| Self { place, next });
                    }
                }
            }
        }

        pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
            // It fails for a client that has gone again already.
            while self.next.connect().await.is_err() {
                self.next = pipe(&self.place, false)?;
            }
            let next = pipe(&self.place, false)?;
            Ok(std::mem::replace(&mut self.next, next))
        }
    }

    /// One end of the pipe, which this user can open and nobody else. The first one is made only where
    /// no other program has a pipe of that name.
    fn pipe(place: &Path, first: bool) -> io::Result<NamedPipeServer> {
        let allowed = wide(&format!("D:P(A;;GA;;;{})", user()?));
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the text ends with a zero, and what it is made into is freed below.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                allowed.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let mut options = ServerOptions::new();
        // A client says that its input is over with a write of nothing, which only messages carry.
        let options = options
            .first_pipe_instance(first)
            .pipe_mode(PipeMode::Message);
        // SAFETY: the attributes are whole and stay for the call; the descriptor is freed once.
        unsafe {
            let attributes = (&raw mut attributes).cast();
            let pipe = options.create_with_security_attributes_raw(place, attributes);
            LocalFree(descriptor);
            pipe
        }
    }

    /// The number Windows has for the user of this process, as text.
    fn user() -> io::Result<String> {
        let mut token = null_mut();
        // The structure, and the number it points to behind it.
        let mut about = [0_usize; 32];
        let mut text = null_mut();
        // SAFETY: the token is closed, the room is as large as is said and aligned for the structure,
        // and the text, which ends with a zero, is read before it is freed.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let (into, size) = (about.as_mut_ptr(), size_of_val(&about) as u32);
            let read = GetTokenInformation(token, TokenUser, into.cast(), size, &mut 0);
            let failed = io::Error::last_os_error();
            CloseHandle(token);
            if read == 0 {
                return Err(failed);
            }
            let user = &*into.cast::<TOKEN_USER>();
            if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let length = (0..).take_while(|at| *text.add(*at) != 0).count();
            let said = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text.cast());
            Ok(said)
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }
}
