//! Chrome's DevTools protocol over the two pipes a browser of ours is started with
//! (`--remote-debugging-pipe`): JSON, each message ended by a zero byte. No port is open, so no
//! other program on the computer can take the browser over.
//!
//! `chromiumoxide` 0.9 and `headless_chrome` speak it over a WebSocket on a port only, and bring a
//! type for each of the protocol's messages; of those some thirty are used here.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ra_core::broke;
use serde_json::{Value, json};

/// What the browser tells without being asked, of one of its sessions: a page's or a frame's.
pub struct Told {
    pub session: String,
    pub method: String,
    pub params: Value,
}

/// Why a request has no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// The browser's word on it.
    Refused(String),
    Late,
    /// The browser is gone.
    Gone,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => f.write_str(why),
            Self::Late => f.write_str("the page did not answer in time"),
            Self::Gone => f.write_str("the browser is gone"),
        }
    }
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        fault.to_string()
    }
}

type Answer = Result<Value, Fault>;

/// Who waits for which answer, and the number of the last request.
#[derive(Default)]
struct Waits {
    last: u64,
    all: HashMap<u64, SyncSender<Answer>>,
}

#[derive(Clone)]
pub struct Cdp(Arc<Inner>);

struct Inner {
    out: Mutex<PipeWriter>,
    /// `None` once the browser is gone.
    waits: Mutex<Option<Waits>>,
}

impl Cdp {
    /// `hears` is called on the thread that reads: it must not ask anything itself. `gone` comes
    /// once, after the last of them.
    pub fn start(
        out: PipeWriter,
        input: PipeReader,
        hears: impl Fn(Told) + Send + 'static,
        gone: impl FnOnce() + Send + 'static,
    ) -> Self {
        let inner = Arc::new(Inner {
            out: Mutex::new(out),
            waits: Mutex::new(Some(Waits::default())),
        });
        let reads = inner.clone();
        std::thread::spawn(broke::heard(move || {
            let mut input = BufReader::with_capacity(1 << 16, input);
            let mut message = Vec::new();
            while matches!(input.read_until(0, &mut message), Ok(1..)) {
                message.pop();
                let read = serde_json::from_slice::<Value>(&message);
                message.clear();
                let Ok(mut read) = read else { continue };
                if let Some(id) = read["id"].as_u64() {
                    let answer = match read["error"]["message"].as_str() {
                        Some(why) => Err(Fault::Refused(why.into())),
                        None => Ok(read["result"].take()),
                    };
                    let mut waits = reads.waits.lock().expect("no holder panics");
                    let waits = waits.as_mut().and_then(|waits| waits.all.remove(&id));
                    if let Some(waits) = waits {
                        // It may have waited long enough.
                        let _ = waits.try_send(answer);
                    }
                } else if let Some(method) = read["method"].as_str() {
                    hears(Told {
                        session: read["sessionId"].as_str().unwrap_or_default().into(),
                        method: method.into(),
                        params: read["params"].take(),
                    });
                }
            }
            // Dropping them tells those who wait.
            reads.waits.lock().expect("no holder panics").take();
            gone();
        }));
        Self(inner)
    }

    /// Asks a session, the browser itself with an empty name, and waits for the answer.
    pub fn ask(&self, session: &str, method: &str, params: Value, within: Duration) -> Answer {
        self.ask_each(session, method, [params], within).remove(0)
    }

    /// The same question of many things, which takes little longer than one: none waits for the
    /// answer to the one before it. All together may take `within`.
    pub fn ask_each(
        &self,
        session: &str,
        method: &str,
        each: impl IntoIterator<Item = Value>,
        within: Duration,
    ) -> Vec<Answer> {
        let asked = each.into_iter().map(|params| {
            let (told, answer) = sync_channel(1);
            self.send(session, method, params, Some(told))?;
            Ok(answer)
        });
        let asked: Vec<Result<_, Fault>> = asked.collect();
        let end = Instant::now() + within;
        let answers = asked.into_iter().map(|answer| {
            match answer?.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(answer) => answer,
                Err(RecvTimeoutError::Timeout) => Err(Fault::Late),
                Err(RecvTimeoutError::Disconnected) => Err(Fault::Gone),
            }
        });
        answers.collect()
    }

    /// Asks without waiting; what comes of it is not heard.
    pub fn tell(&self, session: &str, method: &str, params: Value) {
        // Once the browser is gone there is nobody to tell.
        let _ = self.send(session, method, params, None);
    }

    fn send(
        &self,
        session: &str,
        method: &str,
        params: Value,
        waits: Option<SyncSender<Answer>>,
    ) -> Result<(), Fault> {
        let mut message = json!({"method": method, "params": params});
        if !session.is_empty() {
            message["sessionId"] = session.into();
        }
        let id = {
            let mut all = self.0.waits.lock().expect("no holder panics");
            let all = all.as_mut().ok_or(Fault::Gone)?;
            all.last += 1;
            if let Some(waits) = waits {
                all.all.insert(all.last, waits);
            }
            all.last
        };
        message["id"] = id.into();
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        let mut out = self.0.out.lock().expect("no holder panics");
        out.write_all(&bytes).map_err(|_| Fault::Gone)
    }
}
