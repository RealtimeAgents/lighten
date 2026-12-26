//! The lines with which the model that acts hands work to a command-line agent, says more to it,
//! waits for it and ends it. [`parse`] reads one; the core knows the agents and the jobs.

use crate::goals::first_word;
use crate::{LONGEST_WAIT_MS, ParseError, longest, milliseconds, split_description};

/// The lines, as the instructions state them when the user has set up such an agent.
pub const GRAMMAR: &str = "\
  job NAME: WORK      hand WORK, in words on this one line, to the command-line agent NAME; the job gets a number
  job N: MORE         tell job N more while it runs; it reads that when it is through with what it was told before
  job N wait          look again when job N is over; lets go of the mouse and the keyboard meanwhile; the reply's last line, without actions before it
  job N stop          end job N now";

/// Beside [`GRAMMAR`] where there is an agent that works in a folder.
pub const IN_FOLDER: &str =
    "  job NAME in FOLDER: WORK   the same in another folder than its usual one, from / or ~";

/// What a line does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// A new job for the agent of this name, in its usual folder or in the one the line says.
    Give {
        to: String,
        folder: Option<String>,
        work: String,
    },
    More {
        job: u64,
        text: String,
    },
    Wait {
        job: u64,
        ms: u32,
    },
    Stop {
        job: u64,
    },
}

/// Whether the colon at `at` is the one after a drive's letter, as in `C:\Users`.
fn is_a_drive_s(text: &str, at: usize) -> bool {
    let mut before = text[..at].chars().rev();
    before
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic())
        && before.next().is_none_or(|c| !c.is_alphanumeric())
        && text[at + 1..].starts_with('\\')
}

/// Reads a line that is about a job ([`crate::Family::Jobs`]).
pub fn parse(line: &str) -> Result<Order, ParseError> {
    let (_, rest) = first_word(split_description(line).1);
    // A model that writes Chinese writes the full-width colon.
    let told = rest
        .match_indices([':', '：'])
        .find(|(at, _)| !is_a_drive_s(rest, *at))
        .map(|(at, colon)| (rest[..at].trim(), rest[at + colon.len()..].trim()));
    if let Some((whom, words)) = told
        && !whom.is_empty()
    {
        let job = whom.parse().ok();
        if words.is_empty() {
            return Err(ParseError(match job {
                Some(_) => "write: job N: MORE".into(),
                None => "write: job NAME: WORK".into(),
            }));
        }
        let words = words.to_string();
        return Ok(match job {
            Some(job) => Order::More { job, text: words },
            None => {
                let (to, folder) = match whom.split_once(" in ") {
                    Some((to, folder)) => (to.trim_end(), Some(folder)),
                    None => (whom, None),
                };
                Order::Give {
                    to: to.to_string(),
                    folder: folder.map(|folder| folder.trim().trim_matches(['"', '\'']).into()),
                    work: words,
                }
            }
        });
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    let numbered = match words.as_slice() {
        [job, rest @ ..] => job.parse().ok().map(|job| (job, rest)),
        [] => None,
    };
    match numbered {
        Some((job, ["stop"])) => Ok(Order::Stop { job }),
        Some((job, ["wait"])) => Ok(Order::Wait {
            job,
            ms: LONGEST_WAIT_MS,
        }),
        // The instructions do not mention a time: models that were asked for one kept writing one second.
        Some((job, ["wait", ms])) => Ok(Order::Wait {
            job,
            ms: longest(milliseconds(ms)?)?,
        }),
        _ => Err(ParseError(
            "write: job NAME: WORK, job N: MORE, job N wait, or job N stop".into(),
        )),
    }
}
