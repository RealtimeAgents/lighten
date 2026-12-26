//! The steps of a hand and of a round whose code is the file's.
//!
//! Each is a future of the session's, like that of one written in Rust, and what the file's code
//! asks for meanwhile is asked from inside it. The action, the places, the permits and what was
//! sent stay here: that code has their numbers. When it is over, or the session drops it, they are
//! gone.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bytes::Bytes;
use ra_core::cx::{Cx, NoAnswer, Refused, Step};
use ra_core::hand::{Check, Effect, HandLimits, Outcome, Permit, Place, Proposal, Sent};
use ra_core::round::{Reply, RoundLimits, View};
use ra_model::{Effort, ErrorKind, Part, Request, Role, Turn};
use ra_protocol::{FrameId, Point, Rect};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::host::{Host, OfSteps};
use crate::member::{none, refused};
use crate::process::{Asked, Heard};
use crate::think::shown;
use crate::wire::{Answer, Blob, CANCEL, Error, NO_ANSWER, Pictures, REFUSED, read};

/// After which actions the rest of a reply waits: all, none, or those of these kinds.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Waits {
    All(bool),
    After(HashSet<String>),
}

impl Default for Waits {
    fn default() -> Self {
        Self::All(false)
    }
}

/// Why a step of the file's code came to nothing.
pub(crate) enum Failed {
    /// It says so itself, and why.
    Refused(String),
    /// A model did not answer it, and why.
    NoAnswer(Error),
    /// The code failed, which the user is told.
    Broke,
}

impl Failed {
    pub fn why(self) -> String {
        match self {
            Failed::Refused(why) => why,
            Failed::NoAnswer(error) => error.message,
            Failed::Broke => "the code that was asked about it failed".into(),
        }
    }
}

// ---- the hand ----

pub(crate) struct Hand {
    host: Arc<Host>,
    of: OfSteps,
    limits: HandLimits,
}

impl Hand {
    pub fn new(host: Arc<Host>, of: OfSteps, limits: HandLimits) -> Self {
        Self { host, of, limits }
    }
}

impl ra_core::hand::Hand for Hand {
    fn name(&self) -> &str {
        &self.of.name
    }

    fn limits(&self) -> HandLimits {
        self.limits
    }

    fn find(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>) -> Step<Result<Place<'static>, Refused>> {
        if !self.of.rewrites("find") {
            return Step::Base;
        }
        let mut under = Under::new(&self.host, cx);
        let (mut params, pictures) = under.proposal(a, None);
        params["object"] = self.of.object.into();
        Step::later(async move {
            let found = under.asks("find", params, pictures).await;
            let place = found.and_then(|(place, _)| under.is_to(|under| under.place(place)));
            place.map_err(|why| Refused(why.why()))
        })
    }

    fn act(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>, at: &Place<'_>) -> Step<Outcome> {
        if !self.of.rewrites("act") {
            return Step::Base;
        }
        let mut under = Under::new(&self.host, cx);
        let (mut params, pictures) = under.proposal(a, Some(at));
        params["object"] = self.of.object.into();
        Step::later(async move {
            let sent = under.asks("act", params, pictures).await;
            let sent = sent.and_then(|(sent, _)| under.is_to(|under| under.sent(sent).cloned()));
            sent.map_err(|why| Refused(why.why()))
        })
    }

    fn check(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>, at: &Place<'_>) -> Step<Check> {
        if !self.of.rewrites("check") {
            return Step::Base;
        }
        let mut under = Under::new(&self.host, cx);
        let (mut params, pictures) = under.proposal(a, Some(at));
        params["object"] = self.of.object.into();
        let line = a.line().trim().to_string();
        Step::later(async move {
            let check = under.asks("check", params, pictures).await;
            let check = check.and_then(|(check, _)| {
                under.is_to(|_| {
                    let Said { kind, text } = read(check)?;
                    Ok(match &*kind {
                        "go" => Check::Go,
                        "ask" => Check::Ask(text),
                        "no" => Check::No(text),
                        other => return Err(format!("a check is no {other}")),
                    })
                })
            });
            match check {
                Ok(check) => check,
                // As when it takes too long.
                Err(Failed::NoAnswer(_)) => {
                    Check::Ask(format!("`{line}` could not be checked. Do it?"))
                }
                Err(why) => Check::No(why.why()),
            }
        })
    }

    fn verify(self: Arc<Self>, cx: &Cx, sent: &Sent<'_>) -> Step<Effect> {
        if !self.of.rewrites("verify") {
            return Step::Base;
        }
        let mut under = Under::new(&self.host, cx);
        let looks = sent.ran().expect("it ran").looks().clone();
        let (sent, pictures) = under.sends(sent.clone().into_owned());
        let params = json!({ "object": self.of.object, "who": cx.who(), "sent": sent });
        Step::later(async move {
            let effect = under.asks("verify", params, pictures).await;
            let effect = effect.and_then(|(effect, _)| {
                under.is_to(|_| {
                    let Told { changed, text } = read(effect)?;
                    Ok(Effect { changed, text })
                })
            });
            // As when it takes too long.
            effect.unwrap_or(looks)
        })
    }

    fn wait_for_effect(&self, a: &Proposal<'_>) -> bool {
        match &self.of.waits {
            Waits::All(waits) => *waits,
            Waits::After(kinds) => kinds.contains(a.action().kind()),
        }
    }
}

// ---- the round ----

pub(crate) struct Round {
    host: Arc<Host>,
    of: OfSteps,
    limits: RoundLimits,
}

impl Round {
    pub fn new(host: Arc<Host>, of: OfSteps, limits: RoundLimits) -> Self {
        Self { host, of, limits }
    }
}

impl ra_core::round::Round for Round {
    fn name(&self) -> &str {
        &self.of.name
    }

    fn limits(&self) -> RoundLimits {
        self.limits
    }

    fn see(self: Arc<Self>, cx: &Cx, view: &View<'_>) -> Step<View<'static>> {
        if !self.of.rewrites("see") {
            return Step::Base;
        }
        let base = view.clone().into_owned();
        let mut under = Under::new(&self.host, cx);
        let (view, pictures) = under.shows(base.clone());
        let params = json!({ "object": self.of.object, "view": view });
        Step::later(async move {
            let seen = under.asks("see", params, pictures).await;
            let seen = seen
                .and_then(|(edits, pictures)| under.is_to(|under| under.edited(edits, &pictures)));
            seen.unwrap_or(base)
        })
    }

    fn decide(self: Arc<Self>, cx: &Cx, view: &View<'_>) -> Step<Result<Reply, NoAnswer>> {
        if !self.of.rewrites("decide") {
            return Step::Base;
        }
        let mut under = Under::new(&self.host, cx);
        let (view, pictures) = under.shows(view.clone().into_owned());
        let params = json!({ "object": self.of.object, "view": view });
        Step::later(async move {
            let reply = under.asks("decide", params, pictures).await;
            let reply = reply.and_then(|(text, _)| under.is_to(|_| read(text)));
            match reply {
                Ok(text) => Ok(Reply { text }),
                Err(Failed::NoAnswer(error)) => Err(NoAnswer::Failed(error.failed())),
                Err(why) => {
                    let error = ra_model::Error::new(ErrorKind::Refused, why.why());
                    Err(NoAnswer::Failed(error))
                }
            }
        })
    }
}

// ---- one step ----

/// A step under way, and what its code has the numbers of.
pub(crate) struct Under {
    host: Arc<Host>,
    cx: Cx,
    a: Option<Proposal<'static>>,
    places: Vec<Place<'static>>,
    permits: HashMap<usize, Permit>,
    /// How many permits there were.
    permitted: usize,
    sent: Vec<Sent<'static>>,
    view: Option<View<'static>>,
    /// The pictures of the view, which its code names by their places when it gives them back.
    had: Vec<Bytes>,
}

/// What came of something its code asked for.
enum Came {
    Place(Result<Place<'static>, Refused>),
    Permit(Result<Permit, Refused>),
    Sent(Outcome),
    /// The view cut down, or that it could not be.
    View(Option<View<'static>>),
    Is(Answer),
}

/// A check.
#[derive(Deserialize)]
struct Said {
    kind: String,
    text: String,
}

/// What a hand says is different after an action.
#[derive(Deserialize)]
struct Told {
    changed: bool,
    text: String,
}

impl Under {
    pub fn new(host: &Arc<Host>, cx: &Cx) -> Self {
        Self {
            host: host.clone(),
            cx: cx.clone(),
            a: None,
            places: Vec::new(),
            permits: HashMap::new(),
            permitted: 0,
            sent: Vec::new(),
            view: None,
            had: Vec::new(),
        }
    }

    /// Has the file's code do `method`, and serves what it asks for until it is done.
    pub async fn asks(
        &mut self,
        method: &'static str,
        params: Value,
        pictures: Pictures,
    ) -> Result<(Value, Vec<Bytes>), Failed> {
        let process = match self.host.up().await {
            Ok(process) => process,
            Err(why) => return Err(self.broke(why)),
        };
        let mut call = process.calls(method, params, pictures, None);
        let mut asked = Asked::default();
        loop {
            let heard = tokio::select! {
                biased;
                (id, came) = asked.next() => {
                    call.answers(id, self.came(came), None);
                    continue;
                }
                heard = call.next() => heard,
            };
            let served = match heard {
                Err(why) => return Err(self.broke(why)),
                Ok(Heard::Over(Ok(answer))) => return Ok(answer),
                Ok(Heard::Over(Err(error))) => {
                    return Err(match error.code {
                        REFUSED => Failed::Refused(error.message),
                        NO_ANSWER => Failed::NoAnswer(error),
                        _ => self.broke(process.raised(&error)),
                    });
                }
                Ok(Heard::Tells { method, params }) => match &*method {
                    CANCEL => asked.breaks_off(params),
                    "say" => read(params).map(|Text { text }| self.cx.say(text)),
                    other => Err(format!("there is no {other}")),
                },
                Ok(Heard::Asks {
                    id,
                    method,
                    params,
                    pictures,
                }) => self.serves(&mut asked, id, &method, params, &pictures),
            };
            if let Err(wrong) = served {
                return Err(self.broke(process.raised(&Error::new(0, wrong))));
            }
        }
    }

    /// The code failed.
    fn broke(&self, why: String) -> Failed {
        self.cx.pause(why);
        Failed::Broke
    }

    /// What the code gave in the end as what it is to be.
    pub fn is_to<T>(
        &mut self,
        be: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, Failed> {
        be(self).map_err(|wrong| self.broke(format!("{wrong}.")))
    }

    fn serves(
        &mut self,
        asked: &mut Asked<Came>,
        id: u64,
        method: &str,
        params: Value,
        pictures: &[Bytes],
    ) -> Result<(), String> {
        #[derive(Deserialize)]
        struct On {
            confirm: Option<String>,
            #[serde(default)]
            at: Value,
        }
        let cx = self.cx.clone();
        match method {
            "base_find" => {
                let On { confirm, .. } = read(params)?;
                let a = self.a(confirm)?;
                asked.push(id, async move { Came::Place(cx.base_find(&a).await) });
            }
            "base_act" | "base_check" | "permit" => {
                let On { confirm, at } = read(params)?;
                let (a, at) = (self.a(confirm)?, self.place(at)?);
                match method {
                    "base_act" => {
                        asked.push(id, async move { Came::Sent(cx.base_act(&a, &at).await) });
                    }
                    "permit" => {
                        asked.push(id, async move { Came::Permit(cx.permit(&a, &at).await) });
                    }
                    _ => asked.push(id, async move {
                        let (kind, text) = match cx.base_check(&a, &at).await {
                            Check::Go => ("go", String::new()),
                            Check::Ask(question) => ("ask", question),
                            Check::No(why) => ("no", why),
                        };
                        Came::Is(Ok((json!({ "kind": kind, "text": text }), Vec::new())))
                    }),
                }
            }
            "send" => {
                #[derive(Deserialize)]
                struct With {
                    permit: usize,
                }
                let With { permit: number } = read(params)?;
                let permit = self.permits.remove(&number);
                let why = match number < self.permitted {
                    true => "this permit was used",
                    false => "there is no such permit",
                };
                asked.push(id, async move {
                    Came::Sent(match permit {
                        Some(permit) => cx.send(permit).await,
                        None => Err(Refused(why.into())),
                    })
                });
            }
            "effect" => {
                let sent = self.sent(params)?.clone();
                asked.push(id, async move {
                    let effect = cx.effect(&sent).await;
                    Came::Is(Ok((json!(effect), Vec::new())))
                });
            }
            "ask" => {
                #[derive(Deserialize)]
                struct Ask {
                    model: String,
                    request: Edited,
                }
                let Ask { model, request } = read(params)?;
                let request = request.request(pictures, &self.had)?;
                asked.push(id, async move {
                    let answer = cx.ask(&model, request).await;
                    Came::Is(match answer {
                        Ok(answer) => Ok((answer.text.into(), Vec::new())),
                        Err(why) => Err(none(why)),
                    })
                });
            }
            "base_decide" => {
                let view = self.edited(params, pictures)?;
                asked.push(id, async move {
                    Came::Is(match cx.base_decide(&view).await {
                        Ok(reply) => Ok((reply.text.into(), Vec::new())),
                        Err(why) => Err(none(why)),
                    })
                });
            }
            "only" => {
                let part: Rect = read(params["part"].clone())?;
                let mut view = self.edited(params, pictures)?;
                asked.push(id, async move {
                    // It takes some milliseconds, which the session does not wait for.
                    let cut = tokio::task::spawn_blocking(move || view.only(part).then_some(view));
                    Came::View(cut.await.expect("it does not panic"))
                });
            }
            "zoom" => {
                let part: Rect = read(params["part"].clone())?;
                asked.push(id, async move {
                    let part = cx.zoom(part).await;
                    let part = part.map(|picture| (Value::Null, vec![picture]));
                    Came::Is(part.map_err(refused))
                });
            }
            "screen" => asked.push(id, async move { Came::Is(Ok(shown(&cx.newest().await))) }),
            "screens" => {
                let mut pictures = Pictures::default();
                let past = cx.screens();
                let past = past.iter().map(|past| {
                    json!({
                        "at_s": past.at.as_secs_f64(), "frame": past.frame,
                        "picture": pictures.put(&past.picture),
                    })
                });
                let past: Value = past.collect();
                asked.push(id, async move { Came::Is(Ok((past, pictures.0))) });
            }
            "let_act" => {
                #[derive(Deserialize)]
                struct To {
                    member: String,
                }
                let To { member } = read(params)?;
                asked.push(id, async move {
                    let given = cx.let_act(&member).await;
                    Came::Is(given.map(|()| (Value::Null, Vec::new())).map_err(refused))
                });
            }
            other => return Err(format!("there is no {other}")),
        }
        Ok(())
    }

    /// What its code is told of it, and the number it has it by.
    fn came(&mut self, came: Came) -> Answer {
        Ok(match came {
            Came::Is(answer) => return answer,
            Came::Place(place) => (self.found(place.map_err(refused)?), Vec::new()),
            Came::Permit(permit) => {
                self.permits
                    .insert(self.permitted, permit.map_err(refused)?);
                self.permitted += 1;
                ((self.permitted - 1).into(), Vec::new())
            }
            Came::Sent(sent) => {
                let (sent, pictures) = self.sends(sent.map_err(refused)?);
                (sent, pictures.0)
            }
            Came::View(None) => (Value::Null, Vec::new()),
            Came::View(Some(view)) => {
                let (view, pictures) = self.shows(view);
                (view, pictures.0)
            }
        })
    }

    // ---- what its code has numbers of ----

    fn proposal(&mut self, a: &Proposal<'_>, at: Option<&Place<'_>>) -> (Value, Pictures) {
        let mut pictures = Pictures::default();
        pictures.put(a.picture());
        self.a = Some(a.clone().into_owned());
        let at = at.map(|at| self.found(at.clone().into_owned()));
        let a = json!({
            "who": a.who(),
            "line": a.line(),
            "action": a.action(),
            "confirm": a.confirm(),
            "goal": a.goal(),
            "frame": a.frame(),
        });
        (json!({ "a": a, "at": at }), pictures)
    }

    /// The action, with the question its code has the user asked before it.
    fn a(&self, confirm: Option<String>) -> Result<Proposal<'static>, String> {
        let mut a = self.a.clone().ok_or("this step is about no action")?;
        if let Some(question) = confirm {
            a.ask_first(question);
        }
        Ok(a)
    }

    fn found(&mut self, place: Place<'static>) -> Value {
        let found = json!({
            "number": self.places.len(),
            "point": place.point(),
            "control": place.control(),
            "words": place.words(),
        });
        self.places.push(place);
        found
    }

    /// One it was given, or one of its own.
    fn place(&self, place: Value) -> Result<Place<'static>, String> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Where {
            Given { number: usize },
            Own { point: Point, frame: FrameId },
        }
        match read(place)? {
            Where::Own { point, frame } => Ok(Place::at(point, frame)),
            Where::Given { number } => {
                let place = self.places.get(number).cloned();
                place.ok_or("this place is another step's".into())
            }
        }
    }

    fn sends(&mut self, sent: Sent<'static>) -> (Value, Pictures) {
        let mut pictures = Pictures::default();
        let ran = sent.ran().map(|ran| {
            json!({
                "before": ran.before().map(|picture| pictures.put(picture)),
                "after": pictures.put(ran.after()),
                "looks": ran.looks(),
                "beside": ran.beside(),
            })
        });
        let told = json!({
            "number": self.sent.len(),
            "id": sent.id(),
            "line": sent.line(),
            "action": sent.action(),
            "ran": ran,
        });
        self.sent.push(sent);
        (told, pictures)
    }

    fn sent(&self, params: Value) -> Result<&Sent<'static>, String> {
        #[derive(Deserialize)]
        struct Which {
            sent: usize,
        }
        let Which { sent } = read(params)?;
        let sent = self.sent.get(sent);
        sent.ok_or("this action was sent in another step".into())
    }

    fn shows(&mut self, mut view: View<'static>) -> (Value, Pictures) {
        let mut pictures = Pictures::default();
        let backup = view
            .backup_mut()
            .map(|request| asked(request, &mut pictures));
        let controls: Vec<Value> = (view.controls().iter())
            .map(|one| json!({ "number": one.number, "element": one.element }))
            .collect();
        let told = json!({
            "who": view.who(),
            "acts": view.acts(),
            "model": view.model(),
            "frame": view.frame(),
            "shown": view.shown(),
            "controls": controls,
            "request": asked(view.request(), &mut pictures),
            "backup": backup,
        });
        self.had.clone_from(&pictures.0);
        self.view = Some(view);
        (told, pictures)
    }

    /// The view with what its code made of the requests.
    fn edited(&self, edits: Value, pictures: &[Bytes]) -> Result<View<'static>, String> {
        #[derive(Deserialize)]
        struct Edits {
            request: Edited,
            backup: Option<Edited>,
        }
        let Edits { request, backup } = read(edits)?;
        let mut view = self.view.clone().ok_or("this step has no view")?;
        *view.request_mut() = request.request(pictures, &self.had)?;
        if let Some((request, edited)) = view.backup_mut().zip(backup) {
            *request = edited.request(pictures, &self.had)?;
        }
        Ok(view)
    }
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

pub(crate) fn turn_told(turn: &Turn, pictures: &mut Pictures) -> Value {
    let parts = turn.parts.iter().map(|part| match part {
        Part::Text(text) => json!(text),
        Part::Jpeg(picture) => pictures.put(picture),
    });
    let parts: Vec<Value> = parts.collect();
    let role = match turn.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    json!({ "role": role, "parts": parts })
}

fn asked(request: &Request, pictures: &mut Pictures) -> Value {
    let turns = request.turns.iter();
    let turns: Vec<Value> = turns.map(|turn| turn_told(turn, pictures)).collect();
    json!({
        "system": request.system,
        "turns": turns,
        "max_output_tokens": request.max_output_tokens,
        "effort": request.effort.map(Effort::word),
    })
}

/// A request as the file's code gives it.
#[derive(Deserialize)]
pub(crate) struct Edited {
    system: String,
    turns: Vec<EditedTurn>,
    max_output_tokens: u32,
    effort: Option<Effort>,
}

#[derive(Deserialize)]
struct EditedTurn {
    role: String,
    parts: Vec<EditedPart>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EditedPart {
    Text(String),
    /// A picture of the view's, by its place there.
    Had {
        had: usize,
    },
    Own(Blob),
}

impl Edited {
    pub fn request(self, pictures: &[Bytes], had: &[Bytes]) -> Result<Request, String> {
        let part = |part| {
            Ok(match part {
                EditedPart::Text(text) => Part::Text(text),
                EditedPart::Own(blob) => Part::Jpeg(blob.of(pictures)?),
                EditedPart::Had { had: at } => {
                    let picture = had.get(at).ok_or("this picture is another step's")?;
                    Part::Jpeg(picture.clone())
                }
            })
        };
        let turns = self.turns.into_iter().map(|turn| {
            let role = match &*turn.role {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                other => {
                    return Err(format!(
                        "a turn is the user's or the assistant's, not {other}"
                    ));
                }
            };
            let parts = turn.parts.into_iter().map(part);
            Ok(Turn {
                role,
                parts: parts.collect::<Result<_, String>>()?,
            })
        });
        Ok(Request {
            system: self.system,
            turns: turns.collect::<Result<_, _>>()?,
            max_output_tokens: self.max_output_tokens,
            effort: self.effort,
        })
    }
}
