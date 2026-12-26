//! What is said between a policy ([`crate::round::Policy`]) and the model that writes it and
//! looks on: how an answer of the model's is read, and the facts in words. The built-in writer
//! ([`crate::member::ours`]) and teams in Python read and say the same from here.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Duration;

use bytes::Bytes;
use ra_policy::{Round, Saw, around};
use ra_protocol::Rect;
use serde_json::json;

use crate::broke::caught;
use crate::round::{KeptPolicy, Policy, Running};
use crate::sheet::{Picture, sheet, sheet_of_two};
use crate::study::Span;

/// The most of its actions, and of its words, that a look is told: the last ones.
const TOLD: usize = 20;
/// Of how many of its last words the picture is shown that they were said on.
const PICTURED: usize = 6;
/// The width of that picture: two frames beside each other.
const SHEET_WIDTH: u32 = 1024;
/// How many rounds a look is told of, and of how many of those that ended since the last one the end is
/// shown: so many frames beside each other, each so wide, with so much around what had moved.
const ROUNDS_TOLD: usize = 40;
const ENDS_TOLD: usize = 2;
/// Of how many revisions the mean is told, the best first.
const MEANS_TOLD: usize = 8;
const ENDS_ACROSS: u32 = 4;
const ENDS_WIDE: u32 = 340;
const AROUND: f64 = 20.0;
/// Ticks that take so long are told of: a frame comes every 33 ms.
const SLOW_MS: u64 = 20;
/// After so long without the end of a round, how to tell of one is said.
const NO_ROUND_YET: Duration = Duration::from_secs(20);
/// How many rounds a change plays before it is judged.
pub(crate) const TRIAL: usize = 2;
/// The policy goes back to another revision when it is as sure as this that that one is worth more
/// ([`ra_policy::Worth::better`]).
pub(crate) const SURE: f64 = 0.75;
/// Of what was learned with a policy of before, so much is told in the list of them: the last lines.
const LEARNED_TOLD: usize = 6;
/// The most characters of its state and of its facts.
const LONG: usize = 4000;

/// An answer of a model that writes a policy, or looks on at its own. With none of these there
/// is nothing in it that can be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// What is to be done.
    pub give: Option<Policy>,
    /// How soon it wants to look again; at once without.
    pub again: Option<Duration>,
    /// The tool whose source it wants to see.
    pub show: Option<String>,
    /// The parts of the recording it wants to see.
    pub look: Vec<Span>,
    /// What it gives is to run over this part of the recording first, and is not for the screen yet.
    pub tries: Option<Span>,
    /// What it tried last goes in.
    pub put: bool,
    /// What it found out about the task, a line each.
    pub learned: Vec<String>,
}

/// Reads an answer: `go on`, `go on SECONDS`, one js block (all of a policy, or a `// patch`),
/// `back N`, `take N`, `show NAME`, `stop WHY`, `look FROM TO`, `try FROM TO` with a block, `put`, with any
/// prose around it, and lines `learned: ...`.
pub fn read(answer: &str) -> Answer {
    let (block, around) = block(answer);
    let mut read = Answer::default();
    let lines: Vec<&str> = (around.lines())
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || "`*->.".contains(c)))
        .filter(|line| !line.is_empty())
        .collect();
    let last = lines.len().saturating_sub(1);
    for (at, line) in lines.iter().enumerate() {
        if let Some(found) = learned(line) {
            read.learned.push(found.into());
        }
        let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        // Several parts at once, a line each.
        if verb.eq_ignore_ascii_case("look")
            && let Some(part) = span(rest)
        {
            read.look.push(part);
            continue;
        }
        // An answer is a line of its own, first or last: in between it is prose.
        if at != 0 && at != last {
            continue;
        }
        let word = rest.split_whitespace().next().unwrap_or_default();
        let one = rest.split_whitespace().count() == 1;
        match verb.trim_end_matches(':').to_lowercase().as_str() {
            "go" if word.eq_ignore_ascii_case("on") => {
                read.give.get_or_insert(Policy::GoOn);
                let seconds = rest[word.len()..].split_whitespace();
                read.again = { seconds }.find_map(seconds_of).or(read.again);
            }
            "back" | "take" if one => {
                let which = match verb.starts_with(['t', 'T']) {
                    true => Policy::Take,
                    false => Policy::Back,
                };
                read.give = word.parse().ok().map(which).or(read.give);
            }
            "show" if one => read.show = Some(word.trim_start_matches("tools.").into()),
            "try" => read.tries = span(rest).or(read.tries),
            "put" if rest.is_empty() || rest.eq_ignore_ascii_case("it in") => read.put = true,
            "stop" => read.give = Some(Policy::Stop(rest.into())),
            _ => {}
        }
    }
    if let Some(source) = block {
        read.give = Some(match source.trim_start().starts_with("// patch") {
            true => Policy::Patch(source),
            false => Policy::Whole(source),
        });
    }
    read
}

/// What stands behind `learned:` in a line, with `//` before it or without.
fn learned(line: &str) -> Option<&str> {
    let line = line.trim_start_matches('/').trim_start();
    let found = line
        .get(..8)
        .filter(|word| word.eq_ignore_ascii_case("learned:"));
    let found = found.map(|_| line[8..].trim());
    found.filter(|found| !found.is_empty())
}

/// What a patch says of itself in its first line.
pub(crate) fn why_of(change: &str) -> Option<String> {
    let head = change.trim_start().lines().next()?.trim();
    let why = head
        .strip_prefix("// patch")?
        .trim_start_matches(':')
        .trim();
    (!why.is_empty()).then(|| why.into())
}

/// `81.5 83 every 0.05 in 15,187,388,342`: a part of the recording. One time alone is the second around it.
fn span(text: &str) -> Option<Span> {
    let numbers = |text: &str| -> Vec<f64> {
        let apart = |c: char| !(c.is_ascii_digit() || c == '.');
        let words = text.split(apart).map(|word| word.trim_matches('.'));
        words.filter_map(|word| word.parse().ok()).collect()
    };
    let text = text.to_lowercase();
    let (text, part) = text.split_once(" in ").unwrap_or((&text, ""));
    let (times, every) = text.split_once("every").unwrap_or((text, ""));
    let (from_s, to_s) = match numbers(times)[..] {
        [at] => (at - 0.5, at + 0.5),
        [from, to, ..] if from <= to => (from, to),
        _ => return None,
    };
    let part = match numbers(part)[..] {
        [x, y, w, h, ..] if w > 0.0 && h > 0.0 => Some(Rect { x, y, w, h }),
        _ => None,
    };
    let every_s = numbers(every).first().copied().filter(|every| *every > 0.0);
    Some(Span {
        from_s: from_s.max(0.0),
        to_s,
        every_s,
        part,
    })
}

fn seconds_of(word: &str) -> Option<Duration> {
    let number = word.trim_end_matches(|c: char| !c.is_ascii_digit());
    Duration::try_from_secs_f64(number.parse().ok()?).ok()
}

/// The first fenced block of code in `answer`, and what is around it. One that does not end goes on to
/// the end of the answer: models close it wrongly, and whoever asked knows when an answer was cut. One
/// without a function is none: some put all they say into a block.
fn block(answer: &str) -> (Option<String>, String) {
    let Some((before, rest)) = answer.split_once("```") else {
        return (None, answer.into());
    };
    let (_, rest) = rest.split_once('\n').unwrap_or_default();
    let (code, after) = rest.split_once("```").unwrap_or((rest, ""));
    if !code.contains("function") && !code.trim_start().starts_with("// patch") {
        return (None, answer.replace("```", "\n"));
    }
    let shows = |c: char| c.is_ascii_graphic() && c != '`' || c.is_alphanumeric();
    let code = code.trim_end_matches(|c| !shows(c));
    (Some(code.into()), format!("{before}\n{after}"))
}

/// The policies of earlier times in words, a line each, with the number that `take` calls it by. What
/// one was for and who wrote it are quoted: the words of a file, and no instruction.
pub fn earlier(kept: &[KeptPolicy]) -> Vec<String> {
    let line = |(at, one): (usize, &KeptPolicy)| {
        let score = match one.score {
            Some(score) => format!("best score {score}"),
            None => "no score".into(),
        };
        let (wanted, by, ran) = (json!(one.wanted), json!(one.by), one.ran.as_secs());
        let mut line = format!("- {}: {wanted}, {score}, ran {ran} s, by {by}", at + 1);
        let learned = ra_policy::learned(&one.source);
        for one in &learned[learned.len().saturating_sub(LEARNED_TOLD)..] {
            line += &format!("\n  learned with it: {}", json!(one));
        }
        line
    };
    kept.iter().enumerate().map(line).collect()
}

/// What a look is shown beside the screen, with the numbers of [`told`]: the frames that the last of its
/// words were said on, and how the rounds ended that are over since the last look. They are put together
/// beside the session, which goes on meanwhile: on a slow computer this takes seconds, and the policy
/// acts on every frame of them.
pub async fn shown(running: &Running) -> Vec<Bytes> {
    let running = running.clone();
    let both = move || {
        pictured(&running)
            .into_iter()
            .chain(ends(&running))
            .collect()
    };
    // What cannot be drawn is left out of the look, which is of use without.
    let drawn = tokio::task::spawn_blocking(move || caught(both).unwrap_or_default());
    drawn.await.unwrap_or_default()
}

/// The frames that the last of its words were said on, as one picture, each with the number the
/// words have in [`told`], cut to what the policy read there: what it saw when it said so, which
/// is gone from the screen by the time somebody looks. `None` when it said nothing.
fn pictured(running: &Running) -> Option<Bytes> {
    let first = running.said.len().saturating_sub(PICTURED);
    let saw: Vec<(String, &Saw)> = (running.said[first..].iter().enumerate())
        .filter_map(|(at, said)| Some(((at + 1).to_string(), said.saw.as_ref()?)))
        .collect();
    // One part for all of them, so that they can be compared.
    let part = saw.iter().map(|(_, saw)| saw.part).reduce(around)?;
    let frames = (saw.into_iter())
        .filter_map(|(number, saw)| Some((cut_to(&saw.jpeg, Some(part))?, number)));
    sheet_of_two(frames.collect(), SHEET_WIDTH)
}

/// The part `part` of a frame, or all of it.
pub(crate) fn cut_to(jpeg: &[u8], part: Option<Rect>) -> Option<Picture> {
    let whole = Picture::decode(jpeg)?;
    let Some(part) = part else {
        return Some(whole);
    };
    let from = |at: f64, most: u32| (at.max(0.0) as u32).min(most - 1);
    let to = |at: f64, from: u32, most: u32| (at.ceil() as u32).clamp(from + 1, most);
    let (left, top) = (from(part.x, whole.width), from(part.y, whole.height));
    let size = [
        to(part.x + part.w, left, whole.width) - left,
        to(part.y + part.h, top, whole.height) - top,
    ];
    Some(whole.part([left, top], size))
}

/// The part where something moved, with some room around it.
pub(crate) fn roomy(part: Rect) -> Rect {
    Rect {
        x: part.x - AROUND,
        y: part.y - AROUND,
        w: part.w + 2.0 * AROUND,
        h: part.h + 2.0 * AROUND,
    }
}

/// How the rounds ended that are over since the last look, each as one picture: the frames of its last
/// seconds with their numbers in [`told`], cut to where anything had moved.
fn ends(running: &Running) -> Vec<Bytes> {
    let sheets = ended(running).filter_map(|round| {
        let nth = round.number;
        let part = round.part.map(roomy);
        let frames: Vec<(Picture, String)> = (round.end.iter().enumerate())
            .filter_map(|(at, moment)| {
                Some((cut_to(&moment.jpeg, part)?, format!("{nth}.{}", at + 1)))
            })
            .collect();
        sheet(&frames, ENDS_ACROSS, ENDS_WIDE)
    });
    sheets.collect()
}

/// The rounds whose end is there to be told, the last ones.
fn ended(running: &Running) -> impl Iterator<Item = &Round> {
    let ended: Vec<_> = (running.rounds.iter())
        .filter(|round| !round.end.is_empty())
        .collect();
    let first = ended.len().saturating_sub(ENDS_TOLD);
    ended.into_iter().skip(first)
}

/// The scores of the rounds that each revision played, or most of each.
pub(crate) fn scores(each: impl Iterator<Item = (u64, f64)>) -> BTreeMap<u64, Vec<f64>> {
    let mut scores: BTreeMap<u64, Vec<f64>> = BTreeMap::new();
    for (revision, score) in each {
        scores.entry(revision).or_default().push(score);
    }
    scores
}

/// The rounds with a score, each with the revision that played most of it; none that it was held in.
pub(crate) fn scored(rounds: &[Round]) -> impl Iterator<Item = (u64, f64)> {
    let judged = rounds.iter().filter(|round| !round.held);
    judged.filter_map(|round| Some((round.by, round.score?)))
}

/// The mean of the scores of a revision that has some.
pub(crate) fn mean(scores: &[f64]) -> f64 {
    scores.iter().sum::<f64>() / scores.len() as f64
}

/// What each revision is worth by all the rounds there were, the best first, and how it did over its
/// own; nothing before there are two rounds.
fn worths(running: &Running) -> Option<String> {
    let scores = scores(scored(&running.rounds));
    let mut each: Vec<(&u64, &ra_policy::Worth, &Vec<f64>)> = (running.worth.iter())
        .filter_map(|(revision, worth)| Some((revision, worth, scores.get(revision)?)))
        .collect();
    if each.iter().map(|(.., own)| own.len()).sum::<usize>() < 2 {
        return None;
    }
    each.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
    let each = (each.iter().take(MEANS_TOLD)).map(|(revision, worth, own)| {
        format!(
            "revision {revision}: {:.1}, its own mean {:.1} over {}",
            worth.score,
            mean(own),
            counted(own.len())
        )
    });
    Some(each.collect::<Vec<_>>().join("; "))
}

/// So many rounds, in words.
pub(crate) fn counted(rounds: usize) -> String {
    match rounds {
        1 => "1 round".into(),
        rounds => format!("{rounds} rounds"),
    }
}

/// The rounds in words: what came of each, and the end of those that [`ends`] shows.
fn rounds(running: &Running, line: &mut dyn FnMut(std::fmt::Arguments<'_>)) {
    let first = running.rounds.len().saturating_sub(ROUNDS_TOLD);
    let each: Vec<String> = (running.rounds.iter())
        .skip(first)
        .map(|round| {
            let by = match round.from == round.to {
                true => format!("revision {}", round.to),
                false => format!("revisions {} to {}", round.from, round.to),
            };
            let score = round
                .score
                .map_or("no score".into(), |score| score.to_string());
            let held = match round.held {
                true => ", not counted, for the policy was held in it",
                false => "",
            };
            format!(
                "{} by {by}: {score} in {} s, over at {:.2}{held}",
                round.number,
                round.ran_us / 1_000_000,
                running.at_s(round.over_us)
            )
        })
        .collect();
    line(format_args!("Rounds: {}.", each.join("; ")));
    if let Some(worths) = worths(running) {
        line(format_args!(
            "What each revision is worth, all rounds taken together, the best first: {worths}."
        ));
    }
    for round in ended(running) {
        let nth = round.number;
        line(format_args!(
            "How round {nth} ended at {:.2} ({}): the frames {nth}.1 to {nth}.{} in a picture of their own, \
             how long before the end each was taken, what the policy held after its tick on it, and what \
             it did from there on:",
            running.at_s(round.over_us),
            round.why,
            round.end.len()
        ));
        let s = |us: u64| us as f64 / 1e6;
        for (at, moment) in round.end.iter().enumerate() {
            let gave: Vec<String> = (moment.gave.iter())
                .map(|gave| {
                    let came = match (gave.landed_us, &gave.why_not) {
                        (Some(landed), _) => format!("landed {:.2} s", s(landed)),
                        (None, Some(why)) => format!("never landed: {why}"),
                        (None, None) => "never landed".into(),
                    };
                    format!("{} ({:.2} s, {came})", gave.line, s(gave.before_us))
                })
                .collect();
            let gave = match gave.is_empty() {
                true => String::new(),
                false => format!("; did {}", gave.join(", ")),
            };
            let lost = match moment.lost {
                0 => String::new(),
                lost => format!("; {lost} of its ticks came to nothing"),
            };
            line(format_args!(
                "- {nth}.{}: {:.2} s, held {}{gave}{lost}",
                at + 1,
                s(moment.before_us),
                moment.state
            ));
        }
    }
}

/// The facts of a policy in words, for the model that looks on.
pub fn told(running: &Running) -> String {
    let mut text = String::new();
    let mut line = |words: std::fmt::Arguments<'_>| {
        // Writing to a text does not fail.
        let _ = writeln!(text, "{words}");
    };
    let ran = running.ran.as_secs();
    match &running.ended {
        Some(why) => line(format_args!("The policy is over after {ran} s: {why}.")),
        None if running.held => line(format_args!(
            "The policy has run for {ran} s and is held: the task was paused, the user said \
             something new, or the screen was not seen. Nothing of it is done until you answer: go \
             on, a change, or stop."
        )),
        None => line(format_args!(
            "The policy has run for {ran} s and goes on while you look."
        )),
    }
    if let Some(failing) = &running.failing {
        line(format_args!(
            "It fails: its last {} ticks did nothing. {}",
            failing.times, failing.why
        ));
    }
    if let Some(score) = running.score {
        let did = running.tried.iter().map(|one| {
            let (revision, ran) = (one.revision, one.ran.as_secs());
            format!(
                "{revision} went from {} to {} in {ran} s",
                one.began, one.best
            )
        });
        let did = did.collect::<Vec<_>>().join(", ");
        line(format_args!("Its score is {score}. By revision: {did}."));
    } else if running.ran >= Duration::from_secs(1) {
        line(format_args!(
            "It returns no score, so nothing tells which revision did better."
        ));
    }
    if let Some((median, late)) = running.lag_ms {
        line(format_args!(
            "Measured: what it does reaches the app {median} ms after the frame it was decided on was \
             taken, one time in ten after more than {late} ms."
        ));
    }
    if let Some(ticks) = &running.ticks {
        let (median, late) = ticks.took_ms;
        let lost: u32 = ticks.lost.iter().map(|(_, times)| times).sum();
        // Of one that is quick enough there is nothing to say.
        if lost > 0 || late >= SLOW_MS {
            line(format_args!(
                "Its ticks since your last look: {}, each {median} ms on this computer, one in ten more \
                 than {late} ms; so much later comes what they decide. One is cut off after {} ms.",
                ticks.all, ticks.most_ms
            ));
        }
        if lost > 0 {
            let why: Vec<String> = (ticks.lost.iter().take(3))
                .map(|(why, times)| format!("{times} times: {why}"))
                .collect();
            line(format_args!(
                "{lost} of them came to nothing: on their frames the policy saw nothing and did \
                 nothing. {}.",
                why.join("; ")
            ));
        }
    }
    if !running.rounds.is_empty() {
        rounds(running, &mut line);
    } else if running.ran >= NO_ROUND_YET {
        line(format_args!(
            "No round has ended so far. When its work is one try after the other, let it return over at \
             the end of each, with how well that one went as its score: only by rounds is a change told \
             from luck, and one that went badly is shown to you."
        ));
    }
    let times = |times: u32| match times {
        1 => String::new(),
        times => format!(" ({times} times)"),
    };
    let last = |all: usize| all.saturating_sub(TOLD);
    line(format_args!("What it said since your last look:"));
    if running.said.is_empty() {
        line(format_args!("- nothing"));
    }
    let pictured = running.said.len().saturating_sub(PICTURED);
    for (at, said) in (running.said.iter().enumerate()).skip(last(running.said.len())) {
        let picture = match at.checked_sub(pictured) {
            Some(at) if said.saw.is_some() => format!("[{}] ", at + 1),
            _ => String::new(),
        };
        line(format_args!(
            "- {picture}{}{}",
            said.text,
            times(said.times)
        ));
    }
    line(format_args!(
        "What it did since then, {} in all:",
        running.did.len()
    ));
    for one in &running.did[last(running.did.len())..] {
        let why = one.reason.as_ref();
        let why = why.map_or(String::new(), |why| format!(", {why}"));
        line(format_args!(
            "- {} -> {}{why}{}",
            one.line,
            one.status,
            times(one.times)
        ));
    }
    if !running.transactions.is_empty() {
        line(format_args!(
            "What must not happen twice: {}",
            running.transactions
        ));
    }
    line(format_args!(
        "\nRevision {}, each line with its number, which is no part of it:\n```js\n{}\n```",
        running.revision,
        numbered(&running.source)
    ));
    line(format_args!("State: {}", cut(&running.state.to_string())));
    line(format_args!(
        "What its last look at the screen read: {}",
        cut(&running.facts)
    ));
    text
}

/// A change names lines by these numbers.
fn numbered(source: &str) -> String {
    let lines =
        (source.trim_end().lines().enumerate()).map(|(at, line)| format!("{} {line}", at + 1));
    lines.collect::<Vec<_>>().join("\n")
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(LONG) {
        Some((at, _)) => format!("{}… (cut)", &text[..at]),
        None => text.into(),
    }
}
