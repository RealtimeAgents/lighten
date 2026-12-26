//! The process a file runs in: its start, the messages from and to it, and its end.
//!
//! It is minded on a thread of its own, so that reading what it sends, a picture of some hundred
//! kilobytes, say, takes nothing of the session's time, and that a session whose code waits for
//! something still sees it end.

use std::collections::HashMap;
use std::future::pending;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use futures_util::future::{AbortHandle, Abortable, Aborted};
use futures_util::stream::FuturesUnordered;
use ra_cli_agent::process::{login_path, start_with};
use ra_core::broke;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Notify;
use tokio::sync::mpsc::{
    UnboundedReceiver, UnboundedSender, WeakUnboundedSender, unbounded_channel,
};
use tokio::time::{sleep, timeout};

use crate::wire::{Answer, CANCEL, Error, Message, PROTOCOL, Pictures, Settle, read};

/// The Python side, sent to the interpreter, so that it has nothing to install: each module by its
/// name, the one that serves first.
const MODULES: [(&str, &str); 2] = [
    ("realtime_team", include_str!("../package/realtime_team.py")),
    (
        "realtime_parts",
        include_str!("../package/realtime_parts.py"),
    ),
];

/// What the interpreter runs: it takes [`MODULES`] from the first message, and no other of these
/// names that may be installed. The two pipes get
/// descriptors that no `print` of the file's reaches, nor a program it starts; what it prints goes
/// to the standard error. The folder it runs in is not looked in for modules: only the file itself
/// was agreed to. It is in single quotes on the command line and so has none, nor a backslash.
const BOOT: &str = r#"
import json, os, sys
from importlib.util import spec_from_loader
if sys.version_info < (3, 9):
    sys.exit("Python 3.9 or newer is needed, and this is " + sys.version.split()[0])
sys.path[:] = [place for place in sys.path if place]
into, out = os.dup(0), os.dup(1)
os.dup2(os.open(os.devnull, os.O_RDONLY), 0)
os.dup2(2, 1)
sys.stdout.reconfigure(line_buffering=True)
if os.name == "nt":
    import msvcrt
    msvcrt.setmode(into, os.O_BINARY)
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
def read(size):
    some = b""
    while len(some) < size:
        more = os.read(into, size - len(some))
        if not more:
            sys.exit()
        some += more
    return some
line = read(1)
while line[-1] != 10:
    line += read(1)
hello = json.loads(line)
names = hello["params"]["modules"]
class Brought:
    texts = dict(zip(names, map(read, hello["blobs"])))
    def find_spec(self, name, path=None, target=None):
        return spec_from_loader(name, self) if name in self.texts else None
    def create_module(self, spec):
        return None
    def exec_module(self, module):
        module.__file__ = module.__name__ + ".py"
        exec(compile(self.texts[module.__name__], module.__file__, "exec"), module.__dict__)
sys.meta_path.insert(0, Brought())
__import__(names[0])._serve(into, out, hello["id"])
"#;

/// The number of the message that asks whether it still does anything.
const PING: u64 = 0;

/// How long it may take to end once it is not needed, and to write its last words once it ended.
const ENDS_WITHIN: Duration = Duration::from_millis(500);

/// Where the interpreter was found last: asking the user's login shell can take a second or two.
static PATH: Mutex<Option<String>> = Mutex::new(None);

/// The most of an error's last line that the user is told.
const TOLD: usize = 300;

/// How it is started, and how long it may take.
#[derive(Debug, Clone, PartialEq)]
pub struct Interpreter {
    /// `python3`, the path of another, or a command line that ends in one.
    pub command: String,
    /// The folder it runs in.
    pub folder: PathBuf,
    /// How long the file's code may do nothing but compute before it counts as hung.
    pub answers_within: Duration,
    /// How long the interpreter and the file may take to be there: what the file imports too.
    pub starts_within: Duration,
}

impl Interpreter {
    pub fn new(command: impl Into<String>, folder: impl Into<PathBuf>) -> Self {
        Self {
            command: command.into(),
            folder: folder.into(),
            answers_within: Duration::from_secs(10),
            starts_within: Duration::from_secs(30),
        }
    }
}

/// A file as it was read. What runs is this text, whatever becomes of the file.
#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub text: Bytes,
}

impl Source {
    /// What the user knows it by.
    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }
}

/// It runs, and ends when nobody holds this any more.
pub(crate) struct Process {
    out: UnboundedSender<Message>,
    calls: Arc<Calls>,
    numbers: AtomicU64,
    file: String,
}

/// What it was asked and has not answered.
#[derive(Default)]
struct Calls {
    open: Mutex<Open>,
    ponged: Notify,
    /// How many messages went one way or the other.
    messages: AtomicU64,
}

#[derive(Default)]
struct Open {
    calls: HashMap<u64, UnboundedSender<Heard>>,
    /// It has ended, and why, for the user.
    over: Option<String>,
}

/// What comes from the file's code for one call.
pub(crate) enum Heard {
    Asks {
        id: u64,
        method: String,
        params: Value,
        pictures: Vec<Bytes>,
    },
    Tells {
        method: String,
        params: Value,
    },
    /// The call is over.
    Over(Answer),
}

/// One thing the file's code was asked to do. Dropped before it is over, that code is broken off.
pub(crate) struct Call {
    pub process: Arc<Process>,
    pub number: u64,
    heard: UnboundedReceiver<Heard>,
}

/// What is done when it ends by itself: with why, and whether somebody waited for something.
type Ended = Box<dyn FnOnce(String, bool) + Send>;

impl Process {
    /// Starts it and has it run the `others`, whose classes the file's may have among its values, and
    /// then the file. `then` is asked of it before it counts as there. This
    /// waits.
    pub fn start(
        interpreter: &Interpreter,
        source: &Source,
        others: &[Source],
        then: Option<(&'static str, Value)>,
        ended: impl FnOnce(String, bool) + Send + 'static,
    ) -> Result<(Arc<Self>, Value), String> {
        let interpreter = interpreter.clone();
        let sources: Vec<_> = others.iter().chain([source]).cloned().collect();
        let (there, is_there) = mpsc::channel();
        let ended = Box::new(ended);
        std::thread::Builder::new()
            .name("python".into())
            .spawn(broke::heard(move || {
                lives(&interpreter, &sources, then, &there, ended);
            }))
            .map_err(|error| format!("{error}."))?;
        is_there.recv().expect("it says whether it is there")
    }

    /// Asks the file's code to do something.
    pub fn call(self: &Arc<Self>, method: &'static str, params: Value) -> Call {
        self.calls(method, params, Pictures::default(), None)
    }

    pub fn calls(
        self: &Arc<Self>,
        method: &'static str,
        params: Value,
        pictures: Pictures,
        settle: Option<u64>,
    ) -> Call {
        let number = self.numbers.fetch_add(1, Ordering::Relaxed);
        let (to, heard) = unbounded_channel();
        let mut open = self.calls.open.lock().expect("no holder panics");
        // Otherwise `to` is dropped here, and the call reads why.
        if open.over.is_none() {
            open.calls.insert(number, to);
        }
        drop(open);
        let mut asks = Message::asks(number, method, params).with(pictures);
        asks.settle = settle.map(|token| Settle {
            call: number,
            token,
        });
        self.sends(asks);
        Call {
            process: self.clone(),
            number,
            heard,
        }
    }

    pub fn sends(&self, message: Message) {
        self.calls.messages.fetch_add(1, Ordering::Relaxed);
        // It is gone only when the process has ended, which each call reads for itself.
        let _ = self.out.send(message);
    }

    pub fn is_over(&self) -> bool {
        let open = self.calls.open.lock().expect("no holder panics");
        open.over.is_some()
    }

    pub fn messages(&self) -> u64 {
        self.calls.messages.load(Ordering::Relaxed)
    }

    /// An error of the file's code, for the user.
    pub fn raised(&self, error: &Error) -> String {
        raised(&self.file, error)
    }
}

impl Call {
    /// The next thing of it. An error, once the process has ended, is why, for the user.
    pub async fn next(&mut self) -> Result<Heard, String> {
        match self.heard.recv().await {
            Some(heard) => Ok(heard),
            None => {
                let open = self.process.calls.open.lock().expect("no holder panics");
                Err(open.over.clone().expect("a call is closed by the end"))
            }
        }
    }

    pub fn answers(&self, id: u64, answer: Answer, settle: Option<u64>) {
        let mut answers = Message::answers(id, answer);
        answers.settle = settle.map(|token| Settle {
            call: self.number,
            token,
        });
        self.process.sends(answers);
    }

    /// What it comes to, for one that asks nothing meanwhile.
    async fn over(mut self) -> Result<Value, String> {
        loop {
            match self.next().await? {
                Heard::Over(Ok((value, _))) => return Ok(value),
                Heard::Over(Err(error)) => return Err(self.process.raised(&error)),
                Heard::Asks { .. } | Heard::Tells { .. } => {}
            }
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut open = self.process.calls.open.lock().expect("no holder panics");
        let under_way = open.calls.remove(&self.number).is_some();
        drop(open);
        if under_way {
            (self.process).sends(Message::tells(CANCEL, json!({ "id": self.number })));
        }
    }
}

fn raised(file: &str, error: &Error) -> String {
    let data = error.data.as_ref();
    let line = data.and_then(|raised| raised.line);
    let file = data
        .and_then(|raised| raised.file.as_deref())
        .unwrap_or(file);
    let place = line.map_or(String::new(), |line| format!(" in line {line}"));
    sentence(&format!("{file} failed{place}: {}", error.message))
}

fn sentence(text: &str) -> String {
    match text.char_indices().nth(TOLD) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => format!("{}.", text.trim_end_matches('.')),
    }
}

/// The process from its start to its end.
fn lives(
    interpreter: &Interpreter,
    sources: &[Source],
    then: Option<(&'static str, Value)>,
    there: &mpsc::Sender<Result<(Arc<Process>, Value), String>>,
    ended: Ended,
) {
    let calls = Arc::<Calls>::default();
    let was_there = AtomicBool::new(false);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let why = match runtime {
        Ok(runtime) => {
            let is_there = |made| {
                was_there.store(true, Ordering::Relaxed);
                let _ = there.send(Ok(made));
            };
            runtime.block_on(runs(interpreter, sources, then, &calls, is_there))
        }
        Err(error) => Some(error.to_string()),
    };
    let Some(why) = why else { return };
    let why = sentence(&why);
    if !was_there.into_inner() {
        let _ = there.send(Err(why));
        return;
    }
    let under_way = {
        let mut open = calls.open.lock().expect("no holder panics");
        open.over = Some(why.clone());
        std::mem::take(&mut open.calls)
    };
    let waited = !under_way.is_empty();
    // From here on they read why.
    drop(under_way);
    ended(why, waited);
}

/// `None` when it ended because nobody needs it any more; otherwise why it did, or never was there.
async fn runs(
    interpreter: &Interpreter,
    sources: &[Source],
    then: Option<(&'static str, Value)>,
    calls: &Arc<Calls>,
    is_there: impl FnOnce((Arc<Process>, Value)),
) -> Option<String> {
    let file = sources.last().expect("its own").name();
    let command = format!("{} -c '{BOOT}'", interpreter.command);
    let folder = interpreter.folder.display().to_string();
    let known = PATH.lock().unwrap().clone();
    let path = match known {
        Some(path) => path,
        None => login_path().await,
    };
    let mut child = match start_with(&command, &folder, &path) {
        Ok(child) => {
            *PATH.lock().unwrap() = Some(path);
            child
        }
        Err(why) => return Some(format!("{file} cannot run: {why}")),
    };
    let piped = "it was started with pipes";
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let last_words = Arc::<Mutex<String>>::default();
    let errors = tokio::spawn(prints(
        child.stderr.take().expect(piped),
        file.clone(),
        last_words.clone(),
    ));

    let (out, to_write) = unbounded_channel();
    let weak = out.downgrade();
    let process = Arc::new(Process {
        out,
        calls: calls.clone(),
        // The first is the ping's.
        numbers: AtomicU64::new(PING + 1),
        file: file.clone(),
    });
    let minds = async {
        let starts = begins(process, sources, then);
        match timeout(interpreter.starts_within, starts).await {
            Ok(Ok(made)) => is_there(made),
            Ok(Err(why)) => return why,
            Err(_) => {
                let seconds = interpreter.starts_within.as_secs_f64();
                return format!("{file} was not ready after {seconds} seconds");
            }
        }
        watches(calls, &weak, interpreter.answers_within).await;
        let seconds = interpreter.answers_within.as_secs_f64();
        format!("{file} did nothing for {seconds} seconds")
    };
    let read = reads(stdout.expect(piped), calls);
    let why = tokio::select! {
        () = writes(stdin.expect(piped), to_write) => None,
        rubbish = read => match rubbish {
            Some(what) => Some(format!("{file} wrote what is no message: {what}")),
            None => {
                let _ = timeout(ENDS_WITHIN, errors).await;
                let last = last_words.lock().expect("no holder panics").clone();
                Some(match last.is_empty() {
                    true => format!("{file} ended by itself"),
                    false => format!("{file} ended: {last}"),
                })
            }
        },
        why = minds => Some(why),
    };
    if why.is_none() {
        // Its end of the pipe is closed, at which it ends by itself.
        let _ = timeout(ENDS_WITHIN, child.wait()).await;
    }
    let _ = child.kill().await;
    why
}

/// The two sides greet each other, the files are run, and `then` is asked.
async fn begins(
    process: Arc<Process>,
    sources: &[Source],
    then: Option<(&'static str, Value)>,
) -> Result<(Arc<Process>, Value), String> {
    let texts = MODULES.map(|(_, text)| Bytes::from_static(text.as_bytes()));
    let params = json!({ "protocol": PROTOCOL, "modules": MODULES.map(|(name, _)| name) });
    let hello = process.calls("hello", params, Pictures(texts.into()), None);
    let theirs = hello.over().await?;
    if theirs["protocol"] != PROTOCOL {
        return Err(format!("it speaks another version: {theirs}"));
    }
    let mut made = Value::Null;
    for source in sources {
        let (text, name) = (Pictures(vec![source.text.clone()]), source.name());
        let params = json!({
            // As `import` would name it.
            "name": name.strip_suffix(".py").unwrap_or(&name),
            "path": source.path,
        });
        made = process.calls("load", params, text, None).over().await?;
    }
    if let Some((method, params)) = then {
        made = process.call(method, params).over().await?;
    }
    Ok((process, made))
}

/// Returns once nobody has anything to write any more.
async fn writes(mut into: impl AsyncWrite + Unpin, mut messages: UnboundedReceiver<Message>) {
    while let Some(mut message) = messages.recv().await {
        let line = message.line();
        let written = async {
            into.write_all(&line).await?;
            for picture in &message.pictures {
                into.write_all(picture).await?;
            }
            into.flush().await
        };
        if written.await.is_err() {
            // It is gone, which whoever reads from it sees too, and why.
            return pending().await;
        }
    }
}

/// Hands on what it says. Returns at its end, with what came if that was no message.
async fn reads(from: impl AsyncRead + Unpin, calls: &Calls) -> Option<String> {
    let mut from = BufReader::with_capacity(1 << 16, from);
    loop {
        let message = match Message::read(&mut from).await {
            Ok(message) => message?,
            Err(why) => return Some(why),
        };
        if message.id == Some(PING) {
            calls.ponged.notify_one();
            continue;
        }
        calls.messages.fetch_add(1, Ordering::Relaxed);
        let Message {
            id,
            method,
            params,
            pictures,
            ..
        } = message;
        let (call, heard) = match (id, method) {
            (Some(id), None) => {
                let answer = match message.error {
                    Some(error) => Err(error),
                    None => Ok((message.result.unwrap_or_default(), pictures)),
                };
                (id, Heard::Over(answer))
            }
            (id, Some(method)) => {
                let Some(call) = params["call"].as_u64() else {
                    return Some(format!("{method} is for no call"));
                };
                let method = method.into_owned();
                let heard = match id {
                    Some(id) => Heard::Asks {
                        id,
                        method,
                        params,
                        pictures,
                    },
                    None => Heard::Tells { method, params },
                };
                (call, heard)
            }
            (None, None) => return Some("it has neither a number nor a method".into()),
        };
        let mut open = calls.open.lock().expect("no holder panics");
        let to = match &heard {
            Heard::Over(_) => open.calls.remove(&call),
            _ => open.calls.get(&call).cloned(),
        };
        drop(open);
        // Of one that is over the code was told so already, and all that waits there ended.
        if let Some(to) = to {
            let _ = to.send(heard);
        }
    }
}

/// Returns when it was asked for something and does not so much as say that it is there.
async fn watches(calls: &Calls, out: &WeakUnboundedSender<Message>, within: Duration) {
    loop {
        sleep((within / 10).min(Duration::from_secs(1))).await;
        let open = calls.open.lock().expect("no holder panics").calls.len();
        if open == 0 {
            continue;
        }
        if let Some(out) = out.upgrade() {
            let _ = out.send(Message::asks(PING, "ping", Value::Null));
        }
        if timeout(within, calls.ponged.notified()).await.is_err() {
            return;
        }
    }
}

/// What the file prints, and its errors, go to our standard error; the last line is kept.
async fn prints(from: impl AsyncRead + Unpin, file: String, last: Arc<Mutex<String>>) {
    let mut lines = BufReader::new(from).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        eprintln!("[{file}] {line}");
        if !line.trim().is_empty() {
            *last.lock().expect("no holder panics") = line.trim().to_string();
        }
    }
}

/// What the file's code asks for while it does something, each answered once that is known.
pub(crate) struct Asked<T> {
    out: FuturesUnordered<Abortable<Asking<T>>>,
    /// What ends one that nobody waits for any more.
    broken_off: HashMap<u64, AbortHandle>,
}

/// With the number it was asked under.
type Asking<T> = Pin<Box<dyn Future<Output = (u64, T)> + Send>>;

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self {
            out: FuturesUnordered::new(),
            broken_off: HashMap::new(),
        }
    }
}

impl<T> Asked<T> {
    pub fn push(&mut self, id: u64, answer: impl Future<Output = T> + Send + 'static) {
        let (break_off, broken_off) = AbortHandle::new_pair();
        let answer: Asking<T> = Box::pin(async move { (id, answer.await) });
        self.out.push(Abortable::new(answer, broken_off));
        self.broken_off.insert(id, break_off);
    }

    /// `$/cancelRequest`.
    pub fn breaks_off(&mut self, params: Value) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Which {
            id: u64,
        }
        let Which { id } = read(params)?;
        if let Some(broken_off) = self.broken_off.remove(&id) {
            broken_off.abort();
        }
        Ok(())
    }

    /// The next of them that is known. It may be waited for in a `select!`, also while there is
    /// none.
    pub async fn next(&mut self) -> (u64, T) {
        loop {
            match self.out.next().await {
                Some(Ok((id, known))) => {
                    self.broken_off.remove(&id);
                    return (id, known);
                }
                Some(Err(Aborted)) => {}
                None => pending().await,
            }
        }
    }
}
