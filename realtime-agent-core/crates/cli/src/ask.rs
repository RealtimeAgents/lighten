//! The user's end of the connection: who this is, and the app's questions, answered in the
//! terminal. They are on the screen all the while; the first answer counts. The question itself is
//! shown as a step of the task (`follow.rs`); here is only what is asked of the user.
//!
//! What an answer given here is worth is the app's to say, by a switch of the user's in its
//! Settings: a no always counts, a yes only with that switch on. This command says whether its input
//! is a terminal, and no more: a person need not be the one who types there.

use std::io::{IsTerminal, Write};

use rmcp::RoleClient;
use rmcp::handler::client::ClientHandler;
use rmcp::model::{
    ClientCapabilities, ClientConfig, ElicitRequestParams, ElicitResult, ElicitationAction,
    ElicitationCapability, ErrorData, FormElicitationCapability, Implementation, JsonObject,
};
use rmcp::service::RequestContext;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

pub struct Terminal {
    /// The input is a terminal.
    person: bool,
    pub asks: bool,
    /// The lines typed, once the first question was asked.
    typed: Mutex<Option<UnboundedReceiver<String>>>,
    /// What stands on the last line while the user is asked.
    prompt: std::sync::Mutex<Option<String>>,
}

impl Terminal {
    pub fn new(json: bool) -> Self {
        let person = std::io::stdin().is_terminal();
        Self {
            person,
            asks: person && !json && std::io::stderr().is_terminal(),
            typed: Mutex::new(None),
            prompt: std::sync::Mutex::default(),
        }
    }

    /// A line on what the task does. A question that is open stays under it.
    pub fn tells(&self, line: &str) {
        match &*self.prompt.lock().expect("no holder panics") {
            Some(prompt) => eprint!("\r\x1b[K{line}\n{prompt}"),
            None => eprintln!("{line}"),
        }
        let _ = std::io::stderr().flush();
    }

    /// Asks on the last line, or no longer.
    fn asks_on(&self, prompt: Option<&str>) {
        let mut now = self.prompt.lock().expect("no holder panics");
        *now = prompt.map(|prompt| format!("    {prompt}"));
        if let Some(prompt) = &*now {
            eprint!("{prompt}");
            let _ = std::io::stderr().flush();
        }
    }
}

impl ClientHandler for Terminal {
    fn get_info(&self) -> ClientConfig {
        let mut can = ClientCapabilities::default();
        if self.asks {
            let form = FormElicitationCapability::new();
            can.elicitation = Some(ElicitationCapability::new().with_form(form));
        }
        if self.person {
            let mut person = JsonObject::new();
            person.insert("processes".into(), json!(processes()));
            can.experimental = Some([("lighten/person".into(), person)].into());
        }
        let who = Implementation::new(ra_protocol::mcp::TERMINAL, env!("CARGO_PKG_VERSION"));
        ClientConfig::new(can, who)
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        let ElicitRequestParams::FormElicitationParams {
            requested_schema: form,
            ..
        } = request
        else {
            return Ok(ElicitResult::new(ElicitationAction::Cancel));
        };
        // A form with a field wants words, one without a yes or a no.
        let words = form.properties.keys().next().cloned();
        let pause = context.meta.get("lighten/asks") == Some(&json!("goes_on"));
        let yes_counts = context.meta.get("lighten/yes_counts") == Some(&json!(true));
        let prompt = match (words.is_some(), pause, yes_counts) {
            (true, ..) => "Your answer, here or on the screen: ",
            (_, true, true) => "Does it go on? n ends the task. Here or on the screen [y/n]: ",
            (_, true, false) => "n here ends the task. It goes on from the screen: ",
            (_, false, true) => "Yes or no, here or on the screen [y/n]: ",
            (_, false, false) => "n here is a no. Say yes on the screen: ",
        };
        let mut typed = self.typed.lock().await;
        let typed = typed.get_or_insert_with(lines);
        // What was typed before the question is no answer to it.
        forget_typed();
        while typed.try_recv().is_ok() {}
        loop {
            self.asks_on(Some(prompt));
            let line = tokio::select! {
                line = typed.recv() => line,
                () = context.ct.cancelled() => {
                    eprintln!();
                    None
                }
            };
            self.asks_on(None);
            // It was answered on the screen, or the input has ended: then that is where it stays.
            let Some(line) = line else {
                return Ok(ElicitResult::new(ElicitationAction::Cancel));
            };
            let line = line.trim();
            if let Some(field) = &words {
                if !line.is_empty() {
                    let mut said = JsonObject::new();
                    said.insert(field.clone(), json!(line));
                    let accepted = ElicitResult::new(ElicitationAction::Accept);
                    return Ok(accepted.with_content(Value::Object(said)));
                }
                continue;
            }
            match line.to_lowercase().as_str() {
                "y" | "yes" if yes_counts => {
                    return Ok(ElicitResult::new(ElicitationAction::Accept));
                }
                "y" | "yes" => eprintln!(
                    "    A yes counts only on the screen, unless you turn on \"Allow confirming in \
                     the terminal\" in the app: Settings, Advanced."
                ),
                "n" | "no" => return Ok(ElicitResult::new(ElicitationAction::Decline)),
                _ => {}
            }
        }
    }
}

/// The lines of the standard input as they are typed. A read of the terminal cannot be taken back,
/// so one thread does all of them.
fn lines() -> UnboundedReceiver<String> {
    let (typed, lines) = unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if typed.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

#[cfg(unix)]
fn forget_typed() {
    // SAFETY: it drops what the terminal holds for us to read, and touches no memory.
    unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) };
}

#[cfg(windows)]
fn forget_typed() {
    use windows_sys::Win32::System::Console::{
        FlushConsoleInputBuffer, GetStdHandle, STD_INPUT_HANDLE,
    };
    // SAFETY: as above.
    unsafe { FlushConsoleInputBuffer(GetStdHandle(STD_INPUT_HANDLE)) };
}

/// This process and those it was started from, up to the terminal's app: what is typed into that
/// app's window while a question is asked here is the answer, not the user taking the mouse and the
/// keyboard back, where the user lets a terminal answer for them.
fn processes() -> Vec<u32> {
    let mut chain = vec![std::process::id()];
    let parents: std::collections::HashMap<u32, u32> = parents().into_iter().collect();
    while let Some(parent) = parents.get(&chain[chain.len() - 1])
        && *parent > 1
        // Windows gives the number of a parent that has ended to another process.
        && !chain.contains(parent)
    {
        chain.push(*parent);
    }
    chain
}

#[cfg(windows)]
use ra_cli_agent::process::parents;

/// Every process with its parent's number.
#[cfg(unix)]
fn parents() -> Vec<(u32, u32)> {
    let listed = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output();
    let listed = listed.map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned());
    let listed = listed.unwrap_or_default();
    let of_a_line = |line: &str| {
        let mut ids = line.split_whitespace().map(str::parse);
        Some((ids.next()?.ok()?, ids.next()?.ok()?))
    };
    listed.lines().filter_map(of_a_line).collect()
}
