//! What an agent is told of those of its replies in this task that are no longer told whole
//! ([`crate::Config::history_replies`]): a line for each, from the first on. Without them it does
//! over again what it did at the beginning: puts a second coffee maker into the cart twenty replies
//! later, or copies again a file that it had copied.
//!
//! A line says what was carried out and what came of it. A wait, a look and a command that was not
//! carried out leave the screen as it was: they are not in it, and a reply of such alone has none.

use std::fmt::Write;

use crate::session::Session;
use crate::session::action::effect::RAN_ON;
use crate::session::members::info::Known;
use crate::session::task::earlier::cut;

/// How much of a command, of what came of a reply, and of all its commands goes into a line, in
/// characters.
const COMMAND: usize = 70;
const CAME: usize = 70;
const COMMANDS: usize = 200;

/// The replies that are told in a line each.
#[derive(Clone, Default)]
pub(in crate::session) struct InLines {
    /// How many replies there are.
    replies: usize,
    /// A line for each that did something, with its number.
    lines: Vec<(usize, String)>,
}

impl InLines {
    /// One more, the oldest first, with its line ([`Session::line_of`]).
    pub(in crate::session) fn add(&mut self, line: Option<String>) {
        self.replies += 1;
        let number = self.replies;
        self.lines.extend(line.map(|line| (number, line)));
    }

    /// What goes before the replies that are told whole; empty when there is nothing to tell.
    pub(in crate::session) fn told(&self) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let mut text = "What you did in this task before the replies below, one line a reply, \
                        oldest first; points are of then:\n"
            .to_string();
        for (number, line) in &self.lines {
            writeln!(text, "  {number}. {line}").expect("a String takes all");
        }
        text.push('\n');
        text
    }
}

/// How many of an agent's newest replies are told whole when it has given `replies`: all up to
/// `most`. Past it the older half goes at once, not one at a time: until the next cut every request
/// begins as the one before it did, and that beginning is what a provider's prompt cache serves.
pub(in crate::session) fn whole(replies: usize, most: usize) -> usize {
    let half = most / 2 + 1;
    replies - replies.saturating_sub(most).div_ceil(half) * half
}

impl Session {
    /// A reply in a line, from its commands as they were written and what is known of each.
    pub(in crate::session) fn line_of(
        &self,
        steps: impl Iterator<Item = (String, Known)>,
    ) -> Option<String> {
        let hides = self.records.passwords();
        let (mut commands, mut came) = (String::new(), None);
        for (line, known) in steps.filter(|(_, known)| known.acted) {
            if !commands.is_empty() {
                commands.push_str("; ");
            }
            let line = ra_commands::unnumbered(&hides.without(&line));
            commands.push_str(&cut(&line, COMMAND));
            if known.changed.is_some() && known.text != RAN_ON {
                came = Some(known.text);
            }
        }
        if commands.is_empty() {
            return None;
        }
        let commands = cut(&commands, COMMANDS);
        let line = match came {
            Some(came) => format!("{commands} -> {}", cut(&hides.without(&came), CAME)),
            None => commands,
        };
        Some(line.replace('\n', " "))
    }
}
