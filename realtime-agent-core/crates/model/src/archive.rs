//! What was sent and what came back, written to a file after a reply is over.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::time::Instant;

use serde::de::IgnoredAny;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::passwords::Passwords;
use crate::record::Tape;

/// Where calls are archived and how.
#[derive(Debug, Clone)]
pub struct Archive {
    pub dir: PathBuf,
    /// Keep the request's images as sent. Otherwise each is replaced by its hash and size.
    pub keep_images: bool,
    /// What is typed into password fields, which no file has.
    pub passwords: Passwords,
}

impl Archive {
    /// Writes a call that is over to the file `name`.
    pub(crate) fn keep(&self, name: &str, call: Value) {
        let path = self.dir.join(name);
        let written = std::fs::create_dir_all(&self.dir)
            .and_then(|()| self.passwords.keep(path.clone(), call));
        if let Err(error) = written {
            eprintln!("ra-model: could not write {}: {error}", path.display());
        }
    }
}

const SECRET_HEADERS: &[&str] = &["authorization", "x-api-key", "x-goog-api-key", "api-key"];

fn milliseconds(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1e3
}

fn headers(pairs: &[(String, String)]) -> Value {
    pairs
        .iter()
        .map(|(name, value)| {
            let shown = if SECRET_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
                "<hidden>"
            } else {
                value.as_str()
            };
            json!([name, shown])
        })
        .collect()
}

/// The number for a model's next call in this directory: one past the highest there, so that
/// a model made again does not write over an earlier one's calls.
pub(crate) fn next_number(archive: &Archive) -> u64 {
    let Ok(entries) = std::fs::read_dir(&archive.dir) else {
        return 0;
    };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            name.to_str()?.split('-').next()?.parse::<u64>().ok()
        })
        .max()
        .map_or(0, |highest| highest + 1)
}

/// The text with every occurrence of the key replaced.
pub(crate) fn without(key: &str, text: &str) -> String {
    if key.len() < 8 {
        return text.to_string();
    }
    text.replace(key, "<hidden>")
}

/// Replaces the key wherever a provider echoed it: in a response body, an error text.
pub(crate) fn hide(key: &str, value: &mut Value) {
    match value {
        Value::String(text) if key.len() >= 8 && text.contains(key) => *text = without(key, text),
        Value::Array(items) => items.iter_mut().for_each(|item| hide(key, item)),
        Value::Object(map) => map.values_mut().for_each(|item| hide(key, item)),
        _ => {}
    }
}

/// Hides in a reply what `places` finds in its text. A reply comes a few characters at a time, and
/// so does a password in it: what one place of its events says is read as a whole, from event to
/// event.
pub(crate) fn hide_in_pieces<'a>(
    chunks: &mut [Value],
    places: impl Fn(&str) -> Vec<(Range<usize>, &'a str)>,
) {
    // The events, one a line, or one a chunk where they came through a WebSocket, each with the
    // chunk it begins in.
    let mut events: Vec<(usize, String)> = Vec::new();
    let mut goes_on = false;
    for (number, chunk) in chunks.iter().enumerate() {
        let text = chunk["text"].as_str().unwrap_or_default();
        for line in text.split_inclusive('\n') {
            match events.last_mut().filter(|_| goes_on) {
                Some((_, event)) => event.push_str(line),
                None => events.push((number, line.to_string())),
            }
            goes_on = !line.ends_with('\n');
        }
        goes_on &= serde_json::from_str::<IgnoredAny>(text).is_err();
    }
    let mut read: Vec<Option<Value>> = (events.iter())
        .map(|(_, event)| serde_json::from_str(data(event)).ok())
        .collect();
    // What each place says, with the event of each piece and where in it the piece begins.
    let mut said: BTreeMap<String, (String, Vec<(usize, usize)>)> = BTreeMap::new();
    for (event, value) in read.iter().enumerate() {
        each_text(
            value.as_ref().unwrap_or(&Value::Null),
            String::new(),
            &mut |place, text| {
                let (whole, pieces) = said.entry(place).or_default();
                pieces.push((event, whole.len()));
                whole.push_str(text);
            },
        );
    }
    let mut changed = BTreeSet::new();
    for (place, (whole, pieces)) in &said {
        let hidden = places(whole);
        if hidden.is_empty() {
            continue;
        }
        let ends = pieces[1..]
            .iter()
            .map(|(_, from)| *from)
            .chain([whole.len()]);
        for (&(event, from), to) in pieces.iter().zip(ends) {
            let mut text = String::new();
            let mut at = from;
            for (hide, instead) in &hidden {
                if hide.end <= from || to <= hide.start {
                    continue;
                }
                text.push_str(&whole[at..hide.start.max(at)]);
                // Where it begins.
                if from <= hide.start {
                    text.push_str(instead);
                }
                at = hide.end.min(to);
                changed.insert(event);
            }
            text.push_str(&whole[at..to]);
            let value = read[event].as_mut().expect("it said something");
            *value.pointer_mut(place).expect("it was read there") = json!(text);
        }
    }
    if changed.is_empty() {
        return;
    }
    let mut texts = vec![String::new(); chunks.len()];
    for (number, ((chunk, event), value)) in events.iter().zip(&read).enumerate() {
        match value.as_ref().filter(|_| changed.contains(&number)) {
            Some(value) => texts[*chunk] += &event.replacen(data(event), &value.to_string(), 1),
            None => texts[*chunk] += event,
        }
    }
    for (chunk, text) in chunks.iter_mut().zip(texts) {
        if chunk["text"].is_string() {
            chunk["text"] = json!(text);
        }
    }
}

/// The JSON of an event's line.
fn data(event: &str) -> &str {
    event.strip_prefix("data:").unwrap_or(event).trim()
}

/// Hands `take` every string in `value` with its place, as [`Value::pointer`] takes it.
fn each_text(value: &Value, place: String, take: &mut impl FnMut(String, &str)) {
    match value {
        Value::String(text) => take(place, text),
        Value::Array(items) => {
            for (number, item) in items.iter().enumerate() {
                each_text(item, format!("{place}/{number}"), take);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let key = key.replace('~', "~0").replace('/', "~1");
                each_text(item, format!("{place}/{key}"), take);
            }
        }
        _ => {}
    }
}

/// Whether the text is a long run of base64: an image as Anthropic and Gemini requests carry it.
fn looks_like_base64(text: &str) -> bool {
    text.len() >= 1024
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'-' | b'_')
        })
}

/// Every image as its SHA-256 and length: a `data:image/…` string, or a long run of base64.
fn without_images(value: &mut Value) {
    match value {
        Value::String(text) if looks_like_base64(text) => {
            let digest = Sha256::digest(text.as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            *text = format!("base64;sha256-of-text={hex};characters={}", text.len());
        }
        Value::String(text) if text.starts_with("data:image/") => {
            let kind = text.split([';', ',']).next().unwrap_or("data:image");
            let digest = Sha256::digest(text.as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            *text = format!("{kind};sha256-of-data-url={hex};characters={}", text.len());
        }
        Value::Array(items) => items.iter_mut().for_each(without_images),
        Value::Object(map) => map.values_mut().for_each(without_images),
        _ => {}
    }
}

fn body(bytes: &[u8], keep_images: bool) -> Value {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(mut value) => {
            if !keep_images {
                without_images(&mut value);
            }
            json!({ "json": value })
        }
        Err(_) => json!({ "text": String::from_utf8_lossy(bytes) }),
    }
}

/// The exchange as one JSON document. Times are milliseconds after `sent`.
pub(crate) fn document(name: &str, sent: Instant, tape: &Tape, keep_images: bool) -> Value {
    let at = |instant: Instant| milliseconds(sent, instant);
    let chunks: Vec<Value> = tape
        .chunks
        .iter()
        .map(|(when, chunk)| match std::str::from_utf8(chunk) {
            Ok(text) => json!({ "ms": at(*when), "text": text }),
            Err(_) => json!({ "ms": at(*when), "bytes": chunk.to_vec() }),
        })
        .collect();
    json!({
        "model": name,
        "request": {
            "method": tape.method,
            "uri": tape.uri,
            "headers": headers(&tape.request_headers),
            "body": body(&tape.request_body, keep_images),
        },
        "response": {
            "status": tape.status,
            "headers": headers(&tape.response_headers),
            "head_ms": tape.head.map(at),
            "chunks": chunks,
            "end_ms": tape.end.map(at),
            "dropped_ms": tape.dropped.map(at),
            "error": tape.error.as_ref().map(|(when, text)| json!({ "ms": at(*when), "text": text })),
        },
        "connection": tape.connections.map(|(before, by_head)| json!({
            "opened_before": before,
            "opened_by_head": by_head,
            "new": by_head > before,
        })),
    })
}
