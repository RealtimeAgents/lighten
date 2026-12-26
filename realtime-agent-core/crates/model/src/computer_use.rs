//! Gemini's computer-use model behind our command lines.
//!
//! The model gets Gemini's built-in computer-use tool for a desktop and acts by function calls
//! from a fixed set: Google's Gemini API guide "Computer use", desktop environment
//! (<https://ai.google.dev/gemini-api/docs/generate-content/computer-use>), and the API
//! reference's `Tool.computerUse` and `FunctionResponse.parts`. Each call becomes command lines,
//! sent as the reply's text the moment the call arrives. A later request
//! answers every call of the model's earlier turns with a function response: what became of the
//! call's lines, which the core reports as text, and the newest screenshot with the last one.
//!
//! Points: the model writes x and y on a 0 to 999 grid, 1000 to an axis (Google's guide:
//! pixel = x / 1000 * width). The lines keep its numbers, so its agent writes points on a scale
//! of 1000, as every `gemini-` model does when its configuration does not say.

use std::collections::VecDeque;
use std::sync::Mutex;

use rig_core::completion::{CompletionRequest, Message};
use rig_core::message::{
    AssistantContent, CallId, ImageMediaType, ToolCall, ToolName, ToolResult, ToolResultContent,
    UserContent,
};
use serde_json::{Map, Value, json};

use crate::{Error, ErrorKind, Part, Request, Role, Stop, Turn};

/// Added to the core's instructions, which describe commands written as text.
const NOTE: &str = "You act through the computer_use tool alone: call its functions and never \
                    write commands as text. Each call is carried out as the commands above, and \
                    the next turn tells you how each went. When the task is finished, reply with \
                    text alone, without a call, saying what was done.";

/// How many of its replies a model keeps to answer their calls: more than the core's history
/// holds by default (12), so that every turn it sends back is still known.
const KEPT: usize = 64;

/// macOS scrolls a line as 10 pixels (Quartz's pixels per line). Google gives a scroll's
/// distance as `magnitude_in_pixels`, 300 by default, and also as 0 to 999: either way 300 is
/// about a third of a screen, which 30 lines are.
const PIXELS_PER_LINE: f64 = 10.0;

/// The state of one model: the replies it wrote, to answer their calls later.
#[derive(Default)]
pub(crate) struct ComputerUse {
    written: Mutex<VecDeque<Written>>,
}

/// One reply: the model's turn as Gemini must see it again, and what each of its calls became.
struct Written {
    turn: Message,
    calls: Vec<Call>,
    /// The `done` line of a reply that held no call.
    done: Option<String>,
}

struct Call {
    id: CallId,
    name: ToolName,
    lines: Vec<String>,
    /// Why the call became no action, for its function response.
    refused: Option<String>,
    /// Its first line is a `confirm`: Gemini asked for the user's yes.
    confirm: bool,
}

/// A reply as it is read.
#[derive(Default)]
pub(crate) struct Reading {
    calls: Vec<Call>,
    text: String,
    done: Option<String>,
}

impl Reading {
    /// The lines of a part of the reply that is complete: a call's lines as soon as the call
    /// arrives, and none for text, which is kept in case the reply holds no call.
    pub(crate) fn part(&mut self, content: &AssistantContent) -> Option<String> {
        match content {
            AssistantContent::ToolCall(call) => {
                let call = translate(call);
                let lines = call.lines.iter().map(|line| format!("{line}\n")).collect();
                self.calls.push(call);
                Some(lines)
            }
            AssistantContent::Text(text) => {
                self.text.push_str(&text.text);
                None
            }
            _ => None,
        }
    }

    /// The last line, when the model ended a reply of text alone: that is how it says the task
    /// is finished.
    pub(crate) fn finish(&mut self, stop: Stop) -> Option<String> {
        let text = one_line(&self.text);
        if !self.calls.is_empty() || stop != Stop::Complete || text.is_empty() {
            return None;
        }
        let done = format!("done {text}");
        self.done = Some(done.clone());
        Some(format!("{done}\n"))
    }
}

impl ComputerUse {
    /// Keeps a reply that gave lines, with the model's turn (`None` when it wrote nothing).
    pub(crate) fn remember(&self, reading: Reading, turn: Option<Message>) {
        let Some(turn) = turn else { return };
        let written = Written {
            turn,
            calls: reading.calls,
            done: reading.done,
        };
        if written.lines().next().is_none() {
            return;
        }
        let mut kept = self.lock();
        kept.push_back(written);
        while kept.len() > KEPT {
            kept.pop_front();
        }
    }

    /// The request for Gemini: each turn the model wrote goes back as it wrote it, and the user
    /// turn after it begins with the answers to its calls.
    pub(crate) fn request(
        &self,
        request: &Request,
        extra: Option<Value>,
    ) -> Result<CompletionRequest, Error> {
        let kept = self.lock();
        // The core's history is some of the model's replies, in order, each read to its end or
        // cut short: found from the newest back, each one earlier than the last.
        let mut found = vec![None; request.turns.len()];
        let mut before = kept.len();
        for (k, turn) in request.turns.iter().enumerate().rev() {
            if turn.role != Role::Assistant {
                continue;
            }
            let text = text_of(turn);
            if let Some(j) = kept.range(..before).rposition(|reply| reply.wrote(&text)) {
                found[k] = Some(j);
                before = j;
            }
        }
        let mut messages = Vec::with_capacity(request.turns.len());
        let mut answering: Option<&Written> = None;
        for (turn, found) in request.turns.iter().zip(found) {
            match (turn.role, found) {
                (Role::Assistant, Some(j)) => {
                    messages.push(kept[j].turn.clone());
                    answering = Some(&kept[j]);
                }
                (Role::Assistant, None) => {
                    messages.push(Message::assistant(text_of(turn)));
                    answering = None;
                }
                (Role::User, _) => messages.push(user(turn, answering.take())),
            }
        }
        let last = messages
            .pop()
            .ok_or_else(|| Error::new(ErrorKind::Refused, "a request needs at least one turn"))?;
        // The configuration's `extra` goes over the tool: its own `tools` replace it.
        let mut params = json!({
            "tools": [{"computerUse": {"environment": "ENVIRONMENT_DESKTOP"}}],
        });
        if let (Some(params), Some(Value::Object(extra))) = (params.as_object_mut(), extra) {
            params.extend(extra);
        }
        Ok(CompletionRequest::new(last)
            .messages(messages)
            .preamble(format!("{}\n\n{NOTE}", request.system))
            .max_tokens(u64::from(request.max_output_tokens))
            .additional_params(Some(params)))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Written>> {
        self.written
            .lock()
            .expect("no code panics while holding the replies")
    }
}

impl Written {
    fn lines(&self) -> impl Iterator<Item = &str> {
        self.calls
            .iter()
            .flat_map(|call| call.lines.iter())
            .chain(&self.done)
            .map(String::as_str)
    }

    /// Whether the assistant turn `text` is this reply, as far as the core read it.
    fn wrote(&self, text: &str) -> bool {
        let mut lines = self.lines();
        text.lines().all(|line| lines.next() == Some(line))
    }
}

/// A user turn; after a turn of the model, it starts with the answers to that turn's calls, and the
/// screenshot is in the last of them. Older pictures stand before the screenshot.
fn user(turn: &Turn, answering: Option<&Written>) -> Message {
    let text = text_of(turn);
    let mut rest: Vec<&Part> = turn.parts.iter().collect();
    let newest = rest.iter().rposition(|part| matches!(part, Part::Jpeg(_)));
    let mut content = Vec::new();
    if let Some(written) = answering {
        // The core reports each line it read as `  LINE -> OUTCOME`, in order.
        let mut report = text.as_str();
        let count = written.calls.len();
        for (i, call) in written.calls.iter().enumerate() {
            let outcomes: Vec<(&str, Option<&str>)> = call
                .lines
                .iter()
                .map(|line| {
                    let start = format!("  {line} -> ");
                    let outcome = report.find(&start).map(|at| {
                        let rest = &report[at + start.len()..];
                        let outcome = rest.lines().next().unwrap_or_default();
                        report = &rest[outcome.len()..];
                        outcome
                    });
                    (line.as_str(), outcome)
                })
                .collect();
            let mut result = call.result(&outcomes);
            if i + 1 == count
                && let Some(at) = newest
                && let Part::Jpeg(jpeg) = rest.remove(at)
            {
                result.content.push(ToolResultContent::image_raw(
                    jpeg.to_vec(),
                    Some(ImageMediaType::JPEG),
                    None,
                ));
            }
            content.push(UserContent::ToolResult(result));
        }
    }
    content.extend(rest.into_iter().map(|part| match part {
        Part::Text(text) => UserContent::text(text),
        Part::Jpeg(jpeg) => UserContent::image_raw(jpeg.to_vec(), Some(ImageMediaType::JPEG), None),
    }));
    Message::User { content }
}

/// How the core's words for an action that did not run, or not to its end, begin (ra-core,
/// prompt.rs, `outcome`). Of one that ran it says what is different on the screen.
const NOT_RUN: [&str; 6] = [
    "not run",
    "not carried out",
    "no result yet",
    "waiting its turn",
    "failed",
    "stopped",
];

impl Call {
    /// The function response, from what became of each of the call's lines: a line the core did
    /// not report was not run.
    fn result(&self, outcomes: &[(&str, Option<&str>)]) -> ToolResult {
        let (content, is_error) = match &self.refused {
            Some(why) => (ToolResultContent::text(why), true),
            None => {
                let outcome: Vec<String> = outcomes
                    .iter()
                    .map(|(line, outcome)| format!("{line} -> {}", outcome.unwrap_or("not run")))
                    .collect();
                let mut value = json!({"outcome": outcome.join("\n")});
                // The user's yes went to the line after the `confirm`, and counts once its action
                // ran. Google's sample puts the acknowledgement in the action's result.
                let ran = outcomes
                    .get(1)
                    .and_then(|(_, outcome)| *outcome)
                    .is_some_and(|outcome| !NOT_RUN.iter().any(|words| outcome.starts_with(words)));
                if self.confirm && ran {
                    value["safety_acknowledgement"] = json!(true);
                }
                (ToolResultContent::json(value), false)
            }
        };
        ToolResult {
            call: self.id.clone(),
            name: self.name.clone(),
            content: vec![content],
            is_error,
        }
    }
}

/// A call and its lines. One that cannot be done becomes a line that tells the user, so that the
/// core keeps the reply and the call is answered with why.
fn translate(call: &ToolCall) -> Call {
    let name = call.function.name.as_str();
    let args = &call.function.arguments;
    let (lines, refused, confirm) = match lines(name, args) {
        Ok(mut lines) => {
            let asked = args
                .get("safety_decision")
                .filter(|decision| decision["decision"] == "require_confirmation");
            if let Some(decision) = asked {
                let explanation = one_line(decision["explanation"].as_str().unwrap_or_default());
                let question = if explanation.is_empty() {
                    format!("Allow {name}?")
                } else {
                    explanation
                };
                lines.insert(0, format!("confirm {question}"));
            }
            (lines, None, asked.is_some())
        }
        Err(why) => (vec![format!("say Not done: {why}.")], Some(why), false),
    };
    Call {
        id: call.id.clone(),
        name: call.function.name.clone(),
        lines,
        refused,
        confirm,
    }
}

/// The lines of one call of Google's desktop set, or why there are none.
fn lines(name: &str, args: &Map<String, Value>) -> Result<Vec<String>, String> {
    let number = |key: &str| {
        args.get(key)
            .filter(|value| value.is_number())
            .map(Value::to_string)
            .ok_or_else(|| format!("{name} came without a number for {key}"))
    };
    // A number Google gives a default for.
    let amount = |key: &str, default: f64| match args.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .ok_or_else(|| format!("{name} came without a number for {key}")),
    };
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{name} came without the text of {key}"))
    };
    let point = |x: &str, y: &str| Ok::<_, String>(format!("{} {}", number(x)?, number(y)?));
    let at = |verb: &str| Ok(vec![format!("{verb} {}", point("x", "y")?)]);
    match name {
        "click" => at("click"),
        "double_click" => at("double"),
        "triple_click" => at("triple"),
        "middle_click" => at("middle"),
        "right_click" => at("right"),
        "mouse_down" => at("mousedown"),
        "mouse_up" => at("mouseup"),
        "move" => at("move"),
        "drag_and_drop" => Ok(vec![format!(
            "drag {} {}",
            point("start_x", "start_y")?,
            point("end_x", "end_y")?
        )]),
        "type" => {
            let mut lines = Vec::new();
            // Google's sample clicks at the point a `type` names before it types. It also selects
            // all and deletes first, which on a desktop would empty a whole document: not done.
            if args.contains_key("x") || args.contains_key("y") {
                lines.push(format!("click {}", point("x", "y")?));
            }
            let typed = text("text")?;
            if !typed.is_empty() {
                lines.push(format!("type {}", escaped(typed)));
            }
            if args.get("press_enter").and_then(Value::as_bool) == Some(true) {
                lines.push("press enter".into());
            }
            if lines.is_empty() {
                return Err("type came with no text to type".into());
            }
            Ok(lines)
        }
        "wait" => Ok(vec![format!(
            "wait {}",
            (amount("seconds", 1.0)? * 1000.0).round()
        )]),
        "press_key" => Ok(vec![format!("press {}", keys(text("key")?))]),
        "key_down" => Ok(vec![format!("keydown {}", keys(text("key")?))]),
        "key_up" => Ok(vec![format!("keyup {}", keys(text("key")?))]),
        "hotkey" => {
            let names: Option<Vec<&str>> = args
                .get("keys")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(Value::as_str).collect());
            match names {
                Some(names) if !names.is_empty() => {
                    Ok(vec![format!("press {}", keys(&names.join("+")))])
                }
                _ => Err("hotkey came without its keys".into()),
            }
        }
        // Every request carries the newest screenshot: a look after no action.
        "take_screenshot" => Ok(vec!["wait 0".into()]),
        "scroll" => {
            let pixels = amount("magnitude_in_pixels", 300.0)?;
            let lines = (pixels / PIXELS_PER_LINE).round().max(1.0);
            Ok(vec![format!(
                "scroll {} {} {lines}",
                point("x", "y")?,
                text("direction")?
            )])
        }
        other => Err(format!("{other} is not an action on this computer")),
    }
}

/// Keys as one word of a line. Their names stay Gemini's: whatever reads the line knows them. The
/// web's name for the space bar is a space, which would end the word.
fn keys(written: &str) -> String {
    written.replace(' ', "space")
}

/// Text as a `type` line writes it: a backslash, a line end and a tab escaped.
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(turn: &Turn) -> String {
    turn.parts
        .iter()
        .filter_map(|part| match part {
            Part::Text(text) => Some(text.as_str()),
            Part::Jpeg(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}
