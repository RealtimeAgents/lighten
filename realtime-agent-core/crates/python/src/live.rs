//! A team's own Live whose code is the file's ([`ra_core::live`]). What it has not rewritten is the
//! app's own, and its process is not asked.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ra_core::live::{Called, Cx, Happened, Here, Live, Opening, Talks, Usual};
use ra_model::LiveTool;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::host::Host;
use crate::process::Heard;
use crate::wire::{Error, Message, read};

/// As its file has it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct OfLive {
    object: u64,
    /// What it has rewritten, by the names of [`called`].
    rewritten: Vec<String>,
    /// `{usual}` stands for the app's own.
    instructions: String,
    /// Without it, those of the app's own.
    tools: Option<Vec<OfTool>>,
}

/// One of the app's, by its name, or one that the file's code answers.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum OfTool {
    Known(String),
    Own {
        name: String,
        description: String,
        parameters: Value,
        blocking: bool,
    },
}

pub(crate) struct Written {
    host: Arc<Host>,
    of: OfLive,
}

impl Written {
    pub fn new(host: Arc<Host>, of: OfLive) -> Self {
        Self { host, of }
    }
}

impl Live for Written {
    fn begins(&self) -> Box<dyn Talks> {
        let (happens, to_tell) = unbounded_channel();
        let usual = Arc::new(Mutex::new(Usual.begins()));
        if !self.of.rewritten.is_empty() {
            let told = told(self.host.clone(), self.of.object, to_tell, usual.clone());
            tokio::spawn(told);
        }
        Box::new(WrittenTalks {
            of: self.of.clone(),
            usual,
            happens,
        })
    }
}

type Shared = Arc<Mutex<Box<dyn Talks>>>;

struct WrittenTalks {
    of: OfLive,
    usual: Shared,
    /// Gone with it, which ends the call over there.
    happens: UnboundedSender<(Happened, Cx)>,
}

/// What it is called over there, and what of it is told.
fn called(what: &Happened) -> (&'static str, Value) {
    match what {
        Happened::Speaks => ("speaks", json!([])),
        Happened::Silent => ("silent", json!([])),
        Happened::Heard(text) => ("heard", json!([text])),
        Happened::Typed(text) => ("typed", json!([text])),
        Happened::Said(text) => ("said", json!([text])),
        Happened::Called(call) => (
            "called",
            json!([{"id": call.id, "name": call.name, "arguments": call.arguments}]),
        ),
        Happened::Step {
            progress,
            handed_over,
        } => (
            "step",
            json!([{"step": progress, "handed_over": handed_over}]),
        ),
        Happened::Policy { text, over } => ("policy", json!([text, over])),
    }
}

impl Talks for WrittenTalks {
    fn opens(&mut self, here: &Here) -> Opening {
        let known = |name: &str| {
            let is = |tool: &OfTool| matches!(tool, OfTool::Known(known) if known == name);
            self.of
                .tools
                .as_ref()
                .is_none_or(|tools| tools.iter().any(is))
        };
        let here = here.having(known);
        let mut opening = self.usual.lock().expect("no holder panics").opens(&here);
        opening.instructions = (self.of.instructions).replace("{usual}", &opening.instructions);
        if let Some(tools) = &self.of.tools {
            let tools = tools.iter().filter_map(|tool| match tool.clone() {
                // One that is not there for it now is left out.
                OfTool::Known(name) => opening.tools.iter().find(|tool| tool.name == name).cloned(),
                OfTool::Own {
                    name,
                    description,
                    parameters,
                    blocking,
                } => Some(LiveTool {
                    name,
                    description,
                    parameters,
                    blocking,
                }),
            });
            opening.tools = tools.collect();
        }
        opening
    }

    fn happens(&mut self, what: Happened, cx: &Cx) {
        let (name, _) = called(&what);
        if self.of.rewritten.iter().any(|one| one == name) {
            // Its end was told.
            let _ = self.happens.send((what, cx.later()));
        } else {
            self.usual
                .lock()
                .expect("no holder panics")
                .happens(what, cx);
        }
    }
}

/// Tells the file's code what happens while Live is on, and does what it asks for.
async fn told(
    host: Arc<Host>,
    object: u64,
    mut happens: UnboundedReceiver<(Happened, Cx)>,
    usual: Shared,
) {
    // Nothing of it is needed before something happens.
    let Some(mut next) = happens.recv().await else {
        return;
    };
    let process = match host.up().await {
        Ok(process) => process,
        Err(why) => return next.1.fail(why),
    };
    let mut call = process.call("live", json!({ "object": object }));
    let mut all: Vec<(Happened, Cx)> = Vec::new();
    loop {
        let (name, with) = called(&next.0);
        let now = next.1.now();
        let told = json!({
            "call": call.number, "event": all.len(), "name": name, "with": with, "free": now.free,
            "acted": now.acted, "in_vain": now.in_vain,
        });
        process.sends(Message::tells("happens", told));
        all.push(next);
        next = loop {
            let heard = tokio::select! {
                biased;
                heard = call.next() => heard,
                next = happens.recv() => match next {
                    Some(next) => break next,
                    // Live is off.
                    None => return,
                },
            };
            let cx = &all.last().expect("one was told").1;
            let wrong = |why: String| process.raised(&Error::new(0, why));
            let done = match heard {
                Ok(Heard::Tells { method, params }) => {
                    does(&method, params, &all, &usual).map_err(wrong)
                }
                Ok(Heard::Over(Err(error))) => Err(process.raised(&error)),
                Ok(Heard::Over(Ok(_)) | Heard::Asks { .. }) => Err(wrong("it ended".into())),
                Err(why) => Err(why),
            };
            if let Err(why) = done {
                return cx.fail(why);
            }
        };
    }
}

/// What the file's code asks for about the event it names.
fn does(method: &str, params: Value, all: &[(Happened, Cx)], usual: &Shared) -> Result<(), String> {
    #[derive(Deserialize)]
    #[serde(default)]
    struct Asked {
        event: usize,
        text: String,
        id: String,
        name: String,
        commands: Vec<String>,
        at_once: bool,
        last: bool,
        seconds: Option<f64>,
    }
    impl Default for Asked {
        fn default() -> Self {
            Self {
                event: usize::MAX,
                text: String::new(),
                id: String::new(),
                name: String::new(),
                commands: Vec::new(),
                at_once: false,
                last: false,
                seconds: None,
            }
        }
    }
    let asked: Asked = read(params)?;
    let (what, cx) = all.get(asked.event).ok_or("there was no such event")?;
    let text = asked.text;
    match method {
        "usual" => (usual.lock().expect("no holder panics")).happens(what.clone(), cx),
        "turn" => cx.turn(text),
        "say" => cx.say(text),
        "note" if asked.at_once => cx.note_at_once(text),
        "note" => cx.note(text),
        "wake" => cx.wake(text, asked.last),
        "run" => cx.run(Called {
            id: asked.id,
            name: asked.name,
            arguments: text,
        }),
        "answer" => cx.answer(&asked.id, text),
        "act" => cx.act(&asked.id, asked.commands),
        "hand_over" => cx.hand_over(&asked.id, text),
        "stop_job" => cx.stop_job(&asked.id),
        "hold" => {
            let wait = asked.seconds.map(Duration::try_from_secs_f64).transpose();
            cx.hold(wait.map_err(|error| error.to_string())?);
        }
        "let_go" => cx.let_go(),
        other => return Err(format!("there is no {other}")),
    }
    Ok(())
}
