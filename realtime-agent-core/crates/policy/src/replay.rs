//! A run again from its records: an engine made with the same settings, given the same policies
//! and the same inputs at the same times, with the answers about pictures read back from the
//! records, must reach the same states and ask for the same things.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::host::TickHost;
use crate::js::QuickJs;
use crate::{Engine, Failure, Input, Policy, Settings};

/// What a replay found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replayed {
    pub steps: usize,
    pub installs: usize,
    /// Each step whose state or outputs differ from the records', in words.
    pub differences: Vec<String>,
}

/// Replays the policy records of a session, in their order: those with `"kind": "policy"`, or
/// the engine's own records as [`Engine::record`], [`Engine::install`] and
/// [`crate::Stepped::record`] made them. Other records are passed over. An error says why the
/// records cannot be replayed at all.
pub fn replay(records: &[Value]) -> Result<Replayed, String> {
    let mut engine: Option<Engine> = None;
    let mut replayed = Replayed {
        steps: 0,
        installs: 0,
        differences: Vec::new(),
    };
    for record in records
        .iter()
        .filter(|record| record.get("kind").is_none_or(|kind| kind == "policy"))
    {
        if let Some(engine) = &mut engine {
            for done in record["since"].as_array().into_iter().flatten() {
                if let Some(now_us) = done["hold"].as_u64() {
                    engine.hold(now_us);
                } else if let Some(now_us) = done["release"].as_u64() {
                    engine.release(now_us);
                } else if let Some(action_id) = done["not_sent"].as_str() {
                    engine.not_sent(action_id);
                }
            }
        }
        match record["event"].as_str() {
            Some("engine") => {
                let settings: Settings = serde_json::from_value(record["settings"].clone())
                    .map_err(|error| format!("the engine's settings: {error}"))?;
                let started_us = record["started_us"]
                    .as_u64()
                    .ok_or("the engine's record has no start")?;
                let generation = record["generation"]
                    .as_u64()
                    .ok_or("the engine's record has no generation")?;
                let mut made = Engine::make(settings, started_us, generation, true);
                if let Some(ledger) = record.get("ledger") {
                    let ledger = serde_json::from_value(ledger.clone())
                        .map_err(|error| format!("the engine's ledger: {error}"))?;
                    made.carry(ledger);
                }
                engine = Some(made);
            }
            Some("install") => {
                let engine = engine.as_mut().ok_or("an install before the engine")?;
                let source = record["source"]
                    .as_str()
                    .ok_or("an install without its policy")?
                    .to_string();
                let revision = record["revision"].as_u64().unwrap_or(0);
                let tools = record["tools"].as_str().unwrap_or_default().to_string();
                let limits = engine.settings.limits();
                let evaluator = QuickJs::<TickHost>::load(&tools, &source, limits)?;
                let policy = Policy {
                    evaluator: Box::new(evaluator),
                    tools,
                    source,
                    revision,
                };
                let now_us = record["now_us"].as_u64().unwrap_or(0);
                engine.load(policy, record["state"].clone(), now_us);
                replayed.installs += 1;
            }
            Some("step") => {
                let engine = engine.as_mut().ok_or("a step before the engine")?;
                let inputs = record["inputs"]
                    .as_array()
                    .ok_or("a step without its inputs")?
                    .iter()
                    .map(input)
                    .collect::<Result<Vec<_>, _>>()?;
                let tape: BTreeMap<String, Value> = record["tape"]
                    .as_object()
                    .map(|tape| tape.clone().into_iter().collect())
                    .unwrap_or_default();
                let failed = match record["tick"]["failed"].as_str() {
                    Some("timeout") => Some(Failure::Timeout),
                    Some("memory") => Some(Failure::Memory),
                    Some("stopped") => Some(Failure::Stopped(
                        record["tick"]["why"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    )),
                    _ => None,
                };
                let now_us = record["now_us"].as_u64().ok_or("a step without its time")?;
                let stepped = engine.step_taped(inputs, now_us, tape, failed);
                replayed.steps += 1;
                for part in ["state", "outputs"] {
                    if stepped.record[part] != record[part] {
                        replayed.differences.push(format!(
                            "step {} at {now_us}: the {part} was {} and is {}",
                            replayed.steps, record[part], stepped.record[part]
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(replayed)
}

pub(crate) fn input(value: &Value) -> Result<Input, String> {
    let read = |error: serde_json::Error| format!("an input of a step: {error}");
    let object = value.as_object().ok_or("an input that is not an object")?;
    let (kind, body) = object.iter().next().ok_or("an empty input")?;
    Ok(match kind.as_str() {
        "frame" => Input::Frame {
            frame: Box::new(serde_json::from_value(body.clone()).map_err(read)?),
            jpeg: bytes::Bytes::new(),
        },
        "receipt" => Input::Receipt(serde_json::from_value(body.clone()).map_err(read)?),
        "settled" => Input::Settled(serde_json::from_value(body.clone()).map_err(read)?),
        "ocr" => Input::Ocr(serde_json::from_value(body.clone()).map_err(read)?),
        "ocr_failed" => Input::OcrFailed(serde_json::from_value(body.clone()).map_err(read)?),
        other => return Err(format!("an input of a kind no step has: {other}")),
    })
}
