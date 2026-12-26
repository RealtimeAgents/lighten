//! A kept policy as one file for somebody else: its own file, and after it that of each tool it calls
//! and does not come with the app. What comes in that way is off until the user turns it on.

use std::path::Path;

use crate::kept::{self, Kept};
use crate::shelf::{self, Kind};
use crate::{MOST_SOURCE, tools};

/// The line before each tool, with its name.
const TOOL: &str = "//// tool ";

/// The name of the file for the kept policy of this name, and its text.
pub fn export(tools: &Path, name: &str) -> Result<(String, String), String> {
    let policy = shelf::file(Kind::Policy, tools, name)?;
    let mut text = shelf::switched(&policy, true);
    let own = tools::list(Some(tools));
    let needs = tools::needs(&policy, &own)?;
    for tool in needs.iter().filter(|tool| !tools::is_shipped(&tool.name)) {
        // Who wrote it says for which task that was, which is nobody else's business.
        let source = tools::without_by(&tool.source);
        text += &format!("\n{TOOL}{}\n{source}", tool.name);
    }
    let title = Kept::read(name, &policy).map(|kept| kept.title);
    let title = title.unwrap_or_default().replace(['/', '\\', ':'], "-");
    Ok((format!("{title}.policy.js"), text))
}

/// Keeps the policy in a file somebody gave the user, under a name no other has, with its tools. A tool
/// of the user's own stays as it is, for the policies that call it: another of its name gets a name
/// of its own, and what came with it calls it by that. The answer is the name the policy is kept by.
pub fn import(tools: &Path, text: &str) -> Result<String, String> {
    let before = format!("\n{TOOL}");
    let mut parts = text.split(before.as_str());
    let policy = parts.next().unwrap_or_default();
    let read = Kept::read("", policy).filter(|read| read.source.len() <= MOST_SOURCE);
    let read = read.ok_or("this is not a file with a policy")?;
    let folder = kept::folder(tools);
    let name = kept::free_name(&folder, &read.wanted);
    let policy = kept::with_line(policy, "id", &kept::free_id(&folder, &name));
    let policy = shelf::next(&folder, &name, &policy);
    let policy = policy.map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut brought = Vec::new();
    for part in parts {
        let (tool, source) = part.split_once('\n').unwrap_or((part, ""));
        let read = tools::Tool::read(tool, source).filter(|_| source.len() <= MOST_SOURCE);
        brought.push(read.ok_or_else(|| format!("its tool {tool} has no function of that name"))?);
    }
    let (policy, brought) = tools::beside(tools, policy, brought);
    // Whether all it calls is there, or comes with it.
    let own = tools::list(Some(tools)).into_iter();
    let all: Vec<_> = brought.iter().cloned().chain(own).collect();
    tools::needs(&policy, &all)?;
    let write = || {
        for tool in &brought {
            tools::add(tools, &tool.name, &tool.source)?;
        }
        std::fs::create_dir_all(&folder)?;
        let path = shelf::place(&folder, &name, 0);
        shelf::whole(&path, &shelf::switched(&policy, false), None)
    };
    write().map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(name)
}
