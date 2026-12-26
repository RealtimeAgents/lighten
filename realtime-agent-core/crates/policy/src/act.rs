//! A policy's actions: what it may ask for, as the shell's actions, and what became of them.

use ra_commands::{Where, goes};
use ra_protocol::{
    Action, Button, ElementRole, Evidence, Micros, Point, Reason, ReceiptStatus, keys,
};
use serde_json::{Value, json};

use crate::host::Seen;

/// The longest text a policy may type: a quantity, a code, a short name. Longer text is the
/// model's to type, with the user's task in view.
pub const MOST_TYPED: usize = 40;
/// Keys a policy may not press: with them, a key quits an app, closes a window or deletes.
const NOT_FOR_POLICIES: [&str; 2] = ["cmd", "ctrl"];

/// One action of the policy's, from when it was sent.
#[derive(Debug, Clone)]
pub(crate) struct Sent {
    pub id: String,
    pub name: String,
    /// The action as a line.
    pub line: String,
    pub consequential: bool,
    pub transaction: Option<String>,
    /// What it acts on.
    pub target: crate::ledger::Target,
    /// The places its decision rested on.
    pub evidence: Vec<ra_protocol::Rect>,
    /// The last receipt's status; `None` until one came.
    pub status: Option<ReceiptStatus>,
    pub reason: Option<Reason>,
    pub detail: Option<String>,
    /// When the frame it was decided on was taken.
    pub decided_on_us: Option<Micros>,
    /// On the shell's clock.
    pub inject_start_us: Option<Micros>,
    pub settled_us: Option<Micros>,
    /// When the engine last heard of it: when it was sent, or its last receipt came.
    pub heard_us: Micros,
    /// When the engine heard it was applied.
    pub applied_us: Option<Micros>,
    /// The fact that shows a consequential action worked, and how long it may take to show.
    pub effect: Option<String>,
    pub effect_ms: u64,
    pub effect_seen: bool,
    pub effect_missed: bool,
    /// It opens another app, which has not come to the front yet.
    pub opens: bool,
}

impl Sent {
    /// Whether a last receipt has come.
    pub fn over(&self) -> bool {
        self.status
            .is_some_and(|status| status != ReceiptStatus::Queued)
    }

    /// Whether it is still to be posted or to show its effect.
    pub fn outstanding(&self) -> bool {
        !self.over()
            || (self.consequential
                && self.status == Some(ReceiptStatus::Applied)
                && !self.effect_seen
                && !self.effect_missed)
    }

    /// Whether it stopped after its first event was posted.
    pub fn cut_short(&self) -> bool {
        matches!(
            self.status,
            Some(ReceiptStatus::Failed | ReceiptStatus::Interrupted)
        ) && self.inject_start_us.is_some()
    }

    /// Whether events of it were posted: all of them, or the first ones.
    pub fn posted(&self) -> bool {
        self.status == Some(ReceiptStatus::Applied) || self.cut_short()
    }

    /// Whether it may have reached the machine in part, with no effect seen since.
    pub fn uncertain(&self) -> bool {
        self.cut_short() && !self.effect_seen
    }

    /// Whether it ran and its effect did not show in time, nor since.
    pub fn unconfirmed(&self) -> bool {
        self.status == Some(ReceiptStatus::Applied) && self.effect_missed && !self.effect_seen
    }

    /// Whether the shell said it was never posted.
    pub fn never_posted(&self) -> bool {
        match self.status {
            Some(ReceiptStatus::Rejected | ReceiptStatus::Dropped | ReceiptStatus::Cancelled) => {
                true
            }
            Some(ReceiptStatus::Failed | ReceiptStatus::Interrupted) => {
                self.inject_start_us.is_none()
            }
            _ => false,
        }
    }

    /// What `env.outcome` answers about it.
    pub fn outcome(&self) -> Value {
        let effect = match (&self.effect, self.effect_seen, self.effect_missed) {
            (None, ..) => Value::Null,
            (Some(_), true, _) => json!("seen"),
            (Some(_), false, true) => json!("missing"),
            (Some(_), false, false) => json!("pending"),
        };
        json!({
            "id": self.id,
            "status": self.status_word(),
            "reason": self.reason,
            "detail": self.detail,
            "settled": self.settled_us.is_some(),
            "effect": effect,
            "transaction": self.transaction,
        })
    }
}

/// An action the policy asked for, read: what to post, what in the controls it rests on, and
/// how to write it in a line.
pub(crate) struct Read {
    pub action: Action,
    pub evidence: Vec<Evidence>,
    pub line: String,
}

/// Reads one action of the policy's: exactly one of `click`, `double`, `right`, `move`,
/// `drag`, `scroll`, `press`, `hold`, `keydown`, `keyup`, `mousedown`, `mouseup`, `type` or
/// `release`. Points are `[x, y]` in the newest frame, or `{control: {role, name}}` for the
/// centre of one control of the newest frame's table.
pub(crate) fn read(spec: &Value, frame: &Seen, max_hold_ms: u32) -> Result<Read, String> {
    let words = || {
        let object = spec.as_object().into_iter();
        object.flat_map(|object| object.keys().map(String::as_str))
    };
    let verbs: Vec<&str> = words()
        .filter(|word| goes(word, Where::Policy) == Some(true))
        .collect();
    let [verb] = verbs.as_slice() else {
        let other = words().find(|word| {
            [
                "open", "wait", "say", "note", "handover", "ask", "done", "fail", "remember",
            ]
            .contains(word)
        });
        return Err(match other {
            Some(verb) => format!("a policy may not {verb}: it may click, double, right, move, drag, scroll, press, hold, keydown, keyup, mousedown, mouseup, type or release"),
            None => "an action has exactly one of click, double, right, move, drag, scroll, press, hold, keydown, keyup, mousedown, mouseup, type or release".into(),
        });
    };
    let value = &spec[*verb];
    let mut evidence = Vec::new();
    let mut point = |value: &Value| -> Result<Point, String> {
        let [width, height] = frame.meta.geometry.image.map(f64::from);
        let point = match value {
            Value::Array(parts) if parts.len() == 2 => {
                let (Some(x), Some(y)) = (parts[0].as_f64(), parts[1].as_f64()) else {
                    return Err("a point is [x, y]".into());
                };
                [x, y]
            }
            Value::Object(object) if object.contains_key("control") => {
                control_point(&object["control"], frame, &mut evidence)?
            }
            _ => return Err("a point is [x, y] or {control: {role, name}}".into()),
        };
        if !(0.0..width).contains(&point[0]) || !(0.0..height).contains(&point[1]) {
            return Err(format!(
                "the point {},{} is outside the {width}x{height} frame",
                point[0], point[1]
            ));
        }
        Ok(point)
    };
    let (action, line) = match *verb {
        "click" | "double" | "right" => {
            let at = point(value)?;
            let (button, count) = match *verb {
                "click" => (Button::Left, 1),
                "double" => (Button::Left, 2),
                _ => (Button::Right, 1),
            };
            (
                Action::Click {
                    at: Some(at),
                    button,
                    count,
                    modifiers: Vec::new(),
                },
                format!("{verb} {} {}", at[0], at[1]),
            )
        }
        "move" => {
            let to = point(value)?;
            (Action::Move { to }, format!("move {} {}", to[0], to[1]))
        }
        "drag" => {
            let from = point(&value["from"])?;
            let to = point(&value["to"])?;
            (
                Action::Drag {
                    from: Some(from),
                    to,
                    button: Button::Left,
                    modifiers: Vec::new(),
                },
                format!("drag {} {} {} {}", from[0], from[1], to[0], to[1]),
            )
        }
        "scroll" => {
            let at = point(&value["at"])?;
            let dy = value["dy"].as_f64().unwrap_or(0.0);
            let dx = value["dx"].as_f64().unwrap_or(0.0);
            (
                Action::Scroll {
                    at: Some(at),
                    dx,
                    dy,
                    modifiers: Vec::new(),
                },
                format!("scroll {} {} {dx} {dy}", at[0], at[1]),
            )
        }
        "mousedown" | "mouseup" => {
            let at = point(value)?;
            if *verb == "mousedown" {
                (
                    Action::MouseDown {
                        at: Some(at),
                        button: Button::Left,
                    },
                    format!("mousedown {} {}", at[0], at[1]),
                )
            } else {
                (
                    Action::MouseUp {
                        at: Some(at),
                        button: Button::Left,
                    },
                    format!("mouseup {} {}", at[0], at[1]),
                )
            }
        }
        "press" | "keydown" | "keyup" => {
            let keys = written(value)?;
            let keys = allowed(match *verb {
                "press" => keys::pressed(keys)?,
                _ => keys::held(keys)?,
            })?;
            let line = format!("{verb} {}", keys.join("+"));
            match *verb {
                "press" => {
                    let repeat = spec["repeat"].as_u64().unwrap_or(1).clamp(1, 20) as u32;
                    (Action::Key { keys, repeat }, line)
                }
                "keydown" => (Action::KeyDown { keys }, line),
                _ => (Action::KeyUp { keys }, line),
            }
        }
        "hold" => {
            let keys = allowed(keys::held(written(&value["keys"])?)?)?;
            let ms = value["ms"].as_u64().ok_or("hold is {keys, ms}")?;
            if ms > u64::from(max_hold_ms) {
                return Err(format!("a policy holds keys at most {max_hold_ms} ms"));
            }
            let line = format!("hold {} {ms}", keys.join("+"));
            (
                Action::HoldKey {
                    keys,
                    duration_ms: ms as u32,
                },
                line,
            )
        }
        "type" => {
            let text = value.as_str().ok_or("type takes a text")?;
            if text.chars().count() > MOST_TYPED || text.chars().any(char::is_control) {
                return Err(format!(
                    "a policy types at most {MOST_TYPED} characters on one line"
                ));
            }
            (
                Action::Type {
                    text: text.to_string(),
                },
                format!("type {text}"),
            )
        }
        _ => (Action::ReleaseAll {}, "release".to_string()),
    };
    Ok(Read {
        action,
        evidence,
        line,
    })
}

/// The keys of a press as they are written: `"space"`, `"shift+a"` or `["shift", "a"]`.
fn written(value: &Value) -> Result<Vec<&str>, String> {
    let keys = match value {
        Value::String(text) => Some(keys::split(text)),
        Value::Array(items) => items.iter().map(Value::as_str).collect(),
        _ => None,
    };
    match keys {
        None => Err("keys are names: \"space\", \"shift+a\" or [\"shift\", \"a\"]".into()),
        Some(keys) if keys.is_empty() => Err("name at least one key".into()),
        Some(keys) => Ok(keys),
    }
}

/// Those keys, unless a policy may not press one of them.
fn allowed(keys: Vec<String>) -> Result<Vec<String>, String> {
    match (keys.iter()).find(|key| NOT_FOR_POLICIES.contains(&key.as_str())) {
        Some(key) => Err(format!("a policy may not press {key}")),
        None => Ok(keys),
    }
}

/// The centre of the one enabled control `spec` names in the newest frame's table; what it
/// is goes into the evidence.
fn control_point(
    spec: &Value,
    frame: &Seen,
    evidence: &mut Vec<Evidence>,
) -> Result<Point, String> {
    let role: ElementRole = serde_json::from_value(spec["role"].clone())
        .map_err(|_| "a control is {role, name}, its role as the controls table names it")?;
    let name = spec["name"].as_str().ok_or("a control is {role, name}")?;
    let found: Vec<_> = frame
        .meta
        .fresh_elements()
        .into_iter()
        .flat_map(|elements| &elements.items)
        .filter(|element| element.role == role && element.name.as_deref() == Some(name))
        .collect();
    let [element] = found.as_slice() else {
        return Err(format!(
            "the newest frame has {} controls called \"{name}\"",
            found.len()
        ));
    };
    if !element.enabled {
        return Err(format!("\"{name}\" is not enabled"));
    }
    evidence.push(Evidence::Control {
        role,
        name: name.to_string(),
        value: element.value.clone(),
        enabled: true,
        rect: Some(element.rect),
    });
    Ok([
        element.rect.x + element.rect.w / 2.0,
        element.rect.y + element.rect.h / 2.0,
    ])
}
