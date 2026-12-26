//! The command `lighten`: one more way in to the app that runs, never a second one that
//! acts. It is a client of the app's MCP server (crates/embed/src/mcp), as Claude Code and Codex
//! are, and all that happens on the screen the app does, with its permissions and its questions.
//!
//! What the task ends with goes to the standard output, and everything on the way to the error
//! output, so that `$(lighten "...")` is the answer alone.

mod ask;
mod connect;
mod follow;
mod link;

use std::io::{IsTerminal, Read};
use std::path::PathBuf;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use rmcp::model::{CallToolRequestParams, ContentBlock};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceError, ServiceExt};
use serde_json::{Value, json};

use ask::Terminal;

const FAILED: u8 = 1;
const STOPPED: u8 = 2;
/// The command line made no sense (`EX_USAGE`).
const USAGE: u8 = 64;
/// The app cannot be reached (`EX_UNAVAILABLE`).
const NO_APP: u8 = 69;

const AFTER: &str = "\
Examples:
  lighten \"open the report in Downloads and tell me the total\"
  lighten --persistent \"book a table for two on Friday\"
  lighten say \"the one from March\"
  lighten --json \"what is on my calendar today\" | jq .

Exit codes: 0 the task is done, 1 it failed, 2 it was stopped, 64 the command line is wrong,
69 the app cannot be reached. Ctrl-C stops the task.";

/// Give Lighten a task, and watch it work
#[derive(Parser)]
#[command(
    name = "lighten",
    version,
    after_help = AFTER,
    override_usage = "lighten [OPTIONS] TASK\n       lighten [OPTIONS] <COMMAND>"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    run: Run,
    /// Print JSON for scripts: a task's steps, one a line, or a command's answer
    #[arg(long, global = true)]
    json: bool,
    /// The app's MCP socket, for another copy of the app than the user's
    #[arg(long, global = true, hide = true)]
    socket: Option<PathBuf>,
}

#[derive(Args)]
struct Run {
    /// The task, in your own words; `-` reads it from the input
    #[arg(value_name = "TASK")]
    task: Vec<String>,
    /// Work on until the goal is reached, with the limits of Persistent, which you turn on in the app
    #[arg(long)]
    persistent: bool,
    /// Start the task and return at once; `watch` shows it later
    #[arg(long)]
    detach: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Give a task: the same as without `run`, for one that reads like a command
    Run(Run),
    /// Show the task under way, or the last one, to its end
    Watch {
        /// Its number, for another than the newest
        task: Option<u64>,
    },
    /// Say how the app stands: its task, Live and Persistent
    Status,
    /// Say something more to the task under way, or answer what it asked
    Say {
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Stop the task under way
    Stop,
    /// Let a paused task go on
    Continue,
    /// Turn Live, the voice agent, on or off
    Live { state: OnOff },
    /// List your last tasks
    History {
        /// How many
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Serve MCP on the standard input and output, for Claude Code, Codex and others
    Mcp,
    /// Add this command to a folder of your PATH
    Link,
}

#[derive(Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

/// The app at the other end.
type App = RunningService<RoleClient, Terminal>;

/// The whole program.
#[tokio::main(flavor = "current_thread")]
pub async fn main() -> ! {
    let code = match Cli::try_parse() {
        Ok(cli) => run(cli).await.unwrap_or_else(|End { code, why }| {
            eprintln!("lighten: {why}");
            code
        }),
        Err(error) => {
            let _ = error.print();
            if error.use_stderr() { USAGE } else { 0 }
        }
    };
    // Reading the terminal may still be under way on a thread of its own, which nothing ends.
    std::process::exit(code.into())
}

/// Why nothing more can be done.
struct End {
    code: u8,
    why: String,
}

fn failed(why: impl Into<String>) -> End {
    End {
        code: FAILED,
        why: why.into(),
    }
}

async fn run(cli: Cli) -> Result<u8, End> {
    let (json, socket) = (cli.json, cli.socket.as_deref());
    let (tool, arguments) = match cli.command {
        Some(Command::Run(run)) => return give(run, socket, json).await,
        None => {
            if let [word] = &cli.run.task[..]
                && reads_as_a_command(word)
            {
                return Err(End {
                    code: USAGE,
                    why: format!(
                        "there is no command `{word}`. See `lighten --help`. As a task: \
                         lighten run {word}"
                    ),
                });
            }
            return give(cli.run, socket, json).await;
        }
        Some(Command::Watch { task }) => {
            let app = connected(socket, json).await?;
            return follow::follow(&app, task, json).await;
        }
        Some(Command::Mcp) => return connect::relay(socket).await.map(|()| 0),
        Some(Command::Link) => {
            println!("{}", link::link().await.map_err(failed)?);
            return Ok(0);
        }
        Some(Command::Status) => ("status", json!({})),
        Some(Command::Say { text }) => ("say", json!({"text": text.join(" ")})),
        Some(Command::Stop) => ("stop", json!({})),
        Some(Command::Continue) => ("go_on", json!({})),
        Some(Command::Live { state }) => ("live", json!({"on": matches!(state, OnOff::On)})),
        Some(Command::History { limit }) => ("history", json!({"limit": limit})),
    };
    let app = connected(socket, json).await?;
    let text = call(&app, tool, arguments).await?.text;
    match (tool, json) {
        ("status" | "history", true) => println!("{text}"),
        ("status", false) => println!("{}", follow::stands(&read(&text)?)),
        ("history", false) => follow::list(&read(&text)?),
        (_, true) => println!("{}", json!({"text": text})),
        (_, false) => println!("{text}"),
    }
    Ok(0)
}

/// One word of plain letters is more likely a command written wrong than a task, and a task starts
/// a model that acts on the screen.
fn reads_as_a_command(word: &str) -> bool {
    word.len() > 1 && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
}

/// Hands the app a task and shows it to its end.
async fn give(run: Run, socket: Option<&std::path::Path>, json: bool) -> Result<u8, End> {
    let mut task = run.task.join(" ");
    if task == "-" || (task.is_empty() && !std::io::stdin().is_terminal()) {
        task.clear();
        let read = std::io::stdin().read_to_string(&mut task);
        read.map_err(|error| failed(format!("the task could not be read: {error}")))?;
    }
    if task.trim().is_empty() {
        let _ = Cli::command().print_help();
        return Ok(USAGE);
    }
    let app = connected(socket, json).await?;
    let arguments = json!({"task": task.trim(), "persistent": run.persistent});
    let given = call(&app, "run_task", arguments).await?;
    // An instant command has run already, and is no task.
    let Some(task) = given.task else {
        match json {
            true => println!("{}", json!({"text": given.text})),
            false => eprintln!("{}", given.text),
        }
        return Ok(0);
    };
    if run.detach {
        match json {
            true => println!("{}", json!({"task_id": task})),
            false => eprintln!("Task {task} started. `lighten watch` shows it."),
        }
        return Ok(0);
    }
    follow::follow(&app, Some(task), json).await
}

async fn connected(socket: Option<&std::path::Path>, json: bool) -> Result<App, End> {
    let stream = connect::connect(socket).await?;
    let served = Terminal::new(json).serve(stream).await;
    served.map_err(|error| failed(format!("the app did not answer as expected: {error}")))
}

/// What a tool answered.
struct Answer {
    text: String,
    /// The number of the task that began with it.
    task: Option<u64>,
}

/// Calls a tool of the app's. An error is what the app says when it does not do it.
async fn call(app: &App, tool: &'static str, arguments: Value) -> Result<Answer, End> {
    let Value::Object(arguments) = arguments else {
        unreachable!("arguments are an object");
    };
    let request = CallToolRequestParams::new(tool).with_arguments(arguments);
    let result = app.call_tool(request).await.map_err(|error| match error {
        ServiceError::McpError(error) => failed(error.message),
        _ => failed(
            "the app is gone: it quit, or control through MCP was turned off in its Settings",
        ),
    })?;
    let texts = result.content.iter().filter_map(ContentBlock::as_text);
    let text: Vec<&str> = texts.map(|part| part.text.as_str()).collect();
    let text = text.join("\n");
    if result.is_error == Some(true) {
        return Err(failed(text));
    }
    let meta = result.meta.as_ref();
    let task = meta.and_then(|meta| meta.get("lighten/task")?.as_u64());
    Ok(Answer { text, task })
}

fn read(text: &str) -> Result<Value, End> {
    serde_json::from_str(text)
        .map_err(|error| failed(format!("the app's answer cannot be read: {error}")))
}
