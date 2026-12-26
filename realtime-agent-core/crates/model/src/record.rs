//! Our transport around rig's: it sees the request rig hands to the HTTP client and every body
//! chunk the client hands back, and notes when. rig takes any transport through `connect`.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Instant;

use bytes::Bytes;
use futures_core::Stream;
use http::{HeaderMap, HeaderName, HeaderValue, Request, Response};
use rig_core::http_client::{self, BoxedStream, HttpClientExt, RequestBody};
use rig_core::wasm_compat::WasmCompatSend;
use rig_reqwest::reqwest;

/// One HTTP exchange as the transport saw it.
#[derive(Clone, Default)]
pub(crate) struct Tape {
    pub method: String,
    pub uri: String,
    pub request_headers: Vec<(String, String)>,
    /// The body bytes rig produced.
    pub request_body: Bytes,
    /// When the response's status and headers arrived.
    pub head: Option<Instant>,
    pub status: Option<u16>,
    pub response_headers: Vec<(String, String)>,
    /// Every body chunk, with when it arrived.
    pub chunks: Vec<(Instant, Bytes)>,
    /// When the body ended cleanly.
    pub end: Option<Instant>,
    pub error: Option<(Instant, String)>,
    /// The error is that no connection could be made.
    pub unreached: bool,
    /// When the body was dropped before its end: a cancel.
    pub dropped: Option<Instant>,
    /// How many connections the client had opened when the request was handed to it, and when
    /// its response's head came: more by then, and the request waited for a new one.
    pub connections: Option<(u64, u64)>,
}

impl Tape {
    pub fn response_bytes(&self) -> Vec<u8> {
        self.chunks
            .iter()
            .flat_map(|(_, chunk)| chunk.iter().copied())
            .collect()
    }

    pub fn response_headers(&self) -> HeaderMap {
        let headers = self.response_headers.iter();
        headers
            .filter_map(|(name, value)| {
                Some((
                    HeaderName::try_from(name).ok()?,
                    HeaderValue::try_from(value).ok()?,
                ))
            })
            .collect()
    }
}

/// A transport that records the one exchange it carries.
#[derive(Clone)]
pub(crate) struct Recording<T> {
    inner: T,
    tape: Arc<Mutex<Tape>>,
    /// The client's count of the connections it opened, when it keeps one.
    connections: Option<Arc<AtomicU64>>,
}

impl<T> Recording<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            tape: Arc::default(),
            connections: None,
        }
    }

    /// Notes how many connections `connections` counts before the request and at its answer.
    pub fn counting(inner: T, connections: Arc<AtomicU64>) -> Self {
        Self {
            connections: Some(connections),
            ..Self::new(inner)
        }
    }

    pub fn tape(&self) -> Arc<Mutex<Tape>> {
        self.tape.clone()
    }
}

pub(crate) fn pairs(headers: &http::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

fn locked(tape: &Mutex<Tape>) -> std::sync::MutexGuard<'_, Tape> {
    tape.lock().expect("no code panics while holding the tape")
}

impl<T> HttpClientExt for Recording<T>
where
    T: HttpClientExt + Clone + 'static,
{
    fn send(
        &self,
        req: Request<RequestBody>,
    ) -> impl Future<Output = http_client::Result<Response<BoxedStream>>> + WasmCompatSend + 'static
    {
        let inner = self.inner.clone();
        let tape = self.tape.clone();
        let connections = self.connections.clone();
        let count = move || {
            connections
                .as_ref()
                .map(|count| count.load(Ordering::Relaxed))
        };
        async move {
            let before = count();
            {
                let mut tape = locked(&tape);
                tape.method = req.method().to_string();
                tape.uri = req.uri().to_string();
                tape.request_headers = pairs(req.headers());
                tape.request_body = match req.body() {
                    RequestBody::Bytes(bytes) => bytes.clone(),
                    RequestBody::Multipart(_) => Bytes::new(),
                };
            }
            match inner.send(req).await {
                Ok(response) => {
                    let (parts, body) = response.into_parts();
                    {
                        let mut tape = locked(&tape);
                        tape.head = Some(Instant::now());
                        tape.connections = before.zip(count());
                        tape.status = Some(parts.status.as_u16());
                        tape.response_headers = pairs(&parts.headers);
                    }
                    let body: BoxedStream = Box::pin(Tap {
                        inner: body,
                        tape,
                        over: false,
                    });
                    Ok(Response::from_parts(parts, body))
                }
                Err(error) => {
                    let mut tape = locked(&tape);
                    tape.error = Some((Instant::now(), error.to_string()));
                    tape.unreached = unreached(&error);
                    Err(error)
                }
            }
        }
    }
}

/// Whether a request failed because no connection could be made: there is no network, the
/// server's name is not known, nothing listens at its address. One that was made and broke, or
/// took too long, may do better the next time. `error` came before any response.
pub(crate) fn unreached(error: &(dyn std::error::Error + 'static)) -> bool {
    let chain = || std::iter::successors(Some(error), |error| error.source());
    // reqwest says itself whether it was connecting; a WebSocket's error is one of its opening.
    let connecting = chain()
        .find_map(|error| error.downcast_ref::<reqwest::Error>())
        .is_none_or(reqwest::Error::is_connect);
    let mut input = chain()
        .filter_map(|error| error.downcast_ref::<io::Error>())
        .map(io::Error::kind)
        .peekable();
    connecting
        && input.peek().is_some()
        && !input.any(|kind| {
            matches!(
                kind,
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::TimedOut
            )
        })
}

/// The response body, each chunk noted as it passes.
struct Tap {
    inner: BoxedStream,
    tape: Arc<Mutex<Tape>>,
    over: bool,
}

impl Stream for Tap {
    type Item = http_client::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let item = ready!(this.inner.as_mut().poll_next(cx));
        let at = Instant::now();
        let mut tape = locked(&this.tape);
        match &item {
            // `Bytes::clone` shares the buffer: no copy on the path to the caller.
            Some(Ok(chunk)) => tape.chunks.push((at, chunk.clone())),
            Some(Err(error)) => {
                tape.error = Some((at, error.to_string()));
                this.over = true;
            }
            None => {
                tape.end = Some(at);
                this.over = true;
            }
        }
        Poll::Ready(item)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        if !self.over {
            locked(&self.tape).dropped = Some(Instant::now());
        }
    }
}
