//! Letting go of what the agent holds when this program crashes or is killed: the server keeps a key down
//! that nobody lets go of. A second program, this one's file started anew, is told what goes down and comes
//! up; once the first is gone, it lets go of the rest. The Mac app has the same in
//! `realtime-agent-mac/Sources/Input/LetGo.swift`.

use std::io::{BufRead, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};

use super::input::{Event, give_back};

/// How this program is told to be the helper.
pub const FLAG: &str = "--let-go";

pub struct LetGo {
    child: Child,
    line: Option<ChildStdin>,
}

fn said(event: &Event) -> Option<String> {
    let (kind, number, down) = match event {
        Event::Move => return None,
        Event::Button { number, down } => ("button", number, down),
        Event::Key { code, down } => ("key", code, down),
    };
    Some(format!(
        "{kind} {number} {}\n",
        if *down { "down" } else { "up" }
    ))
}

impl LetGo {
    pub fn start() -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut child = Command::new(program)
            .arg(FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            // What ends this program from a terminal ends its whole group.
            .process_group(0)
            .spawn()
            .map_err(|error| {
                format!("the helper that lets go of the keys did not start: {error}")
            })?;
        let line = child.stdin.take();
        Ok(Self { child, line })
    }

    fn tell(&mut self, text: &str) -> Result<(), String> {
        let line = self.line.as_mut().expect("it is there until it is dropped");
        let told = line.write_all(text.as_bytes());
        told.map_err(|error| format!("the helper that lets go of the keys is gone: {error}"))
    }

    pub fn note(&mut self, events: &[&Event]) -> Result<(), String> {
        let text: String = events.iter().filter_map(|event| said(event)).collect();
        match text.is_empty() {
            true => Ok(()),
            false => self.tell(&text),
        }
    }

    /// A key without a meaning is given one.
    pub fn lent(&mut self, code: u8) -> Result<(), String> {
        self.tell(&format!("lent {code}\n"))
    }
}

impl Drop for LetGo {
    fn drop(&mut self) {
        self.line = None;
        let _ = self.child.wait();
    }
}

/// What is still down, and the keys that were lent a meaning, after all these lines.
pub fn left(lines: impl Iterator<Item = String>) -> (Vec<Event>, Vec<u8>) {
    let (mut down, mut lent) = (Vec::new(), Vec::new());
    for line in lines {
        let words: Vec<&str> = line.split(' ').collect();
        let number = |at: usize| words.get(at).and_then(|word| word.parse::<u8>().ok());
        let Some(number) = number(1) else { continue };
        let of = |down: bool| match words[0] {
            "button" => Event::Button { number, down },
            _ => Event::Key { code: number, down },
        };
        match (words[0], words.get(2)) {
            ("lent", _) => lent.push(number),
            (_, Some(&"down")) => down.push(of(true)),
            _ => down.retain(|one| *one != of(true)),
        }
    }
    (down, lent)
}

/// The helper itself: it waits until the other program is gone.
pub fn run() -> ExitCode {
    let lines = std::io::stdin().lock().lines().map_while(Result::ok);
    let (down, lent) = left(lines);
    if down.is_empty() && lent.is_empty() {
        return ExitCode::SUCCESS;
    }
    match give_back(&down, &lent) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("Lighten: keys may still be down: {why}");
            ExitCode::FAILURE
        }
    }
}
