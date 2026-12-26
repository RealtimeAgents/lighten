//! What whoever wrote a policy found out about its task, in the policy itself: lines `// learned: ...` under
//! its title. So it is wherever the policy is: with what is kept of it, before whoever goes on with it, and in
//! the code the user reads.

use crate::Engine;

const MARK: &str = "// learned:";
const TITLE: &str = "// title:";
/// The most that are kept, the newest, and how long each may be, in characters.
const MOST: usize = 24;
const LONG: usize = 240;

/// What stands in `source`, the oldest first.
pub fn learned(source: &str) -> Vec<&str> {
    source.lines().filter_map(found).collect()
}

fn found(line: &str) -> Option<&str> {
    let found = line.trim().strip_prefix(MARK)?.trim();
    Some(found).filter(|found| !found.is_empty())
}

/// What a `// patch: WHY` says of itself: why it is made, and what else it found.
pub(crate) fn said(patch: &str) -> Vec<String> {
    let head = patch.trim_start().lines().next().unwrap_or_default();
    let why = head
        .trim()
        .trim_start_matches("// patch")
        .trim_start_matches(':')
        .trim();
    let found = learned(patch).into_iter();
    let all = found.chain(Some(why).filter(|why| !why.is_empty()));
    all.map(String::from).collect()
}

/// `source` with what is `new` besides what it says already.
pub(crate) fn with(source: String, new: &[String]) -> String {
    let had = learned(&source);
    let short = |line: &String| line.chars().take(LONG).collect::<String>();
    let new: Vec<String> = new
        .iter()
        .map(short)
        .filter(|line| !had.contains(&line.as_str()))
        .collect();
    if new.is_empty() {
        return source;
    }
    let all: Vec<String> = had.iter().map(|line| line.to_string()).chain(new).collect();
    let kept = &all[all.len().saturating_sub(MOST)..];
    let mut lines: Vec<String> = (source.lines())
        .filter(|line| found(line).is_none())
        .map(String::from)
        .collect();
    let title = lines
        .first()
        .is_some_and(|line| line.trim().starts_with(TITLE));
    let block = kept.iter().map(|line| format!("{MARK} {line}"));
    let at = usize::from(title);
    lines.splice(at..at, block);
    lines.join("\n")
}

impl Engine {
    /// What stands in any of its revisions, each once, the oldest first.
    pub(crate) fn learned(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for found in self.sources.values().flat_map(|source| learned(source)) {
            if !all.iter().any(|known| known == found) {
                all.push(found.into());
            }
        }
        all
    }
}
