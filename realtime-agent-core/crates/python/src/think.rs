//! A team of the file's that says the next step itself (`Team.think`), round after round.
//!
//! One call to the file's code lasts as long as the user's task: the team is made anew for it and
//! keeps in it what it likes. Each round is told to it with the facts, and what it gives goes out
//! one by one, the next asked for once the one before went. What the team asks belongs to the task
//! and not to the round: the file's code breaks off itself what a round that was cut short was
//! waiting for, and what a task of its own waits for goes on.

use std::collections::HashSet;
use std::future::pending;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use futures_util::Stream;
use ra_commands::GRAMMAR;
use ra_core::cx::{Cx, NoAnswer, Refused};
use ra_core::member::Query;
use ra_core::policies;
use ra_core::round::{
    AskedAs, Began, Changed, Given, Info, Line, Means, Policy, Round, Running, Screen, Stepped,
    Steps,
};
use ra_core::study::{Looked, Span};
use ra_model::Stop;
use ra_policy::Change;
use ra_protocol::{FrameId, Rect};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, error::SendError, unbounded_channel};
use tokio::sync::oneshot;

use crate::host::Host;
use crate::member::{answered, none, refused};
use crate::process::{Asked, Call, Heard};
use crate::steps::{Edited, turn_told};
use crate::wire::{Answer, Blob, CANCEL, Error, Message, NO_ANSWER, Pictures, REFUSED, read};

pub(crate) struct Thinks {
    host: Arc<Host>,
    name: String,
    keeps: usize,
    under: Mutex<Option<Under>>,
}

/// The task that is thought about.
struct Under {
    task: u64,
    rounds: UnboundedSender<Begun>,
}

/// A round that has begun.
struct Begun {
    cx: Cx,
    info: Info,
    given: UnboundedSender<Item>,
}

/// Something the team gives. `went` is told when the next is asked for.
struct Item {
    given: Result<Given, NoAnswer>,
    went: oneshot::Sender<()>,
}

/// What a round gives, as it comes.
struct Gives {
    items: UnboundedReceiver<Item>,
    /// Of the one that was given last.
    went: Option<oneshot::Sender<()>>,
}

impl Stream for Gives {
    type Item = Result<Given, NoAnswer>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(went) = self.went.take() {
            // Nobody may wait for it: the round was over with it.
            let _ = went.send(());
        }
        self.items.poll_recv(cx).map(|item| {
            let Item { given, went } = item?;
            self.went = Some(went);
            Some(given)
        })
    }
}

impl Thinks {
    pub fn new(host: Arc<Host>, name: String, keeps: usize) -> Self {
        Self {
            host,
            name,
            keeps,
            under: Mutex::default(),
        }
    }
}

impl Round for Thinks {
    fn name(&self) -> &str {
        &self.name
    }

    fn keeps(&self) -> usize {
        self.keeps
    }

    fn think(self: Arc<Self>, cx: &Cx, info: Info) -> Option<Steps> {
        let (given, items) = unbounded_channel();
        let (cx, task) = (cx.clone(), info.task);
        let begun = Begun { cx, info, given };
        let mut under = self.under.lock().expect("no holder panics");
        let begun = match &*under {
            // Its end was seen already, or its code failed, when nobody takes it.
            Some(under) if under.task == task => {
                under.rounds.send(begun).err().map(|SendError(begun)| begun)
            }
            _ => Some(begun),
        };
        if let Some(begun) = begun {
            let (rounds, to_think) = unbounded_channel();
            let _ = rounds.send(begun);
            tokio::spawn(thinks(self.host.clone(), to_think));
            *under = Some(Under { task, rounds });
        }
        Some(Box::pin(Gives { items, went: None }))
    }
}

/// Thinks about one of the user's tasks, until that is over.
async fn thinks(host: Arc<Host>, mut rounds: UnboundedReceiver<Begun>) {
    let Some(first) = rounds.recv().await else {
        return;
    };
    let process = match host.up().await {
        Ok(process) => process,
        Err(why) => return first.cx.pause(why),
    };
    let until = first.cx.clone();
    let mut over = pin!(until.over());
    let commands = format!("{GRAMMAR}{}", host.looks());
    let params = json!({ "team": host.team(), "commands": commands });
    let mut task = Task {
        call: process.call("think", params),
        rounds: 0,
        round: None,
        cx: first.cx.clone(),
        asked: Asked::default(),
        notes: Vec::new(),
        noted: 0,
        steps: Vec::new(),
        began: None,
        screens: HashSet::new(),
    };
    task.begins(first).await;
    loop {
        let served = tokio::select! {
            biased;
            () = &mut over => return,
            begun = rounds.recv() => match begun {
                Some(begun) => {
                    task.begins(begun).await;
                    Ok(())
                }
                None => return,
            },
            () = is_cut(&task.round) => {
                task.is_over(true);
                Ok(())
            }
            (id, came) = task.asked.next() => {
                task.came(id, came);
                Ok(())
            }
            heard = task.call.next() => heard.and_then(|heard| task.hears(heard)),
        };
        if let Err(why) = served {
            // The team is made anew when the user has said that it goes on.
            return task.cx.pause(why);
        }
    }
}

/// Returns once nobody wants the steps of this round any more.
async fn is_cut(round: &Option<UnboundedSender<Item>>) {
    match round {
        Some(given) => given.closed().await,
        None => pending().await,
    }
}

struct Task {
    call: Call,
    /// How many there were: the number of the one under way, or of the last.
    rounds: u64,
    /// Where what it gives goes, while there is one under way.
    round: Option<UnboundedSender<Item>>,
    /// Good for the whole task, in its rounds and between them.
    cx: Cx,
    asked: Asked<Came>,
    /// What was noted and has not gone out yet, and how many notes there were.
    notes: Vec<String>,
    noted: u64,
    /// What its code knows already of what each round is told.
    steps: Vec<Stepped>,
    began: Option<Began>,
    screens: HashSet<FrameId>,
}

/// Something its code asks for, under this number.
struct Wants {
    id: u64,
    method: String,
    params: Value,
    pictures: Vec<Bytes>,
}

/// What came of it.
enum Came {
    Is(Answer),
    /// The steps from here on are meant for this one.
    Look(Screen),
    Steps(Vec<Stepped>),
    /// A note went out, or its round was over first.
    Noted(String, bool),
}

impl Task {
    fn tells(&self, method: &'static str, mut params: Value) {
        params["call"] = self.call.number.into();
        self.call.process.sends(Message::tells(method, params));
    }

    // ---- rounds ----

    async fn begins(&mut self, begun: Begun) {
        let Begun { cx, info, given } = begun;
        // The one before may have been cut just now.
        self.is_over(true);
        let policy_shown = match &info.policy {
            Some(policy) => policies::shown(policy).await,
            None => Vec::new(),
        };
        self.rounds += 1;
        let mut pictures = Pictures::default();
        let mut told = json!({
            "call": self.call.number,
            "round": self.rounds,
            "goal": info.goal,
            "said": info.said,
            "screen": screen(&info.screen, &mut pictures),
            "notes": info.notes,
            "heard": info.heard,
            "earlier": info.earlier.iter().map(|one| {
                json!({ "said": one.said, "outcome": one.outcome, "steps": one.steps })
            }).collect::<Vec<_>>(),
            "memories": info.memories.iter().map(|one| {
                json!({
                    "number": one.number, "text": one.text, "always": one.always,
                    "made": one.made, "used": one.used, "told": one.told,
                })
            }).collect::<Vec<_>>(),
            "persistent": info.persistent,
            "policy": info.policy.as_ref().map(|it| running(it, &policy_shown, &mut pictures)),
            "steps": self.stepped(info.steps),
        });
        if info.began != self.began {
            told["began"] = json!(info.began.as_ref().map(|began| json!({
                "picture": pictures.put(&began.picture),
                "pointer": began.pointer,
                "control": began.control,
            })));
            self.began = info.began;
        }
        let screens = cx.screens();
        let past = screens.iter().map(|past| {
            // It has the picture of one it was told of before.
            let new = self.screens.insert(past.frame);
            json!({
                "at_s": past.at.as_secs_f64(),
                "frame": past.frame,
                "picture": new.then(|| pictures.put(&past.picture)),
            })
        });
        told["screens"] = past.collect();
        self.screens = screens.iter().map(|past| past.frame).collect();
        let round = Message::tells("round", told).with(pictures);
        self.call.process.sends(round);
        (self.cx, self.round) = (cx, Some(given));
        for note in std::mem::take(&mut self.notes) {
            self.notes(note);
        }
    }

    /// No round is under way from here on. Its code is told of one that is `cut` short.
    fn is_over(&mut self, cut: bool) {
        if self.round.take().is_some() && cut {
            self.tells("cut", json!({}));
        }
    }

    /// Has something given, and what follows once the next is asked for.
    fn gives(&self, given: Result<Given, NoAnswer>) -> oneshot::Receiver<()> {
        let (went, is_gone) = oneshot::channel();
        if let Some(round) = &self.round {
            // One that was cut is seen to by `is_cut`.
            let _ = round.send(Item { given, went });
        }
        is_gone
    }

    fn notes(&mut self, text: String) {
        let line = Line::from(&*format!("remember {}", text.replace('\n', " ")));
        let went = self.gives(Ok(Given::Line(line)));
        // Nobody waits for it by this number.
        self.noted += 1;
        self.asked.push(u64::MAX - self.noted, async move {
            Came::Noted(text, went.await.is_ok())
        });
    }

    /// The steps from the first that its code does not know as they are.
    fn stepped(&mut self, steps: Vec<Stepped>) -> Value {
        let same = self.steps.iter().zip(&steps).take_while(|(a, b)| a == b);
        let from = same.count();
        let new = steps[from..].iter().map(|one| {
            json!({
                "line": one.line,
                "ran": one.ran,
                "changed": one.changed,
                "text": one.text,
                "at_s": one.at.as_secs_f64(),
                "round": one.round,
            })
        });
        let told = json!({ "from": from, "new": new.collect::<Vec<_>>() });
        self.steps = steps;
        told
    }

    // ---- what its code says ----

    /// An error is for the user: its code failed.
    fn hears(&mut self, heard: Heard) -> Result<(), String> {
        let process = self.call.process.clone();
        let wrong = |error: String| process.raised(&Error::new(0, error));
        match heard {
            Heard::Over(Err(error)) => Err(process.raised(&error)),
            Heard::Over(Ok(_)) => Err(wrong("it ended before the task".into())),
            Heard::Tells { method, params } => match &*method {
                CANCEL => self.asked.breaks_off(params).map_err(wrong),
                "note" => {
                    #[derive(Deserialize)]
                    struct Text {
                        text: String,
                    }
                    let Text { text } = read(params).map_err(wrong)?;
                    match self.round {
                        Some(_) => self.notes(text),
                        None => self.notes.push(text),
                    }
                    Ok(())
                }
                "failed" => {
                    // In a task of its own: its rounds go on.
                    let error: Error = read(params["error"].clone()).map_err(wrong)?;
                    self.cx.say(process.raised(&error));
                    Ok(())
                }
                "rounded" => {
                    #[derive(Deserialize)]
                    struct Rounded {
                        round: u64,
                        error: Option<Error>,
                    }
                    let Rounded { round, error } = read(params).map_err(wrong)?;
                    // It may have been cut meanwhile.
                    if round == self.rounds {
                        self.rounded(error);
                    }
                    Ok(())
                }
                other => Err(wrong(format!("there is no {other}"))),
            },
            Heard::Asks {
                id,
                method,
                params,
                pictures,
            } => {
                let wants = Wants {
                    id,
                    method,
                    params,
                    pictures,
                };
                self.asks(wants).map_err(wrong)
            }
        }
    }

    /// Its code has no more to give in this round, or failed.
    fn rounded(&mut self, error: Option<Error>) {
        match error {
            None => {}
            Some(error) if [NO_ANSWER, REFUSED].contains(&error.code) => {
                self.gives(Err(NoAnswer::Failed(error.failed())));
            }
            Some(error) => self.cx.pause(self.call.process.raised(&error)),
        }
        self.is_over(false);
    }

    fn asks(&mut self, wants: Wants) -> Result<(), String> {
        let Wants {
            id,
            method,
            params,
            pictures,
        } = wants;
        let cx = self.cx.clone();
        match &*method {
            "step" => {
                #[derive(Deserialize)]
                struct Gives {
                    round: u64,
                    step: Step,
                }
                let Gives { round, step } = read(params)?;
                // One of a round that was cut is broken off by its code.
                if round == self.rounds {
                    let went = self.gives(Ok(step.into()));
                    self.asked.push(id, async move {
                        match went.await {
                            Ok(()) => Came::Steps(cx.steps().await),
                            Err(_) => pending().await,
                        }
                    });
                }
            }
            "look" => self
                .asked
                .push(id, async move { Came::Look(cx.look().await) }),
            "changed" => self
                .asked
                .push(id, async move { Came::Look(cx.changed().await) }),
            "newest" => self
                .asked
                .push(id, async move { Came::Is(Ok(shown(&cx.newest().await))) }),
            "settled" => self
                .asked
                .push(id, async move { Came::Steps(cx.settled().await) }),
            "zoom" => {
                let part: Rect = read(params["part"].clone())?;
                self.asked.push(id, async move {
                    let part = cx.zoom(part).await;
                    let part = part.map(|picture| (Value::Null, vec![picture]));
                    Came::Is(part.map_err(refused))
                });
            }
            "means" => {
                let step: Given = read::<Step>(params["step"].clone())?.into();
                self.asked.push(id, async move {
                    let means = match &step {
                        Given::Line(line) => means(cx.means(line).await),
                        // It is no action.
                        _ => Value::Null,
                    };
                    Came::Is(Ok((means, Vec::new())))
                });
            }
            "policy_said" => self.asked.push(id, async move {
                cx.policy_said().await;
                Came::Is(Ok((Value::Null, Vec::new())))
            }),
            "policy_due" => self.asked.push(id, async move {
                cx.policy_due().await;
                Came::Is(Ok((Value::Null, Vec::new())))
            }),
            "look_back" => {
                let part: Part = read(params)?;
                self.asked.push(id, async move {
                    looked(match cx.policy_recorded().await {
                        Some(recorded) => Some(recorded.look(part.into()).await),
                        None => None,
                    })
                });
            }
            "try_policy" => {
                let step: Given = read::<Step>(params["step"].clone())?.into();
                let part: Part = read(params)?;
                let change = match step {
                    Given::Policy(Policy::Whole(source)) => Some(Change::Whole(source)),
                    Given::Policy(Policy::Patch(source)) => Some(Change::Patch(source)),
                    Given::Policy(Policy::Back(revision)) => Some(Change::Back(revision)),
                    _ => None,
                };
                self.asked.push(id, async move {
                    let Some(change) = change else {
                        let why = "only a policy, a patch or `back` can be tried";
                        return Came::Is(Err(refused(Refused(why.into()))));
                    };
                    looked(match cx.policy_recorded().await {
                        Some(recorded) => Some(recorded.tries(change, part.into()).await),
                        None => None,
                    })
                });
            }
            "policy_writing" => self.asked.push(id, async move {
                Came::Is(Ok((cx.policy_writing().await.into(), Vec::new())))
            }),
            "on_policy" => {
                #[derive(Deserialize)]
                struct Wrote {
                    said: String,
                }
                let Wrote { said } = read(params)?;
                let read = on_policy(policies::read(&said));
                self.call.answers(id, Ok((read, Vec::new())), None);
            }
            "tools" => self.asked.push(id, async move {
                let tools = cx.tools().await;
                let tools = tools
                    .iter()
                    .map(|one| json!({ "name": one.name, "about": one.about, "by": one.by }));
                Came::Is(Ok((tools.collect(), Vec::new())))
            }),
            "kept_policies" => self.asked.push(id, async move {
                let kept = cx.kept_policies().await;
                let kept = kept.iter().map(|one| {
                    json!({
                        "wanted": one.wanted, "score": one.score, "ran_s": one.ran.as_secs_f64(),
                        "by": one.by, "source": one.source,
                    })
                });
                Came::Is(Ok((kept.collect(), Vec::new())))
            }),
            "tool" => {
                #[derive(Deserialize)]
                struct Named {
                    name: String,
                }
                let Named { name } = read(params)?;
                self.asked.push(id, async move {
                    Came::Is(Ok((json!(cx.tool(&name).await), Vec::new())))
                });
            }
            "asked_as" => {
                #[derive(Deserialize)]
                struct As {
                    model: String,
                    #[serde(flatten)]
                    others: Others,
                }
                let As { model, others } = read(params)?;
                let others = others.into();
                self.asked.push(id, async move {
                    let asked = cx.asked_as(&model, &others).await;
                    Came::Is(asked.map(|asked| pieces(&asked)).map_err(none))
                });
            }
            "pieces" => {
                #[derive(Deserialize)]
                struct Asks {
                    model: String,
                    request: Edited,
                }
                let Asks { model, request } = read(params)?;
                let mut pieces = cx.pieces(&model, request.request(&pictures, &[])?);
                let process = self.call.process.clone();
                self.asked.push(id, async move {
                    while let Some(piece) = pieces.next().await {
                        match piece {
                            Ok(text) => {
                                let piece = json!({ "of": id, "text": text });
                                process.sends(Message::tells("piece", piece));
                            }
                            Err(why) => return Came::Is(Err(none(why))),
                        }
                    }
                    let cut = pieces.stop() != Stop::Complete;
                    Came::Is(Ok((json!({ "cut": cut }), Vec::new())))
                });
            }
            "ask" => {
                #[derive(Deserialize)]
                struct Asks {
                    model: String,
                    text: String,
                    choices: Vec<(String, String)>,
                    about: Vec<Blob>,
                }
                let asks: Asks = read(params)?;
                let shown = asks.about.iter().map(|blob| blob.of(&pictures));
                let shown = shown.collect::<Result<Vec<_>, _>>()?;
                let query = match asks.choices.is_empty() {
                    true => Query::from(asks.text),
                    false => Query::which(asks.text, asks.choices),
                };
                self.asked.push(id, async move {
                    let answer = cx.inquire(&asks.model, shown, query).await;
                    let answer = answer.map(|answer| (answered(&answer), Vec::new()));
                    Came::Is(answer.map_err(none))
                });
            }
            other => return Err(format!("there is no {other}")),
        }
        Ok(())
    }

    fn came(&mut self, id: u64, came: Came) {
        let answer = match came {
            Came::Is(answer) => answer,
            Came::Look(screen) => {
                self.gives(Ok(Given::Look(screen.frame)));
                Ok(shown(&screen))
            }
            Came::Steps(steps) => {
                // By itself: nobody may wait for the answer any more, and it is to be known all the
                // same.
                let steps = self.stepped(steps);
                self.tells("steps", json!({ "steps": steps }));
                Ok((Value::Null, Vec::new()))
            }
            Came::Noted(_, true) => return,
            // Its round was cut first: it goes out with the next.
            Came::Noted(text, false) => return self.notes.push(text),
        };
        self.call.answers(id, answer, None);
    }
}

// ---- the forms of it all ----

/// A step as the file's code gives it.
#[derive(Deserialize)]
struct Step {
    line: String,
    ask: Option<String>,
    by: Option<String>,
    anyway: bool,
    go_on: bool,
    /// What becomes of the policy: its line only names it.
    policy: Option<OfPolicy>,
}

/// [`Policy`], as the file's code calls it.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum OfPolicy {
    Whole(String),
    Patch(String),
    Back(u64),
    Take(u64),
    GoOn(()),
    Stop(String),
}

impl From<Step> for Given {
    fn from(step: Step) -> Self {
        match step.policy {
            Some(policy) => Given::Policy(match policy {
                OfPolicy::Whole(source) => Policy::Whole(source),
                OfPolicy::Patch(source) => Policy::Patch(source),
                OfPolicy::Back(revision) => Policy::Back(revision),
                OfPolicy::Take(number) => Policy::Take(number),
                OfPolicy::GoOn(()) => Policy::GoOn,
                OfPolicy::Stop(why) => Policy::Stop(why),
            }),
            None => Given::Line(Line {
                text: step.line,
                ask: step.ask,
                by: step.by,
                anyway: step.anyway,
                go_on: step.go_on,
            }),
        }
    }
}

impl From<Policy> for OfPolicy {
    fn from(policy: Policy) -> Self {
        match policy {
            Policy::Whole(source) => Self::Whole(source),
            Policy::Patch(source) => Self::Patch(source),
            Policy::Back(revision) => Self::Back(revision),
            Policy::Take(number) => Self::Take(number),
            Policy::GoOn => Self::GoOn(()),
            Policy::Stop(why) => Self::Stop(why),
        }
    }
}

/// Facts in the place of those there are.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Others {
    goal: Option<String>,
    said: Option<Vec<String>>,
    notes: Option<Vec<String>>,
    memories: Option<Vec<u64>>,
    steps: Option<Vec<Before>>,
    whole: Option<usize>,
}

#[derive(Deserialize)]
struct Before {
    line: String,
    ran: bool,
    changed: Option<bool>,
    text: String,
    at_s: f64,
    round: u32,
}

impl From<Others> for Changed {
    fn from(others: Others) -> Self {
        let stepped = |one: Before| Stepped {
            round: one.round,
            line: one.line,
            ran: one.ran,
            changed: one.changed,
            text: one.text,
            at: Duration::try_from_secs_f64(one.at_s).unwrap_or_default(),
        };
        Self {
            goal: others.goal,
            said: others.said,
            notes: others.notes,
            memories: others.memories,
            steps: (others.steps).map(|steps| steps.into_iter().map(stepped).collect()),
            whole: others.whole,
        }
    }
}

fn screen(screen: &Screen, pictures: &mut Pictures) -> Value {
    let controls = screen.controls.iter();
    let controls = controls.map(|one| json!({ "number": one.number, "element": one.element }));
    let window = screen.window.as_ref().map(|front| {
        let window = front.window.as_ref();
        json!({
            "app": front.app,
            "bundle_id": front.bundle_id,
            "pid": front.pid,
            "title": window.and_then(|window| window.title.as_ref()),
        })
    });
    json!({
        "frame": screen.frame,
        "size": screen.size,
        "picture": pictures.put(&screen.picture),
        "controls": controls.collect::<Vec<_>>(),
        "window": window,
        "pointer": screen.pointer,
        "text": *screen.text,
    })
}

pub(crate) fn shown(one: &Screen) -> (Value, Vec<Bytes>) {
    let mut pictures = Pictures::default();
    (screen(one, &mut pictures), pictures.0)
}

fn running(policy: &Running, shown: &[Bytes], pictures: &mut Pictures) -> Value {
    let did = policy.did.iter().map(|one| {
        json!({
            "line": one.line,
            "status": one.status,
            "reason": one.reason,
            "times": one.times,
            "at_s": one.at.as_secs_f64(),
        })
    });
    let tried = policy.tried.iter().map(|one| {
        json!({
            "revision": one.revision,
            "began": one.began,
            "best": one.best,
            "ran_s": one.ran.as_secs_f64(),
        })
    });
    let rounds = policy.rounds.iter().map(|one| {
        json!({
            "from_revision": one.from,
            "to_revision": one.to,
            "by": one.by,
            "score": one.score,
            "held": one.held,
            "ran_s": one.ran_us as f64 / 1e6,
            "why": one.why,
            "over_s": policy.at_s(one.over_us),
        })
    });
    let worth = policy.worth.iter().map(|(revision, one)| {
        json!({
            "revision": revision,
            "score": one.score,
            "error": one.error,
            "better": one.better,
            "rounds": one.rounds,
        })
    });
    let said = (policy.said.iter())
        .map(|one| json!({ "text": one.text, "times": one.times, "at_s": one.at.as_secs_f64() }));
    let failing = policy.failing.as_ref().map(
        |one| json!({ "why": one.why, "times": one.times, "since_s": one.since.as_secs_f64() }),
    );
    let shown = shown.iter().map(|picture| pictures.put(picture));
    json!({
        "revision": policy.revision,
        "same_as": policy.same_as,
        "source": policy.source,
        "state": policy.state,
        "held": policy.held,
        "did": did.collect::<Vec<_>>(),
        "said": said.collect::<Vec<_>>(),
        "score": policy.score,
        "tried": tried.collect::<Vec<_>>(),
        "rounds": rounds.collect::<Vec<_>>(),
        "worth": worth.collect::<Vec<_>>(),
        "lag_ms": policy.lag_ms.map(|(median, _)| median),
        "failing": failing,
        "transactions": policy.transactions,
        "facts": policy.facts,
        "ran_s": policy.ran.as_secs_f64(),
        "ended": policy.ended,
        "text": policies::told(policy),
        "pictures": shown.collect::<Vec<_>>(),
    })
}

fn on_policy(read: policies::Answer) -> Value {
    json!({
        "give": read.give.map(OfPolicy::from),
        "again_s": read.again.map(|again| again.as_secs_f64()),
        "show": read.show,
        "look": read.look.into_iter().map(part_told).collect::<Vec<_>>(),
        "tries": read.tries.map(part_told),
        "put": read.put,
        "learned": read.learned,
    })
}

/// A part of what is recorded of a policy.
fn part_told(span: Span) -> Value {
    let part = span.part.map(|part| [part.x, part.y, part.w, part.h]);
    json!({ "from_s": span.from_s, "to_s": span.to_s, "every_s": span.every_s, "part": part })
}

#[derive(Deserialize)]
struct Part {
    from_s: f64,
    to_s: f64,
    every_s: Option<f64>,
    part: Option<[f64; 4]>,
}

impl From<Part> for Span {
    fn from(part: Part) -> Self {
        Self {
            from_s: part.from_s,
            to_s: part.to_s,
            every_s: part.every_s,
            part: part.part.map(|[x, y, w, h]| Rect { x, y, w, h }),
        }
    }
}

/// What is there to be seen, or that nothing is recorded.
fn looked(looked: Option<Looked>) -> Came {
    let looked = looked.unwrap_or_else(|| Looked {
        text: "Nothing is recorded: no policy of yours runs, or `session.policy.recorded_mb` is 0."
            .into(),
        ..Looked::default()
    });
    let mut pictures = Pictures::default();
    let shown: Vec<Value> = looked
        .pictures
        .iter()
        .map(|one| pictures.put(one))
        .collect();
    let told = json!({ "text": looked.text, "pictures": shown, "ran": looked.ran });
    Came::Is(Ok((told, pictures.0)))
}

fn means(means: Option<Means>) -> Value {
    json!(means.map(|means| json!({
        "kind": means.kind,
        "point": means.point,
        "control": means.control.map(|(number, name)| json!({ "number": number, "name": name })),
    })))
}

fn pieces(asked: &AskedAs) -> (Value, Vec<Bytes>) {
    let mut pictures = Pictures::default();
    let past = asked.past.iter().map(|turn| turn_told(turn, &mut pictures));
    let past: Vec<_> = past.collect();
    let told = json!({
        "system": asked.system,
        "task": asked.task,
        "older": asked.older,
        "past": past,
        "notes": asked.notes,
        "before": asked.before.as_ref().map(|turn| turn_told(turn, &mut pictures)),
        "now": turn_told(&asked.now, &mut pictures),
        "max_output_tokens": asked.max_output_tokens,
    });
    (told, pictures.0)
}
