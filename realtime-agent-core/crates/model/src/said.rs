//! What a provider's error response says besides its status, read in one place for every
//! transport: how long to wait before asking again, and its own message. And a failure in words
//! for the user.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::{HeaderMap, StatusCode};
use ra_words::{Wording, say};
use rig_core::{ErrorKind as RigKind, ErrorReport, ProviderResponseError};
use serde_json::Value;

use crate::{Error, ErrorKind, archive, wants_money};

/// A provider's message in the words for the user is cut to so many characters.
const SHOWN: usize = 200;

/// The wait and the message of a response whose status is an error's; `HTTP 502` in place of a
/// message it does not have, or has in no form known here.
pub(crate) fn response(
    key: &str,
    status: StatusCode,
    headers: HeaderMap,
    body: &str,
) -> (Option<Duration>, String) {
    let message = match message(body) {
        // It can repeat what the provider was sent.
        Some(message) => archive::without(key, &message),
        None => format!("HTTP {}", status.as_u16()),
    };
    (wait(status, headers, body), message)
}

/// How long to wait: rig reads `Retry-After`, seconds or a date, Google's `retryDelay` and the
/// "try again in 6m0s" of OpenAI's messages.
fn wait(status: StatusCode, headers: HeaderMap, body: &str) -> Option<Duration> {
    if wants_money(body) {
        return None;
    }
    let now = SystemTime::now();
    let mut report = ErrorReport::new(RigKind::ProviderResponse, "");
    report.provider_response =
        Some(ProviderResponseError::new(status, body).with_headers(Some(headers)));
    plan_reset(body, now)
        .or_else(|| report.retry_after(now))
        // The number is the server's, and one too large for a clock must not end the session.
        .map(|wait| wait.min(Duration::from_secs(365 * 24 * 3600)))
}

/// When the limit of a ChatGPT plan that is used up is there again, which rig does not read:
/// after `resets_in_seconds`, or at `resets_at`, in seconds since 1970.
fn plan_reset(body: &str, now: SystemTime) -> Option<Duration> {
    let body: Value = serde_json::from_str(body).ok()?;
    let error = &body["error"];
    if error["type"] != "usage_limit_reached" {
        return None;
    }
    if let Some(seconds) = error["resets_in_seconds"].as_u64() {
        return Some(Duration::from_secs(seconds));
    }
    let at = Duration::from_secs(error["resets_at"].as_u64()?);
    at.checked_sub(now.duration_since(UNIX_EPOCH).ok()?)
}

/// The provider's message in an error's JSON: in `error.message`, or `error` itself (Ollama), with
/// an array around it (a stream of Google's), or in the response that failed (OpenAI's
/// `response.failed`). Where a server in between quotes the error of the one behind it, that one's.
pub(crate) fn message(json: &str) -> Option<String> {
    let json: Value = serde_json::from_str(json).ok()?;
    let body = json.get(0).unwrap_or(&json);
    let error = body.get("error").or(body.pointer("/response/error"))?;
    let message = error.get("message").unwrap_or(error).as_str()?;
    let message = quoted(message).unwrap_or_else(|| message.to_string());
    (!message.trim().is_empty()).then_some(message)
}

/// The message in the JSON that a text ends with, as rig quotes the event that broke a stream off.
pub(crate) fn quoted(text: &str) -> Option<String> {
    message(&text[text.find(['{', '['])?..])
}

impl Error {
    /// What went wrong, for the user: the kind of failure, a long wait the provider names, and
    /// its own message, never the JSON it came in, which is in [`Error::detail`]. A failure
    /// without a response is told in the words it was given here.
    pub fn words(&self) -> Wording {
        match (&self.message, self.own_words()) {
            (None, Some(own)) => line(own),
            _ => self.words_with_kind("request"),
        }
    }

    /// As [`Error::words`], with the kind in any case; the provider was asked for `asked`, a
    /// request or a session.
    pub fn words_with_kind(&self, asked: &str) -> Wording {
        let mut words = match self.kind {
            ErrorKind::Unreachable => say!("model.unreachable"),
            ErrorKind::Network => say!("model.broke_off"),
            ErrorKind::Timeout => say!("model.too_late"),
            // What a provider says of a key it does not know ("User not found") names no key.
            ErrorKind::Refused if self.status == Some(401) => say!("model.key_refused"),
            ErrorKind::Refused if asked == "session" => say!("model.session_refused"),
            ErrorKind::Refused => say!("model.request_refused"),
            ErrorKind::SignedOut => return self.detail.clone(),
            ErrorKind::RateLimited if self.long_wait().is_some() => say!("model.used_up"),
            ErrorKind::RateLimited => say!("model.too_fast"),
            ErrorKind::Server => say!("model.server_failed"),
            ErrorKind::Protocol => say!("model.unreadable"),
        };
        if let Some(wait) = self.long_wait() {
            words = say!("model.come_back", what = words, time = stretch(wait));
        }
        if let Some(why) = self.message.as_ref().or(self.own_words()) {
            words = say!("text.in_brackets", what = words, more = line(why));
        }
        words
    }

    /// The detail, unless it quotes what came.
    fn own_words(&self) -> Option<&Wording> {
        (!self.detail.contains('{')).then_some(&self.detail)
    }
}

/// `said` on one line, of a sensible length, to go on after. What is cut is left as it is in
/// English.
fn line(said: &Wording) -> Wording {
    let text = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_end_matches('.');
    if text == said.as_str() && text.chars().count() <= SHOWN {
        return said.clone();
    }
    match text.chars().count() > SHOWN {
        true => (text
            .chars()
            .take(SHOWN - 1)
            .chain(['…'])
            .collect::<String>())
        .into(),
        false => text.into(),
    }
}

/// A long wait to the minute, `2 h 55 min`, and from two days on to the hour.
fn stretch(wait: Duration) -> Wording {
    let minutes = (wait.as_secs() + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => say!("time.min", minutes = minutes),
        (hours, 0) => say!("time.h", hours = hours),
        (hours @ ..48, minutes) => say!("time.h_min", hours = hours, minutes = minutes),
        (hours, _) => say!("time.days_h", days = hours / 24, hours = hours % 24),
    }
}
