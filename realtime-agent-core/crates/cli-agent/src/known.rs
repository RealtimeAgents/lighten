//! The command-line agents the app knows (`cli-agents.json`), and what starts one on this computer.
//!
//! Two of them speak the protocol through a small program between the two ([`Connector`]), which comes with the app
//! as one file (`connectors/`) and works with the agent the user has.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};

use crate::CliAgent;
use crate::process::{Program, command, find};

static ALL: LazyLock<Vec<Known>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../cli-agents.json")).expect("the shipped file reads")
});

/// One of them: what a [`CliAgent`] of this kind has where the configuration does not say.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Known {
    /// What the configuration ([`CliAgent::kind`]) and the word files call it by.
    pub id: String,
    pub name: String,
    /// What installs it, to be typed in a terminal.
    pub install: String,
    /// With a `connector` the agent's own program, without arguments.
    pub command: String,
    pub connector: Option<Connector>,
    pub mode: String,
    pub about: String,
}

/// What speaks the protocol for an agent that does not.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Connector {
    /// Its package; the last part names its file.
    pub npm: String,
    /// The variable that tells it where the user's agent is, whose own copy it goes without.
    pub told_by: String,
    /// The oldest Node.js that runs it.
    pub node: u32,
}

pub fn known() -> &'static [Known] {
    &ALL
}

/// Whether the program of its command is on this computer, looked for in `path`, which
/// [`crate::process::login_path`] gave.
pub fn is_there(agent: &CliAgent, path: &str) -> bool {
    Program::of(&agent.command).is_ok_and(|program| find(&program.name, path).is_some())
}

/// Where the connectors are that came with the app: beside the running program, or in the resources
/// of its bundle.
pub(crate) fn beside_the_app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let beside = program.parent()?;
    let places = [
        beside.join("connectors"),
        beside.join("../Resources/connectors"),
    ];
    places.into_iter().find(|place| place.is_dir())
}

/// What starts `agent` so that it speaks the protocol; `path` is the one of
/// [`crate::process::login_path`]. An error says to the user what it lacks.
pub(crate) async fn program(
    agent: &CliAgent,
    connectors: Option<&Path>,
    path: &str,
) -> Result<Program, Wording> {
    let program = Program::of(&agent.command)?;
    let own = find(&program.name, path);
    let own = own.ok_or_else(|| say!("cli.not_found", command = &program.name))?;
    let Some(connector) = agent.known().and_then(|known| known.connector.as_ref()) else {
        return Ok(program);
    };
    if !program.arguments.is_empty() {
        return Err(say!("cli.only_program", command = &program.name));
    }
    let node = match find("node", path) {
        Some(node) if version(&node, path).await >= Some(connector.node) => node,
        _ => return Err(say!("cli.no_node", version = connector.node)),
    };
    let name = connector.npm.rsplit('/').next().unwrap_or_default();
    let file = connectors.map(|folder| folder.join(format!("{name}.mjs")));
    let file = file.filter(|file| file.is_file());
    let file = file.ok_or_else(|| say!("cli.no_connector", name = name))?;
    Ok(Program {
        name: node.display().to_string(),
        arguments: vec![file.display().to_string()],
        told: Some((connector.told_by.clone(), own.display().to_string())),
    })
}

/// The first number of what `node --version` says, `v24.22.1`.
async fn version(node: &Path, path: &str) -> Option<u32> {
    let mut asked = command(&node.display().to_string(), path);
    let said = asked.arg("--version").output().await.ok()?;
    let said = String::from_utf8_lossy(&said.stdout);
    let number = said.trim().strip_prefix('v')?.split('.').next()?;
    number.parse().ok()
}
