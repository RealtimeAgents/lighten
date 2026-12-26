//! What an agent asks the user's leave for, in words that hide nothing of it: the command, the
//! files and the rest of the tool call's input in full, and what the agent itself calls it.

use serde_json::{Map, Value};

/// The question's text for the tool call `call`, as the agent has described it so far.
pub(crate) fn text(call: &Map<String, Value>) -> String {
    let wants = match call.get("kind").and_then(Value::as_str) {
        Some("execute") => "run a command",
        Some("edit") => "change a file",
        Some("delete") => "delete a file",
        Some("move") => "move a file",
        Some("read") => "read a file",
        Some("search") => "search",
        Some("fetch") => "fetch something from the network",
        _ => "use a tool",
    };
    let mut parts = vec![format!("It asks to {wants}:")];
    let mut input = call.get("rawInput").cloned().unwrap_or_default();
    let command = match &mut input {
        Value::Object(fields) => fields.remove("command").map(|command| in_words(&command)),
        _ => None,
    };
    let title = call.get("title").and_then(Value::as_str).unwrap_or("");
    let title = title.trim();
    if !title.is_empty() && Some(title) != command.as_deref().map(str::trim) {
        parts.push(title.to_string());
    }
    let files = files(call);
    if !files.is_empty() {
        parts.push(files.join("\n"));
    }
    parts.extend(command);
    // Beside a command, what may change what it does: its folder, or that it runs unguarded.
    match input {
        Value::Null => {}
        Value::Object(fields) if fields.is_empty() => {}
        rest => parts.push(rest.to_string()),
    }
    parts.extend(said(call));
    visible(&once(parts).join("\n\n"))
}

/// Without the parts that another one holds word for word: some agents say a command's file, or
/// what a command is for, in two or three places.
fn once(parts: Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for (n, part) in parts.iter().enumerate() {
        let later = parts[n + 1..].iter().any(|other| other.contains(part));
        if !later && !kept.iter().any(|other| other.contains(part)) {
            kept.push(part.clone());
        }
    }
    kept
}

/// A command given as one text or as its words.
fn in_words(command: &Value) -> String {
    match command {
        Value::String(line) => line.clone(),
        other => other.to_string(),
    }
}

/// The files the call names, each once.
fn files(call: &Map<String, Value>) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for list in ["locations", "content"] {
        for item in call
            .get(list)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(path) = item.get("path").and_then(Value::as_str)
                && !files.iter().any(|file| file == path)
            {
                files.push(path.to_string());
            }
        }
    }
    files
}

/// What the agent wrote about the call, and for a change of a file the text it would put there.
fn said(call: &Map<String, Value>) -> Vec<String> {
    let content = call.get("content").and_then(Value::as_array);
    content
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let text = item
                .pointer("/content/text")
                .or_else(|| item.get("newText"))?;
            text.as_str().map(str::to_string)
        })
        .collect()
}

/// `text` with the characters that would show it otherwise than it is written as: control
/// characters, and those that turn the direction of the letters after them.
pub fn visible(text: &str) -> String {
    let hides = |c: char| {
        c.is_control() && !matches!(c, '\n' | '\t')
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().fold(String::new(), |mut shown, c| {
        match hides(c) {
            true => shown.extend(c.escape_unicode()),
            false => shown.push(c),
        }
        shown
    })
}
