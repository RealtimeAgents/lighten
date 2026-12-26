//! The toolbox: functions a policy calls as `tools.NAME(...)`, one JavaScript file a tool. Some
//! ship with the engine, general ones only: nothing made for one game, app or site. The others
//! are functions of models' policies, kept in a folder of the user's when a policy ends.
//!
//! A tool's file holds the function of its name under a block of `///` lines: how it is called,
//! what it answers and what it costs, then `/// by: `, who wrote it. The functions and values it
//! needs besides stand below it; another tool it calls as policies do, `tools.OTHER(...)`.
//!
//! [`list`], [`source`] and [`keep`] read and write files; the engine itself does neither: it is
//! given the tools ([`Engine::equip`]) and puts those a policy names before it.

use std::collections::BTreeSet;
use std::path::Path;

use crate::patch::{self, declarations};
use crate::shelf;

/// The most tools listed: the shipped ones, and the newest of the model's own.
const MOST_LISTED: usize = 40;
/// The versions of a tool that are kept beside it.
pub(crate) const OLDER_KEPT: usize = 5;
/// The longest a tool's description may be in the list, in characters: a policy's writer reads
/// them all.
const MOST_ABOUT: usize = 700;

/// The shipped ones: each file's name without `.js`, and the file.
const SHIPPED: [(&str, &str); 5] = [
    ("board", include_str!("tools/board.js")),
    ("cells", include_str!("tools/cells.js")),
    ("find", include_str!("tools/find.js")),
    ("cell", include_str!("tools/cell.js")),
    ("center", include_str!("tools/center.js")),
];

/// The functions a host calls, which are a policy and no tool.
const OF_A_POLICY: [&str; 3] = ["tick", "init", "perceive"];

/// A tool, as its file has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// How it is called, on a line of its own; what it answers and what it costs.
    pub about: String,
    /// `shipped`, or the model that wrote it, the day and the task.
    pub by: String,
    /// The file.
    pub source: String,
}

impl Tool {
    /// The tool of this name in a file, when the file has one.
    pub(crate) fn read(name: &str, source: &str) -> Option<Tool> {
        let function = declarations(source)
            .into_iter()
            .find(|found| found.function && found.names == [name])?;
        let mut doc = doc_above(source, function.span.start);
        // The user's word, and none about it.
        doc.retain(|line| *line != "off");
        let (by, doc): (Vec<&str>, Vec<&str>) =
            doc.into_iter().partition(|line| line.starts_with("by:"));
        let by = by.first().map_or("", |line| line["by:".len()..].trim());
        let call = format!("{name}(");
        let (called, rest) = match doc.split_first() {
            Some((first, rest)) if first.contains(&call) => {
                let at = first.find(&call).expect("just seen");
                (first[at..].to_string(), rest)
            }
            _ => {
                let text = &source[function.span];
                let from = text.find('(').unwrap_or(0);
                let to = text.find('{').unwrap_or(text.len());
                (format!("{name}{}", text[from..to].trim()), doc.as_slice())
            }
        };
        let about = format!("tools.{called}\n{}", rest.join(" "));
        Some(Tool {
            name: name.to_string(),
            about: about.trim_end().chars().take(MOST_ABOUT).collect(),
            by: by.to_string(),
            source: source.to_string(),
        })
    }
}

/// The tools there are for a model that writes a policy: the shipped ones, then the model's own in
/// `folder`, the newest first; at most 40, and none that the user switched off ([`shelf`]).
pub fn list(folder: Option<&Path>) -> Vec<Tool> {
    let shipped = SHIPPED.map(|(name, source)| {
        Tool::read(name, source).expect("a shipped tool's file has the function of its name")
    });
    let own = folder.into_iter().flat_map(shelf::files);
    let own = own
        .filter(|(name, file)| !is_shipped(name) && !shelf::is_off(file))
        .filter_map(|(name, file)| Tool::read(&name, &file));
    (shipped.into_iter()).chain(own).take(MOST_LISTED).collect()
}

/// The source of the tool called `name`.
pub fn source(folder: Option<&Path>, name: &str) -> Option<String> {
    (list(folder).into_iter())
        .find(|tool| tool.name == name)
        .map(|tool| tool.source)
}

/// Keeps the functions of `policy` that have a `///` block, each in a file of its name in `folder`:
/// for when a policy is over, whatever came of it. A newer one takes the place of the one before, and
/// the last five of those stay beside it (`NAME.1.js` the newest). The name of a shipped tool is
/// taken: other tools call it. `by` says which model wrote them, the day and the task. Returns the
/// names of the tools that are new or changed.
pub fn keep(policy: &str, folder: &Path, by: &str) -> std::io::Result<Vec<String>> {
    let by = by.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut kept = Vec::new();
    for (name, source) in made_in(policy, &by) {
        let before = std::fs::read_to_string(folder.join(format!("{name}.js"))).ok();
        if before.is_some_and(|before| is_the_same(&before, &source)) {
            continue;
        }
        put(folder, &name, &source)?;
        kept.push(name);
    }
    Ok(kept)
}

/// `policy` and the tools `brought` with it, where the folder has other ones of the same names: each of
/// these is called by a free name, `points_2`, in all that came.
pub(crate) fn beside(folder: &Path, policy: String, brought: Vec<Tool>) -> (String, Vec<Tool>) {
    let there = |name: &str| std::fs::read_to_string(shelf::place(folder, name, 0)).ok();
    let is = |name: &str, text: &str| there(name).is_none_or(|there| is_the_same(&there, text));
    let names: Vec<_> = brought.iter().map(|tool| tool.name.clone()).collect();
    let mut called = Vec::new();
    for tool in brought.iter().filter(|tool| !is(&tool.name, &tool.source)) {
        let free = (2..).map(|n| format!("{}_{n}", tool.name));
        let mut free = free.filter(|name| !names.contains(name) && !is_shipped(name));
        let name = free.find(|name| is(name, &calls(&under(tool, name), &tool.name, name)));
        called.push((
            tool.name.clone(),
            name.expect("there is always a next number"),
        ));
    }
    let renamed = |text: &str| {
        let text = text.to_owned();
        (called.iter()).fold(text, |text, (name, new)| calls(&text, name, new))
    };
    let tools = brought.into_iter().map(|tool| {
        let new = called.iter().find(|(name, _)| *name == tool.name);
        let source = match new {
            Some((_, new)) => under(&tool, new),
            None => tool.source.clone(),
        };
        let source = renamed(&source);
        let name = new.map_or(&tool.name, |(_, new)| new);
        Tool::read(name, &source).unwrap_or(tool)
    });
    let tools = tools.collect();
    (renamed(&policy), tools)
}

/// The file of `tool` as one of another name: a function that hands on to the one it has.
fn under(tool: &Tool, name: &str) -> String {
    let about = tool.about.strip_prefix("tools.").unwrap_or(&tool.about);
    let about = about.strip_prefix(&tool.name).unwrap_or(about);
    let doc: String = (format!("{name}{about}").lines())
        .chain([format!("by: {}", tool.by).as_str()])
        .map(|line| format!("/// {line}\n"))
        .collect();
    format!(
        "{doc}function {name}(...all) {{\n  return {}(...all);\n}}\n\n{}",
        tool.name, tool.source
    )
}

/// `text` with `tools.NEW` where it has `tools.NAME`.
fn calls(text: &str, name: &str, new: &str) -> String {
    let call = format!("tools.{name}");
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut parts = text.split(call.as_str());
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let whole = !part.starts_with(word) && !out.ends_with(word);
        out += if whole { "tools." } else { &call };
        out += if whole { new } else { "" };
        out += part;
    }
    out
}

/// A tool's file without the line that says who wrote it, when and for which task.
pub(crate) fn without_by(text: &str) -> String {
    let lines = text.split_inclusive('\n');
    lines.filter(|line| !line.starts_with("/// by:")).collect()
}

/// Whether two files hold the same tool, whoever wrote it and whether it is switched off.
fn is_the_same(one: &str, other: &str) -> bool {
    let plain = |text: &str| without_by(&shelf::switched(text, true));
    plain(one).trim_end() == plain(other).trim_end()
}

/// Adds a tool that came with a policy of somebody else's: nothing when it is there already.
pub(crate) fn add(folder: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let there = std::fs::read_to_string(shelf::place(folder, name, 0));
    match there.is_ok_and(|there| is_the_same(&there, text)) {
        true => Ok(()),
        false => put(folder, name, text),
    }
}

/// Writes `text` to the file `NAME.js` in `folder`. What was there stays beside it, as the last five
/// before that do; and what the user switched off stays off.
pub(crate) fn put(folder: &Path, name: &str, text: &str) -> std::io::Result<()> {
    put_from(folder, name, text, None)
}

/// The same for one that was the older version `from`, whose place is free for those after it.
pub(crate) fn put_from(
    folder: &Path,
    name: &str,
    text: &str,
    from: Option<usize>,
) -> std::io::Result<()> {
    let place = |version| shelf::place(folder, name, version);
    std::fs::create_dir_all(folder)?;
    let before = std::fs::read_to_string(place(0)).ok();
    let off = before.as_ref().is_some_and(|before| shelf::is_off(before));
    // Both are written whole before anything changes its place: what fails then, a full disk say, leaves
    // all as it was, and there is a newest one at every moment.
    let new = shelf::beside(&place(0), &shelf::switched(text, !off), None)?;
    if let Some(before) = before {
        let written = std::fs::metadata(place(0))?.modified()?;
        let older = shelf::beside(&place(1), &before, Some(written));
        let older = older.inspect_err(|_| _ = std::fs::remove_file(&new))?;
        // Up to where one went back from there is room; without any the oldest goes.
        let room = || (1..OLDER_KEPT).find(|version| !place(*version).exists());
        for version in (1..from.or_else(room).unwrap_or(OLDER_KEPT)).rev() {
            std::fs::rename(place(version), place(version + 1))?;
        }
        std::fs::rename(older, place(1))?;
    }
    std::fs::rename(new, place(0))
}

/// The tools a policy made: each of its functions with a `///` block, as a file of its own with
/// what else of the policy it names.
fn made_in(policy: &str, by: &str) -> Vec<(String, String)> {
    let all = declarations(policy);
    (all.iter())
        .filter(|found| found.function)
        .filter(|found| {
            let name = found.names[0].as_str();
            !OF_A_POLICY.contains(&name) && !is_shipped(name)
        })
        .filter_map(|found| {
            let mut doc = doc_above(policy, found.span.start);
            // The policy's own, when its first function stands right under it.
            doc.retain(|line| !line.starts_with("title:"));
            let name = found.names[0].clone();
            (!doc.is_empty()).then(|| {
                let mut file: Vec<String> = (doc.iter())
                    .filter(|line| !line.starts_with("by:"))
                    .map(|line| format!("/// {line}").trim_end().to_string())
                    .collect();
                file.push(format!("/// by: {by}"));
                file.push(policy[found.span.clone()].to_string());
                // What it names, what that names, and on; in the policy's order.
                let mut needed = BTreeSet::new();
                let mut open = vec![&policy[found.span.clone()]];
                while let Some(text) = open.pop() {
                    let words: BTreeSet<&str> = patch::words(text).collect();
                    for (at, other) in all.iter().enumerate() {
                        if other.span != found.span
                            && other.names.iter().any(|name| words.contains(name.as_str()))
                            && !other
                                .names
                                .iter()
                                .any(|name| OF_A_POLICY.contains(&name.as_str()))
                            && needed.insert(at)
                        {
                            open.push(&policy[other.span.clone()]);
                        }
                    }
                }
                file.extend(
                    needed
                        .iter()
                        .map(|at| policy[all[*at].span.clone()].to_string()),
                );
                (name, file.join("\n") + "\n")
            })
        })
        .collect()
}

/// Of `tools` those that `policy` names, and those that these name. An error names a tool there is
/// not.
pub(crate) fn needs<'a>(policy: &str, tools: &'a [Tool]) -> Result<Vec<&'a Tool>, String> {
    let mut brought: Vec<&Tool> = Vec::new();
    let mut open = vec![policy];
    while let Some(text) = open.pop() {
        for name in named(text) {
            if brought.iter().any(|tool| tool.name == name) {
                continue;
            }
            let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
                let known: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
                return Err(format!(
                    "there is no tool called {name}: there are {}",
                    known.join(", ")
                ));
            };
            brought.push(tool);
            open.push(&tool.source);
        }
    }
    Ok(brought)
}

/// What is run before `policy`: `tools`, with those it [`needs`].
pub(crate) fn before(policy: &str, tools: &[Tool]) -> Result<String, String> {
    let brought = needs(policy, tools)?;
    // Each in a function of its own: what stands beside it in its file is its own.
    let brought: String = (brought.iter())
        .map(|tool| {
            format!(
                "tools.{name} = (function () {{\n{}\nreturn {name};\n}})();\n",
                tool.source,
                name = tool.name
            )
        })
        .collect();
    Ok(format!(
        "\"use strict\";\n(function () {{\nconst tools = Object.create(null);\n{brought}Object.defineProperty(globalThis, \"tools\", {{ value: Object.freeze(tools), writable: false, configurable: false }});\n}})();\n"
    ))
}

/// The names after `tools.` in `text`, but for its lines of comment: the block above a function that
/// is to be a tool says how that is called.
fn named(text: &str) -> Vec<&str> {
    let code = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    code.flat_map(named_in).collect()
}

fn named_in(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices("tools.") {
        let inside = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || "_$.".contains(c));
        if let Some(name) = patch::words(&text[at + "tools.".len()..])
            .next()
            .filter(|name| !inside && text[at + "tools.".len()..].starts_with(name))
        {
            found.push(name);
        }
    }
    found
}

/// The lines of the `///` block that stands right above `at`, without the slashes.
fn doc_above(source: &str, at: usize) -> Vec<&str> {
    let mut lines: Vec<&str> = (source[..at].trim_end().lines().rev())
        .map(str::trim)
        .take_while(|line| line.starts_with("///"))
        .map(|line| line[3..].trim())
        .collect();
    lines.reverse();
    lines
}

pub(crate) fn is_shipped(name: &str) -> bool {
    SHIPPED.iter().any(|(shipped, _)| *shipped == name)
}
