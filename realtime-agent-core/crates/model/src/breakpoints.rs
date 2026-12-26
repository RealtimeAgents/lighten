//! Marks in a request that say up to where the next one will repeat it: what a service that caches
//! prompts only up to a mark can serve from its cache.
//!
//! - Anthropic's models: `cache_control`, which OpenRouter passes on from a part of a system or
//!   user message (its prompt-caching guide).
//! - OpenAI's from GPT-5.6 on: `prompt_cache_breakpoint`. By themselves they cache up to the end
//!   of the newest message, and find again the system or developer messages a request begins
//!   with. The newest message of a request here holds the picture and the state of the moment, which no later
//!   request repeats: every request paid for a cache entry that nothing read
//!   (<https://developers.openai.com/api/docs/guides/prompt-caching>, "A shared prefix is not
//!   always a cached prefix"). With `prompt_cache_options` they cache at the marks alone.
//!
//! rig-core 0.48.0-rc.2 writes a request's `cache_points` on its Anthropic wire, and on its
//! Responses wire for OpenAI but not for a ChatGPT plan; its Chat Completions wire writes none. So
//! these marks are written into the body here, on its way to the transport that records it.

use bytes::Bytes;
use http::{Request, Response};
use rig_core::http_client::{self, BoxedStream, HttpClientExt, RequestBody};
use rig_core::wasm_compat::WasmCompatSend;
use serde_json::{Map, Value, json};

/// How many of the turns that are repeated OpenAI's models get a mark on, the newest ones: with
/// the instructions' that is four, the most entries a request can write. One would not do. A
/// request finds an entry only where it has a mark itself, and the newest repeated turn is new to
/// the cache; the entry the request before wrote ends at the one before it, or a turn earlier
/// when that request was given up.
const TURNS: usize = 3;

/// How a request says what to cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marks {
    /// Not at all: the body is sent as rig wrote it.
    None,
    /// `cache_control` in the Chat Completions form, for Anthropic's models.
    Anthropic,
    /// `prompt_cache_breakpoint` in the Chat Completions form.
    Chat,
    /// `prompt_cache_breakpoint` in the Responses form. `instructions` takes no mark, and from
    /// GPT-6.2 on is read after the conversation and never cached: the instructions go as the
    /// first message instead.
    Responses,
    /// The Responses form with the instructions as the first message and no mark: a service that
    /// refuses the marks may still find the instructions in its cache, where they end the
    /// developer messages a request begins with.
    Message,
}

impl Marks {
    /// What a request says instead once the service has refused one like this. OpenAI and
    /// OpenRouter document that they take its marks; that a ChatGPT plan's service or another
    /// that speaks the same forms does is not known before it has answered.
    pub(crate) fn refused(self) -> Option<Self> {
        match self {
            Marks::Responses => Some(Marks::Message),
            Marks::Message | Marks::Chat => Some(Marks::None),
            Marks::None | Marks::Anthropic => None,
        }
    }
}

/// A transport that marks a body, then hands it to the one it wraps.
#[derive(Clone)]
pub(crate) struct Breakpoints<T> {
    pub inner: T,
    pub marks: Marks,
}

impl<T> HttpClientExt for Breakpoints<T>
where
    T: HttpClientExt + Clone + 'static,
{
    fn send(
        &self,
        req: Request<RequestBody>,
    ) -> impl Future<Output = http_client::Result<Response<BoxedStream>>> + WasmCompatSend + 'static
    {
        let (parts, body) = req.into_parts();
        let body = match body {
            RequestBody::Bytes(bytes) if self.marks != Marks::None => {
                RequestBody::Bytes(marked(&bytes, self.marks))
            }
            as_it_is => as_it_is,
        };
        self.inner.send(Request::from_parts(parts, body))
    }
}

fn marked(bytes: &Bytes, marks: Marks) -> Bytes {
    let mut body: Map<String, Value> =
        serde_json::from_slice(bytes).expect("rig encodes a body as a JSON object");
    match marks {
        Marks::None => {}
        Marks::Anthropic => chat(&mut body, 1, "cache_control", json!({"type": "ephemeral"})),
        Marks::Chat => {
            chat(&mut body, TURNS, BREAKPOINT, explicit());
            body.insert(OPTIONS.into(), explicit());
        }
        Marks::Responses => {
            responses(&mut body, TURNS, true);
            body.insert(OPTIONS.into(), explicit());
        }
        Marks::Message => responses(&mut body, 0, false),
    }
    Bytes::from(serde_json::to_vec(&body).expect("plain JSON"))
}

/// OpenAI's mark, and the setting that nothing is cached but at a mark.
const BREAKPOINT: &str = "prompt_cache_breakpoint";
const OPTIONS: &str = "prompt_cache_options";

fn explicit() -> Value {
    json!({"mode": "explicit"})
}

/// Marks a Chat Completions body with `mark`, under `key`: the instructions, and the last `turns`
/// user turns before the newest. The newest turn changes with every request and is never marked;
/// the next request repeats everything before it.
fn chat(body: &mut Map<String, Value>, turns: usize, key: &str, mark: Value) {
    let messages = body["messages"]
        .as_array_mut()
        .expect("a Chat Completions body has its messages");
    // rig refuses a request with no message before it encodes one.
    let earlier = messages.len() - 1;
    let of = |role: &'static str| move |message: &&mut Value| message["role"] == role;
    let system = messages[..earlier].iter_mut().find(of("system"));
    if let Some(message) = system {
        put(message, key, &mark);
    }
    let user = messages[..earlier].iter_mut().rev().filter(of("user"));
    for message in user.take(turns) {
        put(message, key, &mark);
    }
}

/// `mark` on the last part of a message.
fn put(message: &mut Value, key: &str, mark: &Value) {
    let content = &mut message["content"];
    // rig writes a user message of text alone as a string; a mark needs the list of parts.
    if let Value::String(text) = content {
        *content = json!([{"type": "text", "text": text}]);
    }
    if let Some(part) = content.as_array_mut().and_then(|parts| parts.last_mut()) {
        part[key] = mark.clone();
    }
}

/// Makes the instructions of a Responses body its first message, word for word, and marks the
/// last `turns` user turns before the newest, and that message when it is to be `marked`.
fn responses(body: &mut Map<String, Value>, turns: usize, marked: bool) {
    let instructions = body.remove("instructions");
    let input = body["input"]
        .as_array_mut()
        .expect("a Responses body has its input");
    // rig writes every part of a turn as a message of its own, so the newest turn is several.
    // A turn that is repeated has its reply after it.
    let repeated = (1..input.len())
        .rev()
        .filter(|&at| input[at]["role"] == "assistant" && input[at - 1]["role"] == "user");
    for at in repeated.map(|at| at - 1).take(turns).collect::<Vec<_>>() {
        put(&mut input[at], BREAKPOINT, &explicit());
    }
    if let Some(text) = instructions {
        let mut first = json!({
            "type": "message",
            "role": "developer",
            "content": [{"type": "input_text", "text": text}],
        });
        if marked {
            put(&mut first, BREAKPOINT, &explicit());
        }
        input.insert(0, first);
    }
}
