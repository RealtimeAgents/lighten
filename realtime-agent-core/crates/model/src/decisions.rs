//! Asking a decision model: one HTTP request with the evidence and typed questions, one JSON
//! reply with a probability for each answer. Nothing streams: no server offers it.
//!
//! Its servers speak one idea in three forms ([`Form`]); what their documentation says of each,
//! with prices and limits, is in `docs/extend/decisions.md`. rig-core 0.48.0-rc.2 has a client for
//! OpenAI's, but not as the API is documented now (its score levels and probabilities have other
//! names) and without pictures in it, so the bodies are made here, on the same transport.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use futures_util::StreamExt;
use http::header::{AUTHORIZATION, CONTENT_TYPE};
use rig_core::http_client::{HttpClientExt, RequestBody};
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::ask::{Answer, Answering, Kind, Question, Questions, Told};
use crate::client::{ArchiveAtEnd, Clock, Shared, failure, locked, merge, priced, refused};
use crate::config::{ModelConfig, Observation, Provider};
use crate::record::Recording;
use crate::said;
use crate::{Event, Part, Stop, Usage};

/// How a server of decision models writes a request and its reply.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Form {
    /// OpenAI's: a conversation, and the questions and answers as lists.
    Openai,
    /// OpenRouter's: a state, with the pictures in it, and the questions and answers by name.
    Openrouter,
    /// TypeSafe's System One: OpenRouter's but for its path and the pictures, which Ollama takes
    /// beside the state as plain base64.
    SystemOne,
}

impl Form {
    /// The form a provider's models are asked in; none for one whose models answer in words.
    pub fn of(provider: Provider) -> Option<Self> {
        match provider {
            Provider::OpenaiDecisions => Some(Self::Openai),
            Provider::OpenrouterDecisions => Some(Self::Openrouter),
            Provider::Systemone => Some(Self::SystemOne),
            _ => None,
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Openai | Self::Openrouter => "decisions",
            Self::SystemOne => "systemone",
        }
    }

    fn body(self, config: &ModelConfig, evidence: &[Part], questions: &[Question]) -> Value {
        let mut body = match self {
            Self::Openai => {
                let content: Vec<Value> = evidence
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => json!({"type": "input_text", "text": text}),
                        Part::Jpeg(jpeg) => {
                            json!({"type": "input_image", "image_url": data_url(jpeg)})
                        }
                    })
                    .collect();
                let questions: Vec<Value> = questions.iter().map(listed).collect();
                json!({
                    "input": [{"role": "user", "content": content}],
                    "questions": questions,
                })
            }
            Self::Openrouter | Self::SystemOne => {
                let questions: Map<String, Value> = questions
                    .iter()
                    .map(|question| (question.name.clone(), named(question)))
                    .collect();
                let mut body = json!({"questions": questions});
                let mut texts = Vec::new();
                let mut pictures = Vec::new();
                for part in evidence {
                    match part {
                        Part::Text(text) => texts.push(text.as_str()),
                        Part::Jpeg(jpeg) => pictures.push(jpeg),
                    }
                }
                if self == Self::Openrouter && !pictures.is_empty() {
                    body["state"] = evidence
                        .iter()
                        .map(|part| match part {
                            Part::Text(text) => json!(text),
                            Part::Jpeg(jpeg) => {
                                json!({"type": "image_url", "image_url": {"url": data_url(jpeg)}})
                            }
                        })
                        .collect();
                } else {
                    body["state"] = json!(texts.join("\n"));
                    if !pictures.is_empty() {
                        body["images"] =
                            pictures.iter().map(|jpeg| STANDARD.encode(jpeg)).collect();
                    }
                }
                body
            }
        };
        body["model"] = json!(config.model);
        if let Some(extra) = &config.extra {
            merge(&mut body, extra.clone());
        }
        body
    }

    /// The answer to each question; the error is what of the reply could not be read.
    fn answers(self, reply: &Value, questions: &[Question]) -> Result<Vec<Answer>, String> {
        let given = &reply["answers"];
        if !given.is_array() && !given.is_object() {
            return Err(reply.to_string());
        }
        questions
            .iter()
            .map(|question| {
                let given = match given.as_array() {
                    Some(list) => list.iter().find(|answer| answer["name"] == question.name),
                    None => given.get(&question.name),
                };
                match given {
                    None => Ok(Answer::Missing),
                    Some(given) => answer(question, given).ok_or_else(|| given.to_string()),
                }
            })
            .collect()
    }
}

fn data_url(jpeg: &Bytes) -> String {
    format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg))
}

/// A question as OpenAI's list has it.
fn listed(question: &Question) -> Value {
    let mut listed = json!({"name": question.name, "instructions": question.text});
    match &question.kind {
        Kind::Predicate => listed["type"] = json!("predicate"),
        Kind::Choice(choices) => {
            listed["type"] = json!("choice");
            listed["choices"] = choices
                .iter()
                .map(|(value, meaning)| json!({"value": value, "description": meaning}))
                .collect();
        }
        Kind::Score(levels) => {
            listed["type"] = json!("score");
            listed["levels"] = levels.iter().map(|level| json!({"label": level})).collect();
        }
    }
    listed
}

/// A question as the two other forms have it under its name.
fn named(question: &Question) -> Value {
    match &question.kind {
        Kind::Predicate => json!({"type": "noul", "instructions": question.text}),
        Kind::Choice(choices) => {
            let criteria: Map<String, Value> = choices
                .iter()
                .map(|(value, meaning)| (value.clone(), json!(meaning)))
                .collect();
            json!({"type": "choice", "instructions": question.text, "criteria": criteria})
        }
        Kind::Score(levels) => {
            json!({"type": "score", "instructions": question.text, "criteria": levels})
        }
    }
}

/// `given` as the answer to `question`; none when it is no answer of its kind.
fn answer(question: &Question, given: &Value) -> Option<Answer> {
    if given["type"] == "refusal" {
        return Some(Answer::Refused);
    }
    let confidence = given["confidence"].as_f64();
    // OpenAI lists the probabilities, each with the value it is of; the others have them by it.
    let share = |of: &str| match &given["probabilities"] {
        Value::Array(list) => list
            .iter()
            .find(|share| match &share["value"] {
                Value::String(value) => value == of,
                level => level.as_u64().is_some_and(|level| level.to_string() == of),
            })
            .and_then(|share| share["probability"].as_f64()),
        by_name => by_name.get(of)?.as_f64(),
    };
    Some(match &question.kind {
        Kind::Predicate => {
            let probability = given.get("probability").or_else(|| given.get("noul"))?;
            Answer::Likely(probability.as_f64()?)
        }
        Kind::Choice(choices) => Answer::Choice {
            choice: given["choice"].as_str()?.to_string(),
            probabilities: choices
                .iter()
                .filter_map(|(value, _)| Some((value.clone(), share(value)?)))
                .collect(),
            confidence,
        },
        Kind::Score(levels) => Answer::Score {
            score: given["score"].as_f64()?,
            probabilities: (0..levels.len())
                .filter_map(|level| share(&level.to_string()))
                .collect(),
            confidence,
        },
    })
}

/// What a server says went wrong: its message, or anything else as it is.
fn told(body: &[u8]) -> String {
    let body = String::from_utf8_lossy(body);
    said::message(&body).unwrap_or_else(|| body.into_owned())
}

pub(crate) fn ask(shared: Arc<Shared>, form: Form, asked: Questions) -> Answering {
    Box::pin(async_stream::stream! {
        let Questions { mut evidence, questions, .. } = asked;
        let config = &shared.config;
        if config.observation == Some(Observation::A11yTree) {
            evidence.retain(|part| !matches!(part, Part::Jpeg(_)));
        }
        let clock = Clock::start(config.limits);
        let key = shared.key();
        let url = format!("{}/{}", config.base_url.trim_end_matches('/'), form.path());
        let mut request = http::Request::post(url).header(CONTENT_TYPE, "application/json");
        if !key.is_empty() {
            request = request.header(AUTHORIZATION, format!("Bearer {key}"));
        }
        let body = form.body(config, &evidence, &questions).to_string();
        let request = match request.body(RequestBody::Bytes(body.into())) {
            Ok(request) => request,
            Err(error) => {
                yield Err(refused(format!("the request could not be made: {error}")));
                return;
            }
        };
        let recording = Recording::counting(shared.http.clone(), shared.connections.clone());
        let tape = recording.tape();
        let sent = Instant::now();
        let _archive = ArchiveAtEnd {
            shared: shared.clone(),
            key: key.clone(),
            tape: tape.clone(),
            sent: sent.into_std(),
            number: shared.calls.fetch_add(1, Ordering::Relaxed),
        };
        yield Ok(Told::Event(Event::Sent { at: sent }));
        let mut chunks = Box::pin(async_stream::try_stream! {
            let mut body = recording.send(request).await?.into_body();
            while let Some(chunk) = body.next().await {
                yield chunk?;
            }
        });
        let mut body = Vec::new();
        loop {
            let chunk: Option<Result<Bytes, rig_core::http_client::Error>> =
                match clock.next(&mut chunks, body.is_empty()).await {
                    Ok(chunk) => chunk,
                    Err(late) => {
                        yield Err(late);
                        return;
                    }
                };
            match chunk {
                None => break,
                Some(Err(error)) => {
                    yield Err(failure(&locked(&tape), &key, error.to_string()));
                    return;
                }
                Some(Ok(chunk)) => {
                    if body.is_empty() {
                        yield Ok(Told::Event(Event::FirstByte { at: Instant::now() }));
                    }
                    body.extend_from_slice(&chunk);
                }
            }
        }
        let tape = locked(&tape);
        if !tape.status.is_some_and(|status| (200..300).contains(&status)) {
            yield Err(failure(&tape, &key, told(&body)));
            return;
        }
        let read = match serde_json::from_slice::<Value>(&body) {
            Ok(reply) => form.answers(&reply, &questions).map(|answers| (reply, answers)),
            Err(_) => Err(String::from_utf8_lossy(&body).into_owned()),
        };
        let (reply, answers) = match read {
            Ok(read) => read,
            Err(what) => {
                let what = format!("the reply could not be read: {what}");
                yield Err(failure(&tape, &key, what));
                return;
            }
        };
        yield Ok(Told::Answers(answers));
        let used = &reply["usage"];
        let tokens = used["input_tokens"].as_u64().zip(used["output_tokens"].as_u64());
        let usage = tokens.map(|(input_tokens, output_tokens)| {
            let cached = used["input_tokens_details"]["cached_tokens"].as_u64();
            let cached_input_tokens = cached.unwrap_or(0);
            let cost_usd = used["cost"].as_f64().or_else(|| {
                let prices = config.prices?;
                Some(priced(prices, input_tokens, cached_input_tokens, output_tokens))
            });
            Usage { input_tokens, cached_input_tokens, output_tokens, cost_usd }
        });
        yield Ok(Told::Event(Event::End { at: Instant::now(), stop: Stop::Complete, usage }));
    })
}
