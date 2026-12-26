//! A policy's JavaScript in a process of its own: [`Apart`] starts `ra-policy-engine`
//! ([`crate::helper`]), which the system restricts before it reads the policy, and answers its
//! questions over two pipes. The process is trusted with nothing: what it returns is read as a
//! tick's result like any other, and every action still passes the engine's rules and the gate.
//! A call that does not come back in time, or a process that grew too large or ended, is a
//! failed call ([`Failure::Stopped`]): the process is killed, and the next call starts another
//! one with the same policy.

use std::io::Read;
use std::marker::PhantomData;
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::js::{Evaluator, Failure, Host, Limits};
use crate::wire::{
    ANSWER, CALL, LOAD, LOADED, QUERY, REFUSED, RESULT, joined, read_frame, split, write_frame,
};

/// A process is given this long to start and to give up what it gives up, on top of the limit
/// of a call for loading the policy.
const START_MS: u64 = 3000;
/// A call that has not come back this long after its own limit is the process hanging: the
/// policy's own limit, kept inside the process, would have ended a call that only ran long.
const KILL_AFTER_MS: u64 = 250;
/// What the process may hold beside the policy's memory: the JavaScript engine itself, the
/// policy's text and the frames that pass through.
const BESIDE_BYTES: u64 = 96 << 20;

/// One policy in a process of its own.
pub struct Apart<H> {
    helper: PathBuf,
    tools: String,
    source: String,
    limits: Limits,
    process: Option<Process>,
    functions: Vec<String>,
    host: PhantomData<fn(H)>,
}

struct Process {
    child: Child,
    input: ChildStdin,
    output: Output,
}

/// The process's output, read until a deadline: a read waits for bytes no longer than that.
struct Until<'a> {
    output: &'a mut Output,
    deadline: Instant,
}

#[cfg(unix)]
type Output = ChildStdout;

#[cfg(unix)]
impl Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        let mut waited = libc::pollfd {
            fd: self.output.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // A part of a millisecond counts as one: zero would not wait at all.
        let ms = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as libc::c_int;
        // SAFETY: `waited` is one whole pollfd that lives through the call.
        match unsafe { libc::poll(&mut waited, 1, ms) } {
            0 => Err(std::io::ErrorKind::TimedOut.into()),
            // Readable, or closed: the read says which.
            1.. => self.output.read(buffer),
            _ => Err(std::io::Error::last_os_error()),
        }
    }
}

/// Windows has no wait for a pipe's bytes that ends at a time: a thread reads them, until the
/// process's end closes the pipe, and the wait is for what it hands over.
#[cfg(windows)]
struct Output {
    read: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    left: std::io::Cursor<Vec<u8>>,
}

#[cfg(windows)]
impl From<ChildStdout> for Output {
    fn from(mut pipe: ChildStdout) -> Self {
        let (hand_over, read) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut room = vec![0; 64 << 10];
            loop {
                let bytes = pipe.read(&mut room).map(|many| room[..many].to_vec());
                let last = !matches!(&bytes, Ok(bytes) if !bytes.is_empty());
                if hand_over.send(bytes).is_err() || last {
                    return;
                }
            }
        });
        Self {
            read,
            left: std::io::Cursor::default(),
        }
    }
}

#[cfg(windows)]
impl Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
        let Output { read, left } = &mut *self.output;
        if left.position() == left.get_ref().len() as u64 {
            let wait = self.deadline.saturating_duration_since(Instant::now());
            *left = match read.recv_timeout(wait) {
                Ok(bytes) => std::io::Cursor::new(bytes?),
                Err(Timeout) => return Err(std::io::ErrorKind::TimedOut.into()),
                Err(Disconnected) => return Ok(0),
            };
        }
        left.read(buffer)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Killing a process that has ended already is an error of no consequence.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    /// The next frame, by `deadline`; an error says in words why there is none.
    fn next(&mut self, deadline: Instant, waited_ms: u64) -> Result<(u8, Vec<u8>), String> {
        let mut output = Until {
            output: &mut self.output,
            deadline,
        };
        match read_frame(&mut output) {
            Ok(Some(frame)) => Ok(frame),
            // Its output closed, at a frame's start or inside one.
            Ok(None) => Err(self.ended()),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Err(self.ended()),
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => Err(format!(
                "the engine's process did not answer within {waited_ms} ms and was stopped"
            )),
            Err(error) => Err(format!(
                "the engine's process sent what is no answer ({error}) and was stopped"
            )),
        }
    }

    /// How the process ended, in words. One that closed its output and lives on is ended here:
    /// waited for alive, it would keep the caller for good. Killing one that has ended changes
    /// nothing of how it ended.
    fn ended(&mut self) -> String {
        let _ = self.child.kill();
        let ended = match self.child.wait() {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        format!("the engine's process ended ({ended})")
    }

    fn send(&mut self, kind: u8, body: &[u8]) -> Result<(), String> {
        write_frame(&mut self.input, kind, body)
            .map_err(|error| format!("the engine's process is gone ({error})"))
    }

    /// How much memory the process holds now, when the system says.
    fn resident(&self) -> Option<u64> {
        resident(self.child.id())
    }
}

#[cfg(target_os = "linux")]
fn resident(pid: u32) -> Option<u64> {
    let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: sysconf only reads its argument.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(pages * u64::try_from(page).ok()?)
}

#[cfg(target_os = "macos")]
fn resident(pid: u32) -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::uninit();
    // SAFETY: the buffer is a whole rusage_info_v2, the flavor asked for, and is read only when
    // the call says it filled it.
    let filled = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V2,
            usage.as_mut_ptr().cast(),
        )
    };
    (filled == 0).then(|| unsafe { usage.assume_init() }.ri_phys_footprint)
}

/// What the process that was started holds: the restricted one it starts and waits for is held
/// to its limit by the system (`restrict_windows.rs`).
#[cfg(windows)]
fn resident(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a plain structure of numbers; it is read only when the call says it filled it, and
    // the handle, refused if null, is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        let mut held: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let filled = GetProcessMemoryInfo(process, &mut held, size_of_val(&held) as u32);
        CloseHandle(process);
        (filled != 0).then_some(held.PagefileUsage as u64)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn resident(_pid: u32) -> Option<u64> {
    None
}

impl<H: Host> Apart<H> {
    /// Starts `helper` and loads `source` in it, after `tools`. An error says why it does not
    /// load, in words for the model that wrote it, or why the process did not start.
    pub fn load(helper: &Path, tools: &str, source: &str, limits: Limits) -> Result<Self, String> {
        let mut apart = Apart {
            helper: helper.to_path_buf(),
            tools: tools.to_string(),
            source: source.to_string(),
            limits,
            process: None,
            functions: Vec::new(),
            host: PhantomData,
        };
        apart.start()?;
        Ok(apart)
    }

    /// Starts a process and loads the policy in it.
    fn start(&mut self) -> Result<(), String> {
        let most = self.limits.memory_bytes as u64 + BESIDE_BYTES;
        let mut command = Command::new(&self.helper);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            // Or a console window opens for it.
            windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
        );
        let mut child = command
            .arg("--memory-mb")
            .arg((most >> 20).to_string())
            // Nothing of the core's environment: its keys are there.
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                format!(
                    "the engine's process {} did not start: {error}",
                    self.helper.display()
                )
            })?;
        crate::aside::started(&child);
        let input = child
            .stdin
            .take()
            .expect("its input was asked to be a pipe");
        let output = child
            .stdout
            .take()
            .expect("its output was asked to be a pipe");
        #[cfg(windows)]
        let output = Output::from(output);
        quiet_pipe(&input);
        let mut process = Process {
            child,
            input,
            output,
        };
        let asked =
            json!({"tools": self.tools, "source": self.source, "limits": self.limits}).to_string();
        process.send(LOAD, asked.as_bytes())?;
        let wait_ms = START_MS + self.limits.call_ms;
        let deadline = Instant::now() + Duration::from_millis(wait_ms);
        let (kind, body) = process.next(deadline, wait_ms)?;
        let loaded: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if kind != LOADED || loaded.get("ok").is_none() {
            return Err(match loaded["error"].as_str() {
                Some(why) => why.to_string(),
                None => "the engine's process sent what is no answer and was stopped".into(),
            });
        }
        self.functions = serde_json::from_value(loaded["ok"].clone()).unwrap_or_default();
        self.process = Some(process);
        Ok(())
    }

    /// One call in the process there is. An error is the process's end: the caller lets it go.
    fn ask(&mut self, name: &str, argument: &str, host: &mut H) -> Result<Value, String> {
        let limits = self.limits;
        let process = self.process.as_mut().expect("the caller saw a process");
        process.send(CALL, &joined(name, argument))?;
        let wait_ms = limits.call_ms + KILL_AFTER_MS;
        let deadline = Instant::now() + Duration::from_millis(wait_ms);
        let result = loop {
            let (kind, body) = process.next(deadline, wait_ms)?;
            match kind {
                QUERY => {
                    let (question, args) = split(&body)
                        .ok_or("the engine's process sent what is no question and was stopped")?;
                    match host.query(question, args) {
                        Ok(answer) => process.send(ANSWER, answer.as_bytes())?,
                        Err(why) => process.send(REFUSED, why.as_bytes())?,
                    }
                }
                RESULT => break serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                _ => {
                    return Err(
                        "the engine's process sent what is no answer and was stopped".into(),
                    );
                }
            }
        };
        let most = limits.memory_bytes as u64 + BESIDE_BYTES;
        if let Some(held) = process.resident().filter(|held| *held > most) {
            return Err(format!(
                "the engine's process held {} MB, more than the {} MB it may, and was stopped",
                held >> 20,
                most >> 20
            ));
        }
        Ok(result)
    }
}

/// A write to a process that has ended must be an error, not a signal that ends the core. Rust
/// programs ignore that signal from their start; the Mac app is not one.
#[cfg(target_os = "macos")]
fn quiet_pipe(input: &ChildStdin) {
    // SAFETY: the descriptor is the open pipe `input` owns; the call only sets a flag on it.
    unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETNOSIGPIPE, 1) };
}

#[cfg(not(target_os = "macos"))]
fn quiet_pipe(_input: &ChildStdin) {}

impl<H: Host> Evaluator<H> for Apart<H> {
    fn call(&mut self, name: &str, argument: &str, mut host: H) -> (H, Result<String, Failure>) {
        if self.process.is_none()
            && let Err(why) = self.start()
        {
            let why = format!("the engine's process could not be started again: {why}");
            return (host, Err(Failure::Stopped(why)));
        }
        let result = match self.ask(name, argument, &mut host) {
            Ok(result) => result,
            Err(why) => {
                // Dropping it kills it.
                self.process = None;
                return (host, Err(Failure::Stopped(why)));
            }
        };
        let result = if let Some(json) = result["ok"].as_str() {
            Ok(json.to_string())
        } else if result["timeout"] == json!(true) {
            Err(Failure::Timeout)
        } else if result["memory"] == json!(true) {
            Err(Failure::Memory)
        } else {
            let thrown = result["thrown"].as_str().unwrap_or("it returned nothing");
            Err(Failure::Thrown(thrown.to_string()))
        };
        (host, result)
    }

    fn defines(&self, name: &str) -> bool {
        self.functions.iter().any(|known| known == name)
    }

    fn process(&self) -> Option<u32> {
        self.process.as_ref().map(|process| process.child.id())
    }
}
