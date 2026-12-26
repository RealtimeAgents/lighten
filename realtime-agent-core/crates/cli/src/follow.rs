//! A task as it goes, a line a step, to its end; how the app stands; and the last tasks.

use std::pin::pin;

use serde_json::{Value, json};

use crate::{App, End, FAILED, STOPPED, call, read};

/// The exit code when Ctrl-C is pressed again while the task is being stopped, as a shell gives it.
const INTERRUPTED: u8 = 130;
/// How long one call waits for a step, in seconds: the most the app allows.
const WAIT: u32 = 50;

/// Shows `task`, or the newest one, until it ends. Ctrl-C stops it, and so does the end of the
/// terminal or a `kill`: nothing goes on acting that its user believes gone.
pub async fn follow(app: &App, mut task: Option<u64>, as_json: bool) -> Result<u8, End> {
    let mut stop = Interrupts::new();
    let mut stopping = false;
    let mut after = json!(0);
    let mut told_now = None;
    loop {
        let asks = app.service().asks;
        let mut arguments = json!({"after": after, "wait_seconds": WAIT, "ask_user": asks});
        if let Some(task) = task {
            arguments["task_id"] = json!(task);
        }
        let mut steps = pin!(call(app, "task_steps", arguments));
        let told = loop {
            tokio::select! {
                told = &mut steps => break read(&told?.text)?,
                () = stop.next() => {
                    if stopping {
                        return Ok(INTERRUPTED);
                    }
                    stopping = true;
                    eprintln!("\nStopping the task. Ctrl-C again leaves at once.");
                    // This one: another may have begun meanwhile.
                    let this = task.map_or(json!({}), |task| json!({"task_id": task}));
                    call(app, "stop", this).await?;
                }
            }
        };
        // From here on this one, also when another begins.
        task = told["task_id"].as_u64();
        for step in told["steps"].as_array().into_iter().flatten() {
            let now = now(step, &mut told_now);
            if as_json {
                println!("{step}");
            } else if let Some(line) = shown(step, asks).or(now) {
                app.service().tells(&line);
            }
            if step["step"] == "end" {
                return Ok(ended(step, as_json));
            }
        }
        after = told["last"].clone();
    }
}

/// The task's last words go to the standard output when it is done, and its exit code says how it
/// ended.
fn ended(step: &Value, as_json: bool) -> u8 {
    let text = step["text"].as_str().unwrap_or_default();
    let (code, how) = match step["phase"].as_str() {
        Some("done") => (0, "Done"),
        Some("stopped") => (STOPPED, "Stopped"),
        _ => (FAILED, "Failed"),
    };
    if !as_json {
        let after = lasted(step["ms"].as_f64().unwrap_or_default() / 1000.0);
        if code == 0 {
            eprintln!("{how} after {after}.");
            if !text.is_empty() {
                println!("{text}");
            }
        } else {
            eprintln!("{how} after {after}: {text}");
        }
    }
    code
}

/// What the user reads of a step; `None` for one that says nothing new to them. `asks`: the
/// questions are put to them here (`ask.rs`).
fn shown(step: &Value, asks: bool) -> Option<String> {
    let of = |field: &str| step[field].as_str().unwrap_or_default();
    let where_to = if asks { "" } else { " (answer on the screen)" };
    let line = match of("step") {
        "start" => format!("Task {}: {}", step["task"], of("text")),
        "user" => format!("  you: {}", of("text")),
        "action" => format!("  {}", of("line")),
        // The answer has said it, or what is different after it does.
        "result" if ["confirm_denied", "confirm_timeout", "no_effect"].contains(&of("reason")) => {
            return None;
        }
        "result" if of("reason") == "not_agreed" => {
            "    not done: you have not said yes to it".into()
        }
        "result" if step["status"] != "applied" => {
            let why = [of("detail"), of("reason")]
                .into_iter()
                .find(|why| !why.is_empty());
            let why = why.unwrap_or("no reason given").replace('_', " ");
            format!("    not done: {why}")
        }
        "effect" => format!("    {}", of("text")),
        "say" => format!("  says: {}", of("text")),
        "ask" => format!("  asks: {}{where_to}", indented(of("text"))),
        "confirm" => match of("state") {
            "shown" => {
                let facts = facts(&step["about"]);
                format!("  asks: {}{facts}{where_to}", indented(of("text")))
            }
            "yes" => "  answered: yes".into(),
            "no" => "  answered: no".into(),
            "timed_out" => "  not answered in time, which is a no".into(),
            "withdrawn" => "  the question was taken back".into(),
            _ => return None,
        },
        "job" => {
            let state = match of("state") {
                "running" => String::new(),
                state => format!(" {state}:"),
            };
            format!(
                "  {} (job {}):{state} {}",
                of("agent"),
                step["job"],
                of("text")
            )
        }
        "watch" if step["event"] == "waiting" => format!("  waits for: {}", of("text")),
        "pause" => format!("  paused: {}{where_to}", of("text")),
        "resume" => "  goes on".into(),
        "policy_ask" => {
            let would = indented(of("text"));
            format!(
                "  asks: Too fast to do step by step. Write a policy for it? It would: {would}{where_to}"
            )
        }
        "policy_answered" => match of("answer") {
            "write" | "use_kept" => "  answered: yes".into(),
            "not_now" => "  answered: not now".into(),
            "no_answer" => "  not answered in time: it is written".into(),
            _ => return None,
        },
        _ => return None,
    };
    Some(line.trim_end().to_string())
}

/// What the task is doing now, for a step that has no line of its own, where that is something to know: a
/// policy is written or acts, the model cannot be reached, it waits. Once each time it is another line than
/// `told`, the last.
fn now(step: &Value, told: &mut Option<String>) -> Option<String> {
    let now = &step["now"];
    match now["kind"].as_str()? {
        "policy" | "trouble" | "control" | "waiting" => {}
        // How a policy stands is not said again after each of its actions.
        "action" | "screen" => return None,
        _ => {
            *told = None;
            return None;
        }
    }
    let line = format!("  {}", now["words"].as_str()?);
    (told.as_ref() != Some(&line)).then(|| told.insert(line).clone())
}

/// What a question before an action is about, as the card has it: who gets what goes out, and the
/// whole of it.
fn facts(about: &Value) -> String {
    let said = |name: &str, of: &str| {
        let text = about[of].as_str()?;
        Some(format!("\n    {name}: {}", indented(text)))
    };
    let facts = [said("to", "to"), said("it says", "sends")];
    facts.into_iter().flatten().collect()
}

/// A text of several lines, as a question before a job is.
fn indented(text: &str) -> String {
    text.replace('\n', "\n    ")
}

/// How the app stands, in a few lines.
pub fn stands(app: &Value) -> String {
    let task = &app["task"];
    let mut lines = vec![match task.is_null() {
        true => "No task is under way.".to_string(),
        false => {
            let how = match task["phase"].as_str() {
                Some("asking") => "waits for your answer",
                Some("paused") => "is paused",
                _ => "is running",
            };
            let after = lasted(task["ms"].as_f64().unwrap_or_default() / 1000.0);
            let text = task["text"].as_str().unwrap_or("a command of its own");
            format!("Task {} {how} ({after}): {text}", task["id"])
        }
    }];
    let switch = |name: &str| if app[name]["on"] == true { "on" } else { "off" };
    let (live, persistent) = (switch("live"), switch("persistent"));
    lines.push(format!("Live is {live}. Persistent is {persistent}."));
    if let Some(client) = app["client"].as_str() {
        lines.push(format!("{client} is acting."));
    }
    if app["stopped"] == true {
        let here = match app["terminal_answers"] == true {
            true => "or a task typed here or in the app",
            false => "or a task typed in the app",
        };
        lines.push(format!(
            "Agents are stopped. None acts until you let them again: with the start key, {here}."
        ));
    }
    lines.join("\n")
}

/// The tasks, a line each, the newest first.
pub fn list(told: &Value) {
    let tasks = told["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    if tasks.is_empty() {
        eprintln!("No task yet.");
    }
    for task in tasks {
        let began = task["started"].as_f64().unwrap_or_default();
        let began = jiff::Timestamp::from_second(began as i64).unwrap_or_default();
        let began = began.to_zoned_datetime(jiff::tz::TimeZone::system());
        let took = task["seconds"].as_f64().map(lasted).unwrap_or_default();
        println!(
            "{}  {:<10}  {took:>7}  {}",
            began.strftime("%Y-%m-%d %H:%M"),
            task["outcome"].as_str().unwrap_or_default(),
            task["text"].as_str().unwrap_or_default().replace('\n', " "),
        );
    }
}

fn lasted(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} m {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// Ctrl-C, the terminal's end and `kill`.
#[cfg(unix)]
struct Interrupts([tokio::signal::unix::Signal; 3]);

#[cfg(unix)]
impl Interrupts {
    fn new() -> Self {
        use tokio::signal::unix::{SignalKind, signal};
        let kinds = [
            SignalKind::interrupt(),
            SignalKind::hangup(),
            SignalKind::terminate(),
        ];
        Self(kinds.map(|kind| signal(kind).expect("the system tells of signals")))
    }

    async fn next(&mut self) {
        let [interrupt, hangup, terminate] = &mut self.0;
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = hangup.recv() => {}
            _ = terminate.recv() => {}
        }
    }
}

/// Ctrl-C, Ctrl-Break, and the terminal's end, after which Windows leaves a few seconds.
#[cfg(windows)]
struct Interrupts {
    interrupt: tokio::signal::windows::CtrlC,
    halt: tokio::signal::windows::CtrlBreak,
    close: tokio::signal::windows::CtrlClose,
}

#[cfg(windows)]
impl Interrupts {
    fn new() -> Self {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
        let told = "the system tells of them";
        Self {
            interrupt: ctrl_c().expect(told),
            halt: ctrl_break().expect(told),
            close: ctrl_close().expect(told),
        }
    }

    async fn next(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.halt.recv() => {}
            _ = self.close.recv() => {}
        }
    }
}
