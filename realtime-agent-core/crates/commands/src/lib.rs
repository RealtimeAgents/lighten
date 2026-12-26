//! The text a model writes to act: one command a line, read as the reply streams in.
//!
//! [`Lines`] cuts the stream into lines the moment each is complete; [`what_is`] says which of them
//! are commands, and of what family; [`parse`] turns a common one into a [`Command`], and the other
//! families have parsers of their own. [`GRAMMAR`] is the description given to the model.

pub mod goals;
pub mod jobs;
pub mod memory;
pub mod page;
mod table;

use std::borrow::Cow;

use ra_protocol::{Action, Button, Point, Rect, keys};
use unicode_segmentation::UnicodeSegmentation;

pub use table::{COMMANDS, Entry, Family, Line, Where, goes, what_is, word_of};

/// The commands, as the system prompt states them. Every example line in it parses.
pub const GRAMMAR: &str = "\
Write one command a line. A line runs as soon as it is complete.
  (WHAT) ACTION        what the action acts on; at a point, the control's label and kind: (Search button) click 494 213
  ACTION #N \"NAME\"     in place of X Y, the control numbered N in the list, with its name as listed: click #12 \"Pause\"    right #7 \"Report.pdf\"    scroll #9 \"Results\" down 5
  type #N \"NAME\" TEXT  type TEXT into that control, in place of what a box of one line holds: type #5 \"Search\" weather in Austin\\n
  find \"WORDS\"         look for controls by name in the whole window, also where it is scrolled out of sight; they come back numbered: find \"Privacy policy\"
  click X Y            left click; add `with KEYS` to hold keys: click 40 12 with cmd+shift
  double X Y           double click        triple X Y    triple click
  right X Y            right click         middle X Y    middle click
  move X Y             move the pointer; hover X Y is the same
  drag X1 Y1 X2 Y2     press at the first point, release at the second
  scroll X Y DIR N     DIR is up, down, left or right; N lines (3 when left out)
  mousedown X Y        press and keep the left button down        mouseup X Y    let it go
  type TEXT            type the rest of the line; write \\n for Enter, \\t for Tab, \\\\ for a backslash
  press KEYS           press keys together: press cmd+l    press enter    press tab x3
  keydown KEYS         keep keys down      keyup KEYS    let them go
  hold KEYS MS         keep keys down for MS milliseconds
  wait MS              do nothing for MS milliseconds
  wait MS still        look again once the screen stops changing; after MS, or a few seconds, anyway
  wait MS for TEXT     look again once a control or the window title shows TEXT, MS at most
  release              let go of every key and button
  zoom X Y W H         see the part of the screen whose top left corner is X Y, W wide and H
                       high, at the screen's full resolution: zoom 400 300 200 100
  open TARGET          open an app by its name or bundle id, a folder or file by its path from /
                       or ~, or a web page by its http or https URL:
                       open Notes    open ~/Documents/plan.pdf    open https://example.com
  open in APP TARGET   open a file, folder or web page in that app: open in Safari https://example.com
  confirm TEXT         ask the user to allow the next command; write it before a command that
                       sends, buys, deletes or cannot be undone
  say TEXT             show the user a short remark while you work
  ask TEXT             ask the user and wait for the answer
  remember TEXT        keep TEXT for the rest of the task: it comes with every screenshot
  recent               the frames of the last 10 s that changed much, as one picture: what flashed by
  note NAME: TEXT      send TEXT to the agent called NAME
  handover NAME        let the agent called NAME act in your place
  policy TEXT          have a policy written that acts for you from here on; TEXT says what it should do
  done TEXT            the task is finished; TEXT, and the lines after it, are your answer to the user
  fail TEXT            the task cannot be finished; TEXT says why
Keys: cmd ctrl alt shift fn enter tab esc space delete backspace forwarddelete up down left right
home end pageup pagedown f1 to f12 volumeup volumedown mute playpause nexttrack previoustrack
brightnessup brightnessdown, or one character. Join keys with +.";

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// An action for the shell, its points already in the frame's pixels.
    Act(Action),
    /// An action at a control named by its number, which whoever knows the list looks up.
    Numbered {
        target: Target,
        act: Pointed,
    },
    /// Look for controls of this name in the whole window, also out of sight.
    Find(String),
    /// The next action needs the user's yes; the text is what the user is asked.
    Confirm(String),
    Say(String),
    Ask(String),
    /// A note the task keeps for its later requests.
    Remember(String),
    /// The frames of the last seconds that changed much, as one picture: what flashed by
    /// between two looks.
    Recent,
    Note {
        to: String,
        text: String,
    },
    /// Give the right to act to another agent.
    Handover(String),
    /// Have a policy written that acts for the agent from here on, where code policies are
    /// configured: the text says what it should do.
    Policy(String),
    /// A close-up of this rectangle of the screen, at the screen's full resolution, in the
    /// frame's pixels and cut to the frame.
    Zoom(Rect),
    /// Look again, without asking the model in between, once the condition holds or `ms` have
    /// passed, whichever comes first.
    WaitUntil {
        ms: u32,
        until: Until,
    },
    Done(String),
    Fail(String),
}

/// A control by its number in the list the model was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub number: u32,
    /// The name written beside the number, which checks it.
    pub name: Option<String>,
}

/// What an action at a point does, before the point is known.
#[derive(Debug, Clone, PartialEq)]
pub enum Pointed {
    Click {
        button: Button,
        count: u8,
        modifiers: Vec<String>,
    },
    Move,
    MouseDown,
    MouseUp,
    /// In lines: positive is right and down.
    Scroll {
        dx: f64,
        dy: f64,
    },
}

impl Pointed {
    /// The action, at this point of the frame.
    pub fn at(self, at: Point) -> Action {
        match self {
            Self::Click {
                button,
                count,
                modifiers,
            } => Action::Click {
                at: Some(at),
                button,
                count,
                modifiers,
            },
            Self::Move => Action::Move { to: at },
            Self::MouseDown => Action::MouseDown {
                at: Some(at),
                button: Button::Left,
            },
            Self::MouseUp => Action::MouseUp {
                at: Some(at),
                button: Button::Left,
            },
            Self::Scroll { dx, dy } => Action::Scroll {
                at: Some(at),
                dx,
                dy,
                modifiers: Vec::new(),
            },
        }
    }
}

/// What a conditional `wait` waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Until {
    /// Nothing on the screen changes for a while.
    Still,
    /// This text shows in a control of the front window or in its title.
    Shows(String),
    /// This job of a command-line agent is over ([`jobs`]).
    JobOver(u64),
}

/// The longest a conditional `wait` waits: a longer one is a persistent task's `watch`.
pub const LONGEST_WAIT_MS: u32 = 600_000;

/// Why a line is not a command, in words the model can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

/// How the model writes points, and the picture they are points of: a frame, or a part of one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub points: Points,
    /// The picture's width and height, in pixels of the frame.
    pub image: [u32; 2],
    /// Where its top left corner is on the frame: `[0, 0]` for all of it.
    pub from: Point,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Points {
    /// Pixels of the frame.
    Pixels,
    /// 0 to this number on each axis, whatever the frame's size: Gemini models write 0 to 1000.
    Scale(f64),
    /// Pixels of the frame as the model's own preprocessing resized it, each side to the nearest
    /// multiple of this number.
    MultipleOf(u32),
    /// Pixels of a screen of one size, whatever the frame's.
    Fixed {
        /// The size the model is told its picture has.
        told: [u32; 2],
        /// The size the whole picture has in the points it writes.
        spans: [u32; 2],
    },
}

impl Points {
    /// How wide and high a frame of `image` pixels is in the points the model writes.
    pub fn extent(self, image: [u32; 2]) -> [f64; 2] {
        match self {
            Points::Pixels => image.map(f64::from),
            Points::Scale(scale) => [scale, scale],
            Points::MultipleOf(number) => image.map(|side| {
                let number = f64::from(number);
                // Halves go to the even multiple, as in the preprocessing these models share.
                (f64::from(side) / number).round_ties_even() * number
            }),
            Points::Fixed { spans, .. } => spans.map(f64::from),
        }
    }

    /// The size, in pixels, the model is told a frame of `image` pixels has.
    pub fn told(self, image: [u32; 2]) -> [u32; 2] {
        match self {
            Points::Fixed { told, .. } => told,
            _ => image,
        }
    }
}

impl Space {
    /// A rectangle in the model's coordinates, mapped and clipped exactly as for a zoom.
    pub fn region(&self, words: &[&str]) -> Result<Rect, ParseError> {
        let (at, after) = point_then(words, self)?;
        match after {
            [w, h] => self.rect(at, number(w)?, number(h)?),
            _ => Err(ParseError("a region is X Y W H".into())),
        }
    }

    fn point(&self, x: f64, y: f64) -> Result<Point, ParseError> {
        let [width, height] = self.image.map(f64::from);
        let [limit_x, limit_y] = self.points.extent(self.image);
        if !(0.0..=limit_x).contains(&x) || !(0.0..=limit_y).contains(&y) {
            return Err(ParseError(format!(
                "the point {x} {y} is outside the screenshot: x is 0 to {limit_x}, y is 0 to {limit_y}"
            )));
        }
        // The far edge is written as the width itself (`1024` of 1024 pixels, `1000` of a scale):
        // the last pixel is meant, not the first one of whatever lies beyond the image.
        Ok([
            self.from[0] + (x / limit_x * width).min(width - 1.0),
            self.from[1] + (y / limit_y * height).min(height - 1.0),
        ])
    }

    /// A point of the frame, in its pixels, as the model writes it.
    fn written(&self, at: Point) -> [f64; 2] {
        let extent = self.points.extent(self.image);
        [0, 1].map(|k| (at[k] - self.from[k]) * extent[k] / f64::from(self.image[k]))
    }

    /// Two numbers of the model's, no longer than it writes them: a whole number where a side is
    /// hundreds of them long.
    fn short(&self, [x, y]: [f64; 2]) -> [String; 2] {
        let [long_x, long_y] = self.points.extent(self.image);
        [(x, long_x), (y, long_y)].map(|(value, long)| {
            let places = (3.0 - long.log10().ceil()).max(0.0);
            let tens = 10f64.powf(places);
            ((value * tens).round() / tens).to_string()
        })
    }

    /// The rectangle whose top left corner is `at` (already in the frame's pixels), `w` wide and
    /// `h` high as the model writes sizes, in the frame's pixels and cut where it runs past the
    /// picture's edge.
    fn rect(&self, [left, top]: Point, w: f64, h: f64) -> Result<Rect, ParseError> {
        if w <= 0.0 || h <= 0.0 {
            return Err(ParseError(format!(
                "W and H are the width and the height, above 0: {w} {h}"
            )));
        }
        let [width, height] = self.image.map(f64::from);
        let [extent_x, extent_y] = self.points.extent(self.image);
        Ok(Rect {
            x: left,
            y: top,
            w: (w * (width / extent_x)).min(self.from[0] + width - left),
            h: (h * (height / extent_y)).min(self.from[1] + height - top),
        })
    }
}

/// Cuts streamed text into lines.
#[derive(Debug, Default)]
pub struct Lines {
    pending: String,
}

impl Lines {
    /// Adds a piece of the reply and returns the lines it completed, without their line ends.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.pending.push_str(delta);
        let mut lines = Vec::new();
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            lines.push(line.trim_end_matches(['\n', '\r']).to_string());
        }
        lines
    }

    /// The last line when the reply ended without a line end.
    pub fn finish(self) -> Option<String> {
        (!self.pending.is_empty()).then_some(self.pending)
    }

    /// The line still being written, when it is a `type` with `least` characters of text or more
    /// that are sure: whatever is written next, the text of the whole line begins with the text of
    /// this one. So it stops before its last character, which a code point after it may still
    /// change (an accent, the next person of a family emoji), and before an escape that is not whole.
    pub fn begun(&self, least: usize) -> Option<&str> {
        let line = self.pending.trim_end_matches('\r');
        let text = match into_control(line) {
            Some((.., text)) => text,
            None => {
                let (verb, text) = split_description(line).1.split_once(char::is_whitespace)?;
                verb.eq_ignore_ascii_case("type").then_some(text)?
            }
        };
        // It may still become a control's number and name.
        if text.trim_start().starts_with('#') {
            return None;
        }
        let (last, _) = text.grapheme_indices(true).next_back()?;
        let mut sure = &text[..last];
        let backslashes = sure.len() - sure.trim_end_matches('\\').len();
        if backslashes % 2 == 1 {
            sure = &sure[..sure.len() - 1];
        }
        (unescape(sure).chars().count() >= least)
            .then(|| &line[..line.len() - text.len() + sure.len()])
    }

    /// Takes the click on the control off a `type #5 "Search" TEXT` that is still being written,
    /// as [`lines_of`] does of a whole one: `type TEXT` is left.
    pub fn take_click(&mut self) -> Option<String> {
        let [click, text] = lines_of(&self.pending).try_into().ok()?;
        self.pending = text;
        Some(click)
    }
}

/// Reads a common command ([`Family::Common`]); a word that is none of theirs is an error, which
/// names them. A blank line and a code-fence line are no command. The description a line may begin
/// with ([`split_description`]) is left out: it never changes the command.
pub fn parse(line: &str, space: &Space) -> Result<Option<Command>, ParseError> {
    let line = line.trim_start();
    if line.trim_end().is_empty() || line.starts_with("```") {
        return Ok(None);
    }
    let (_, line) = split_description(line);
    if line.trim_end().is_empty() {
        return Err(ParseError(
            "write the command after the words in brackets, on the same line: \
             (Search button) click 494 213"
                .into(),
        ));
    }
    let (verb, rest) = line
        .split_once(char::is_whitespace)
        .unwrap_or((line.trim_end(), ""));
    let words: Vec<&str> = rest.split_whitespace().collect();
    let text = || rest.trim_end().to_string();
    let command = match verb.to_ascii_lowercase().as_str() {
        verb if POINTING.contains(&verb) => match control_then(rest) {
            Some(control) => {
                let (number, name, after) = control?;
                let after: Vec<&str> = after.split_whitespace().collect();
                let act = pointed(verb, &after).map_err(|error| match (&name, &after[..]) {
                    (None, [word, ..]) => ParseError(format!(
                        "`{word}` is not expected after the number: the control's name goes in \
                         quotes, {EXAMPLE}"
                    )),
                    _ => error,
                })?;
                let name = name.filter(|name| !name.trim().is_empty());
                Command::Numbered {
                    target: Target { number, name },
                    act,
                }
            }
            None => {
                let (at, after) = point_then(&words, space)?;
                Command::Act(pointed(verb, after)?.at(at))
            }
        },
        "find" => {
            let written = rest.trim();
            let words = match written.strip_prefix('"').map(quoted) {
                Some(Some((words, ""))) => words,
                _ => written.to_string(),
            };
            if words.trim().is_empty() {
                return Err(ParseError(
                    "write the name to look for: find \"WORDS\"".into(),
                ));
            }
            Command::Find(words)
        }
        "drag" => {
            let (from, after) = point_then(&words, space)?;
            let to = only_point(after, space)?;
            Command::Act(Action::Drag {
                from: Some(from),
                to,
                button: Button::Left,
                modifiers: Vec::new(),
            })
        }
        "type" => {
            // The text is the rest of the line as written: its own spaces count.
            let written = rest.strip_suffix('\r').unwrap_or(rest);
            if written.is_empty() {
                return Err(ParseError("`type` needs the text to type".into()));
            }
            // With a text after the name, [`lines_of`] made two lines of it.
            if let Some(Ok((_, Some(_), after))) = control_then(written)
                && after.trim().is_empty()
            {
                return Err(ParseError(
                    "after the control write the text to type: type #5 \"Search\" TEXT".into(),
                ));
            }
            Command::Act(Action::Type {
                text: unescape(written),
            })
        }
        "press" => match words.as_slice() {
            [keys] => Command::Act(Action::Key {
                keys: pressed(keys)?,
                repeat: 1,
            }),
            [keys, times] => {
                let repeat = times
                    .strip_prefix('x')
                    .and_then(|count| count.parse::<u32>().ok())
                    .filter(|count| (1..=100).contains(count))
                    .ok_or_else(|| {
                        ParseError(format!("`{times}` is not a count: write x1 to x100"))
                    })?;
                Command::Act(Action::Key {
                    keys: pressed(keys)?,
                    repeat,
                })
            }
            _ => return Err(ParseError("write: press KEYS, or press KEYS x3".into())),
        },
        "keydown" => Command::Act(Action::KeyDown {
            keys: only_keys(&words)?,
        }),
        "keyup" => Command::Act(Action::KeyUp {
            keys: only_keys(&words)?,
        }),
        "hold" => match words.as_slice() {
            [keys, ms] => Command::Act(Action::HoldKey {
                keys: held(keys)?,
                duration_ms: milliseconds(ms)?,
            }),
            _ => return Err(ParseError("write: hold KEYS MS".into())),
        },
        "wait" => match words.as_slice() {
            [ms] => Command::Act(Action::Wait {
                ms: milliseconds(ms)?,
            }),
            [ms, "still"] => Command::WaitUntil {
                ms: longest(milliseconds(ms)?)?,
                until: Until::Still,
            },
            [ms, "for", ..] => {
                // The text is the rest of the line after `for`, as written, without the quotes
                // that a model puts around all of it.
                let text = rest
                    .trim_start()
                    .strip_prefix(*ms)
                    .and_then(|after| after.trim_start().strip_prefix("for"))
                    .map(|text| unquoted(text.trim()))
                    .unwrap_or_default();
                if text.is_empty() {
                    return Err(ParseError(
                        "write the text to wait for: wait MS for TEXT".into(),
                    ));
                }
                Command::WaitUntil {
                    ms: longest(milliseconds(ms)?)?,
                    until: Until::Shows(text.to_string()),
                }
            }
            _ => {
                return Err(ParseError(
                    "write: wait MS, wait MS still, or wait MS for TEXT".into(),
                ));
            }
        },
        "release" => Command::Act(Action::ReleaseAll {}),
        "zoom" => {
            let (at, after) = point_then(&words, space)?;
            match after {
                [w, h] => Command::Zoom(space.rect(at, number(w)?, number(h)?)?),
                _ => {
                    return Err(ParseError(
                        "write: zoom X Y W H, the top left corner, the width and the height".into(),
                    ));
                }
            }
        }
        "open" => {
            // The rest of the line, spaces and all: names and paths have spaces in them. Some models
            // write those as a shell wants them.
            let line = as_no_shell(unquoted(rest.trim()));
            let line = line.as_ref();
            if line.is_empty() {
                return Err(ParseError(
                    "`open` needs an app's name, a path or a URL".into(),
                ));
            }
            // `open in APP TARGET`: the target starts at the first word after the app's name
            // that begins as a path or a web address does, which no app's name has. Written
            // after the target, the app could not be told from a path or an address that has
            // the word `in` in it.
            let in_app = line
                .split_once(char::is_whitespace)
                .filter(|(first, _)| first.eq_ignore_ascii_case("in"))
                .and_then(|(_, named)| {
                    let named = named.trim_start();
                    let target = named
                        .match_indices(char::is_whitespace)
                        .map(|(at, _)| named[at..].trim_start())
                        .find(|word| starts_target(word))?;
                    Some((named[..named.len() - target.len()].trim_end(), target))
                });
            let (app, target) = match in_app {
                Some((app, target)) => (Some(unquoted(app).to_string()), unquoted(target)),
                None => (None, line),
            };
            Command::Act(Action::Open {
                target: target.to_string(),
                app,
                prefer: Vec::new(),
                window: None,
            })
        }
        "confirm" => {
            if rest.trim().is_empty() {
                return Err(ParseError(
                    "`confirm` needs the question to ask the user".into(),
                ));
            }
            Command::Confirm(text())
        }
        "say" => Command::Say(text()),
        "ask" => Command::Ask(text()),
        "remember" => {
            let note = rest.trim();
            if note.is_empty() {
                return Err(ParseError("`remember` needs the text to keep".into()));
            }
            Command::Remember(note.to_string())
        }
        "recent" => match words.as_slice() {
            [] => Command::Recent,
            _ => return Err(ParseError("`recent` takes nothing after it".into())),
        },
        "note" => {
            let (to, body) = rest
                .split_once(':')
                .ok_or_else(|| ParseError("write: note NAME: TEXT".into()))?;
            Command::Note {
                to: to.trim().to_string(),
                text: body.trim().to_string(),
            }
        }
        "policy" => {
            if words.is_empty() {
                return Err(ParseError("write: policy WHAT IT SHOULD DO".into()));
            }
            Command::Policy(text())
        }
        "handover" => match words.as_slice() {
            [name] => Command::Handover(name.to_string()),
            _ => return Err(ParseError("write: handover NAME".into())),
        },
        "done" => Command::Done(text()),
        "fail" => Command::Fail(text()),
        _ => {
            return Err(ParseError(table::no_command(verb)));
        }
    };
    Ok(Some(command))
}

/// The commands that act at one point or on one numbered control.
const POINTING: &[&str] = &[
    "click",
    "double",
    "triple",
    "right",
    "middle",
    "move",
    "hover",
    "mousedown",
    "mouseup",
    "scroll",
];

const EXAMPLE: &str = "as in click #12 \"Pause\"";

/// Splits off the words in brackets a line may begin with, which say what its command acts on:
/// `(Search button) click 494 213` is `Search button` and `click 494 213`. Brackets inside the
/// words pair up, as in `(Excel cell B2 (January))`; empty brackets are no description, and a
/// line whose first bracket is never closed has none.
///
/// The words come before the command's word so that no command's text needs a delimiter: what
/// follows `type`, `open` or `say` is the command's own to the end of the line, brackets, `#` and
/// all. No command line begins with a bracket, so none reads differently for it.
///
/// The full-width brackets `（` and `）` count as the ASCII ones here: a model that describes in
/// Chinese writes `（日历）open Calendar`, and a line read as no command for that fails the task.
pub fn split_description(line: &str) -> (Option<&str>, &str) {
    let line = line.trim_start();
    let Some(inside) = line.strip_prefix(['(', '（']) else {
        return (None, line);
    };
    let mut depth = 0;
    for (at, character) in inside.char_indices() {
        match character {
            '(' | '（' => depth += 1,
            ')' | '）' if depth > 0 => depth -= 1,
            ')' | '）' => {
                let words = inside[..at].trim();
                let command = inside[at + character.len_utf8()..].trim_start();
                return ((!words.is_empty()).then_some(words), command);
            }
            _ => {}
        }
    }
    (None, line)
}

/// The control a line types a text into, `type #5 "Search" TEXT`: its number, the words that name
/// it as written, and the text. What follows `type` is otherwise the text to type, so a control
/// there needs its name in quotes, `""` when it has none.
fn into_control(line: &str) -> Option<(u32, &str, &str)> {
    let (verb, rest) = split_description(line).1.split_once(char::is_whitespace)?;
    if !verb.eq_ignore_ascii_case("type") {
        return None;
    }
    match control_then(rest) {
        Some(Ok((number, Some(_), after))) if !after.trim().is_empty() => {
            let control = rest[..rest.len() - after.len()].trim();
            Some((number, control, after.strip_prefix(char::is_whitespace)?))
        }
        _ => None,
    }
}

/// The number of the control a line types a text into; `None` for any other line.
pub fn types_into(line: &str) -> Option<u32> {
    into_control(line).map(|(number, ..)| number)
}

/// Whether `line` presses or keeps down a key that types a sign: with `shift` at most.
pub fn presses_a_sign(line: &str) -> bool {
    let anywhere = Space {
        points: Points::Pixels,
        image: [u32::MAX; 2],
        from: [0.0; 2],
    };
    let Ok(Some(Command::Act(
        Action::Key { keys, .. } | Action::KeyDown { keys } | Action::HoldKey { keys, .. },
    ))) = parse(line, &anywhere)
    else {
        return false;
    };
    let mut pressed = keys.iter().filter(|key| *key != "shift").peekable();
    let is_sign = |key: &String| key == "space" || key.chars().count() == 1;
    pressed.peek().is_some() && pressed.all(is_sign)
}

/// The lines to run for a line as the model wrote it: `type #5 "Search" TEXT` is a click on the
/// control and `type TEXT`, each with the description the line may begin with, and any other
/// line is itself.
pub fn lines_of(line: &str) -> Vec<String> {
    lines_with("click", line)
}

/// The same for a control that holds a text of one line: the click is a triple one, which selects
/// all of that text, and TEXT takes its place. The keys that select all are no way to do it: an app
/// hears them through its menu, and some do so only after the text that follows them.
pub fn lines_in_place(line: &str) -> Vec<String> {
    lines_with("triple", line)
}

fn lines_with(click: &str, line: &str) -> Vec<String> {
    let Some((_, control, text)) = into_control(line) else {
        return vec![line.to_string()];
    };
    let (_, command) = split_description(line);
    let description = &line[..line.len() - command.len()];
    vec![
        format!("{description}{click} {control}"),
        format!("{description}type {text}"),
    ]
}

/// The line with its points, which are written as `from` says, as a model of `to` would have
/// written them. All else stays as it is, and so does a line without a point, or with one that
/// cannot be read.
pub fn respaced(line: &str, from: &Space, to: &Space) -> String {
    let same = || line.to_string();
    if from == to {
        return same();
    }
    let (_, command) = split_description(line);
    let mut words = command.split_whitespace();
    let verb = words.next().unwrap_or_default().to_ascii_lowercase();
    let (points, size) = match verb.as_str() {
        "drag" => (2, false),
        "zoom" => (1, true),
        verb if POINTING.contains(&verb) => (1, false),
        _ => return same(),
    };
    let words: Vec<&str> = words.collect();
    let (mut left, mut numbers) = (&words[..], Vec::new());
    for _ in 0..points {
        let Ok((at, after)) = point_then(left, from) else {
            return same();
        };
        numbers.extend(to.short(to.written(at)));
        left = after;
    }
    if size {
        let [w, h] = left else { return same() };
        let (Ok(w), Ok(h)) = (number(w), number(h)) else {
            return same();
        };
        let (was, is) = (from.points.extent(from.image), to.points.extent(to.image));
        numbers.extend(to.short([w * is[0] / was[0], h * is[1] / was[1]]));
        left = &[];
    }
    let begin = &line[..line.len() - command.len() + verb.len()];
    let written: Vec<&str> = (numbers.iter().map(String::as_str))
        .chain(left.iter().copied())
        .collect();
    format!("{begin} {}", written.join(" "))
}

/// What the line says it acts on: the words in brackets before its command, else the name
/// beside a control's number.
pub fn acts_on(line: &str) -> Option<String> {
    let (description, command) = split_description(line);
    if let Some(description) = description {
        return Some(description.to_string());
    }
    let (verb, rest) = command.split_once(char::is_whitespace)?;
    if !POINTING.contains(&verb.to_ascii_lowercase().as_str()) {
        return None;
    }
    let (_, name, _) = control_then(rest)?.ok()?;
    name.filter(|name| !name.trim().is_empty())
}

/// The line without the number of the control it acts on, for whoever reads it later: another
/// control has that number by then. The name beside it stays.
pub fn unnumbered(line: &str) -> String {
    let (_, command) = split_description(line);
    let numbered = command
        .split_once(char::is_whitespace)
        .filter(|(verb, rest)| {
            let points = POINTING.contains(&verb.to_ascii_lowercase().as_str());
            points && matches!(control_then(rest), Some(Ok(_))) || into_control(line).is_some()
        });
    let Some((verb, rest)) = numbered else {
        return line.to_string();
    };
    let number = |c: char| c.is_whitespace() || c == '#' || c.is_ascii_digit();
    let named = rest.trim_start_matches(number);
    let named = (named.strip_prefix("\"\"")).map_or(named, str::trim_start);
    let begin = &line[..line.len() - command.len()];
    format!("{begin}{verb} {named}").trim_end().to_string()
}

/// What `verb`, one of [`POINTING`], does with the words after its point or control.
fn pointed(verb: &str, after: &[&str]) -> Result<Pointed, ParseError> {
    let click = |button, count| Pointed::Click {
        button,
        count,
        modifiers: Vec::new(),
    };
    let act = match verb {
        "click" => {
            let modifiers = match after {
                [] => Vec::new(),
                ["with", keys] => held(keys)?,
                _ => {
                    return Err(ParseError(
                        "after the point write nothing, or `with KEYS`".into(),
                    ));
                }
            };
            return Ok(Pointed::Click {
                button: Button::Left,
                count: 1,
                modifiers,
            });
        }
        "scroll" => {
            let (direction, lines) = match after {
                [direction] => (*direction, 3.0),
                [direction, lines] => (*direction, number(lines)?),
                _ => return Err(ParseError("write: scroll X Y up|down|left|right N".into())),
            };
            let (dx, dy) = match direction {
                "up" => (0.0, -lines),
                "down" => (0.0, lines),
                "left" => (-lines, 0.0),
                "right" => (lines, 0.0),
                other => {
                    return Err(ParseError(format!(
                        "`{other}` is not a direction: write up, down, left or right"
                    )));
                }
            };
            return Ok(Pointed::Scroll { dx, dy });
        }
        "double" => click(Button::Left, 2),
        "triple" => click(Button::Left, 3),
        "right" => click(Button::Right, 1),
        "middle" => click(Button::Middle, 1),
        "mousedown" => Pointed::MouseDown,
        "mouseup" => Pointed::MouseUp,
        _ => Pointed::Move,
    };
    match after {
        [] => Ok(act),
        [extra, ..] => Err(ParseError(format!(
            "`{extra}` is not expected after the point"
        ))),
    }
}

/// A control's number, the name in quotes beside it, and what comes after them.
type Control<'a> = (u32, Option<String>, &'a str);

/// The control `rest` begins with; `None` when it does not begin with `#`.
fn control_then(rest: &str) -> Option<Result<Control<'_>, ParseError>> {
    let rest = rest.trim_start().strip_prefix('#')?;
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (number, after) = rest.split_at(digits);
    let Some(number) = number
        .parse()
        .ok()
        .filter(|_| after.is_empty() || after.starts_with([' ', '\t', '"']))
    else {
        return Some(Err(ParseError(format!(
            "write a control's number and its name, {EXAMPLE}"
        ))));
    };
    let Some(name) = after.trim_start().strip_prefix('"') else {
        return Some(Ok((number, None, after)));
    };
    Some(match quoted(name) {
        Some((name, after)) => Ok((number, Some(name), after)),
        None => Err(ParseError(format!(
            "the control's name lacks its closing quote: write it {EXAMPLE}"
        ))),
    })
}

/// The text up to its closing quote, as the list of controls writes names (`\"` is a quote and
/// `\\` a backslash), and what comes after the quote. `None` when it is never closed.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut characters = text.char_indices();
    while let Some((at, character)) = characters.next() {
        match character {
            '"' => return Some((out, &text[at + 1..])),
            '\\' => match characters.next()?.1 {
                escaped @ ('"' | '\\') => out.push(escaped),
                other => out.extend(['\\', other]),
            },
            other => out.push(other),
        }
    }
    None
}

/// A point from the first one or two words (`40 12` or `40,12`), and the words after it.
fn point_then<'a>(
    words: &'a [&'a str],
    space: &Space,
) -> Result<(Point, &'a [&'a str]), ParseError> {
    let missing = || ParseError("a point is two numbers: X Y".into());
    let first = words.first().ok_or_else(missing)?;
    if let Some((x, y)) = first.split_once(',').filter(|(_, y)| !y.is_empty()) {
        return Ok((space.point(number(x)?, number(y)?)?, &words[1..]));
    }
    let second = words.get(1).ok_or_else(missing)?;
    Ok((space.point(number(first)?, number(second)?)?, &words[2..]))
}

fn only_point(words: &[&str], space: &Space) -> Result<Point, ParseError> {
    match point_then(words, space)? {
        (point, []) => Ok(point),
        (_, [extra, ..]) => Err(ParseError(format!(
            "`{extra}` is not expected after the point"
        ))),
    }
}

fn number(word: &str) -> Result<f64, ParseError> {
    word.trim_end_matches(',')
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| ParseError(format!("`{word}` is not a number")))
}

/// Whether what `open` opens in an app begins with this word: a path, or an address of the web.
fn starts_target(word: &str) -> bool {
    let word = word.trim_start_matches(['"', '“']);
    word.starts_with(['/', '~'])
        || ra_protocol::is_windows_path(word)
        || ["http://", "https://"].iter().any(|scheme| {
            word.get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })
}

/// What follows `open`, for a line that has it as the Mac's shell does, which models know as well:
/// `-a "Google Chrome"`, `-b com.google.Chrome https://example.com`, `/Applications/Google\ Chrome.app`.
fn as_no_shell(line: &str) -> Cow<'_, str> {
    let is_path = line.starts_with(['/', '~']);
    if !is_path && !line.starts_with('-') {
        return Cow::Borrowed(line);
    }
    let line = line.replace("\\ ", " ");
    if is_path {
        return Cow::Owned(line);
    }
    // Which app comes after `-a` or `-b`; the others say how it is opened.
    let mut app = "";
    let mut rest = line.as_str();
    while rest.starts_with('-') {
        let (flag, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = after.trim_start();
        if flag == "-a" || flag == "-b" {
            let starts = |at: &usize| starts_target(&rest[*at..]);
            let words = rest.match_indices(char::is_whitespace);
            let target = words.map(|(at, space)| at + space.len()).find(starts);
            let target = target.unwrap_or(rest.len());
            (app, rest) = (rest[..target].trim_end(), &rest[target..]);
        }
    }
    Cow::Owned(match (unquoted(app), rest) {
        ("", target) => target.into(),
        (app, "") => app.into(),
        (app, target) => format!("in {app} {target}"),
    })
}

/// `text` without the pair of quotes around all of it.
fn unquoted(text: &str) -> &str {
    let inner = |open: char, close: char| text.strip_prefix(open)?.strip_suffix(close);
    inner('"', '"')
        .or_else(|| inner('“', '”'))
        .filter(|inner| !inner.contains(['"', '“', '”']))
        .map_or(text, str::trim)
}

fn milliseconds(word: &str) -> Result<u32, ParseError> {
    word.parse::<u32>()
        .map_err(|_| ParseError(format!("`{word}` is not a whole number of milliseconds")))
}

/// A conditional wait's limit: above 0 and at most [`LONGEST_WAIT_MS`].
fn longest(ms: u32) -> Result<u32, ParseError> {
    if (1..=LONGEST_WAIT_MS).contains(&ms) {
        Ok(ms)
    } else {
        Err(ParseError(format!(
            "wait 1 to {LONGEST_WAIT_MS} milliseconds for a condition"
        )))
    }
}

fn only_keys(words: &[&str]) -> Result<Vec<String>, ParseError> {
    match words {
        [keys] => held(keys),
        _ => Err(ParseError(
            "write the keys as one word joined with +: cmd+shift".into(),
        )),
    }
}

/// The keys of `cmd+shift+z`, pressed together.
fn pressed(word: &str) -> Result<Vec<String>, ParseError> {
    keys::pressed(keys::split(word)).map_err(ParseError)
}

/// The keys of `cmd+shift`, which stay down.
fn held(word: &str) -> Result<Vec<String>, ParseError> {
    keys::held(keys::split(word)).map_err(ParseError)
}

/// A text as `type` writes it, on one line: [`parse`] reads the text again.
pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

/// `\n`, `\t` and `\\` as the characters they stand for; any other backslash stays.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
