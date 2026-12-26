//! The command-line agents of the app (`cli_agents.*`, docs/code/bridge.md): those it knows, how each of
//! them and of those the user set up stands on this computer, and whether one can be given work.

use std::path::Path;

use ra_cli_agent::process::login_path;
use ra_cli_agent::{CliAgent, is_there, known};
use serde_json::{Value, json};

use crate::AppConfig;
use crate::team::read;

pub(crate) fn answer(config: &Path, method: &str, params: &Value) -> Result<Value, String> {
    let config = AppConfig::read(config)?.session.cli_agents;
    let starter = config.starter();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime on this thread can always be built");
    runtime.block_on(async {
        match method {
            "known" => {
                let path = login_path().await;
                let mut agents = Vec::new();
                for one in known() {
                    let agent = CliAgent::of(one);
                    let lacks = starter.lacks(&agent, &path).await;
                    let install = (!is_there(&agent, &path)).then_some(&one.install);
                    agents.push(json!({
                        "id": one.id, "name": one.name, "command": one.command,
                        "install": install, "lacks": lacks.map(|lacks| lacks.shown()),
                    }));
                }
                let mut added = Vec::new();
                for one in &config.agents {
                    let lacks = starter.lacks(one, &path).await;
                    let lacks = lacks.map(|lacks| lacks.shown());
                    added.push(json!({"name": one.name, "lacks": lacks}));
                }
                Ok(json!({"agents": agents, "added": added}))
            }
            "check" => {
                let agent: CliAgent = read(&params["agent"])?;
                let tried = starter.tries(&agent).await;
                tried.map(|()| json!({})).map_err(|why| why.shown())
            }
            _ => Err(format!("there is no cli_agents.{method}")),
        }
    })
}
