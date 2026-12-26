//! A member whose code is the file's.
//!
//! What that code asks of the session is asked here, from inside [`Member::run`]: so while the
//! task is paused nothing of it is done, and when the work is stopped all of it is dropped. What
//! comes to that code on its way there counts as not heard ([`Cx::hears`]) until it has done
//! all it does about it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ra_core::ability::{self, Ability, Said, Votes};
use ra_core::cx::{NoAnswer, Refused};
use ra_core::member::{
    By, Cx, Did, Done, Event, Events, Goal, Hears, Job, Member, Query, Screen, Screens, Words,
};
use ra_model::Verdict;
use ra_protocol::{Changed, FrameId};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::host::{Host, OfMember};
use crate::process::{Asked, Call, Heard, Process};
use crate::wire::{
    Answer, Blob, CANCEL, Error, Failure, Message, NO_ANSWER, Pictures, REFUSED, Raised, Settle,
    read,
};

pub(crate) struct Written {
    host: Arc<Host>,
    of: OfMember,
    /// Its run under way, or the last: what is not heard yet when it is over counts so until the
    /// session knows that it is over, or one who works for it would be asked for nothing.
    under: Mutex<Option<Under>>,
}

struct Under {
    process: Arc<Process>,
    call: u64,
    /// What went to its code and is not heard yet.
    hears: HashMap<u64, Hears>,
    /// The words it was told, to pass on.
    words: HashMap<u64, Words>,
    tokens: u64,
}

impl Under {
    /// The number by which its code says that it has heard what goes to it now.
    fn token(&mut self, cx: &Cx) -> u64 {
        self.tokens += 1;
        self.hears.insert(self.tokens, cx.hears());
        self.tokens
    }
}

impl Written {
    pub fn new(host: Arc<Host>, of: OfMember) -> Self {
        Self {
            host,
            of,
            under: Mutex::default(),
        }
    }

    fn under(&self) -> std::sync::MutexGuard<'_, Option<Under>> {
        self.under.lock().expect("no holder panics")
    }
}

impl Member for Written {
    fn members(&self) -> Vec<String> {
        self.of.members.clone()
    }

    async fn run(&self, cx: &Cx, goal: Goal) -> Done {
        loop {
            match self.runs(cx, &goal).await {
                Ok(done) => return done,
                Err(why) => cx.pause(why).await,
            }
        }
    }

    fn told(&self, cx: &Cx, words: Words) {
        let mut under = self.under();
        let Some(under) = under.as_mut().filter(|_| self.of.told) else {
            return cx.pass_on(words);
        };
        let token = under.token(cx);
        let by = match words.by() {
            By::User => None,
            By::Member(name) => Some(name),
        };
        let told = json!({
            "call": under.call,
            "number": token,
            "text": words.text,
            "by": by,
            "instructs": words.instructs(),
        });
        under.words.insert(token, words);
        let settle = Settle {
            call: under.call,
            token,
        };
        (under.process).sends(Message::tells("told", told).settled(settle));
    }
}

impl Written {
    /// From the beginning, with all the user has said by now. An error is for the user: its code
    /// failed, and what it had given out is stopped.
    async fn runs(&self, cx: &Cx, goal: &Goal) -> Result<Done, String> {
        let process = self.host.up().await?;
        let mut under = Under {
            process: process.clone(),
            call: 0,
            hears: HashMap::new(),
            words: HashMap::new(),
            tokens: 0,
        };
        let token = under.token(cx);
        let task = cx.task();
        let user: Vec<&String> = std::iter::once(&task.text).chain(&task.user).collect();
        let params = json!({
            "object": self.of.object,
            "who": cx.who(),
            "what": goal.what,
            "user": user,
        });
        let mut call = process.calls("run", params, Pictures::default(), Some(token));
        under.call = call.number;
        *self.under() = Some(under);

        let mut work = Work {
            cx,
            jobs: HashMap::new(),
            streams: HashMap::new(),
            asked: Asked::default(),
        };
        let done = self.serves(&mut work, &mut call).await;
        if done.is_err() {
            for job in work.jobs.values() {
                job.stop();
            }
        }
        done
    }

    async fn serves(&self, work: &mut Work<'_>, call: &mut Call) -> Result<Done, String> {
        loop {
            let heard = tokio::select! {
                biased;
                (id, (answer, tells)) = work.asked.next() => {
                    let settle = match (tells, &mut *self.under()) {
                        (true, Some(under)) => Some(under.token(work.cx)),
                        _ => None,
                    };
                    call.answers(id, answer, settle);
                    continue;
                }
                heard = call.next() => heard?,
            };
            let wrong = |error: String| {
                let error = Error::new(0, error);
                call.process.raised(&error)
            };
            match heard {
                Heard::Over(Ok((done, _))) => {
                    return read::<Over>(done).map(Over::done).map_err(wrong);
                }
                Heard::Over(Err(error)) => return Err(call.process.raised(&error)),
                Heard::Tells { method, params } => {
                    self.hears(work, &method, params).map_err(wrong)?;
                }
                Heard::Asks {
                    id,
                    method,
                    params,
                    pictures,
                } => work.asks(id, &method, params, &pictures).map_err(wrong)?,
            }
        }
    }

    /// Something it says and waits for no answer to.
    fn hears(&self, work: &mut Work<'_>, method: &str, params: Value) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Text {
            #[serde(default)]
            job: u64,
            #[serde(default)]
            words: u64,
            text: String,
        }
        #[derive(Deserialize)]
        struct Stream {
            stream: u64,
            #[serde(default)]
            job: u64,
            #[serde(default)]
            seconds: f64,
        }
        #[derive(Deserialize)]
        struct Of {
            job: u64,
        }
        let cx = work.cx;
        match method {
            "settled" => {
                let Settle { token, .. } = read(params)?;
                if let Some(under) = &mut *self.under() {
                    under.hears.remove(&token);
                }
            }
            CANCEL => work.asked.breaks_off(params)?,
            "say" => cx.say(read::<Text>(params)?.text),
            "report" => cx.report(read::<Text>(params)?.text),
            "pass_on" => {
                let Text { words, text, .. } = read(params)?;
                let told =
                    (self.under().as_ref()).and_then(|under| under.words.get(&words).cloned());
                let mut told = told.ok_or("there are no such words")?;
                told.text = text;
                cx.pass_on(told);
            }
            "tell" => {
                let Text { job, text, .. } = read(params)?;
                work.job(job)?.tell(text);
            }
            "instruct" => {
                let Text { job, text, .. } = read(params)?;
                work.job(job)?.instruct(text);
            }
            "stop" => work.job(read::<Of>(params)?.job)?.stop(),
            "changes" | "every" | "events" => {
                let Stream {
                    stream,
                    job,
                    seconds,
                } = read(params)?;
                let opened = match method {
                    "changes" => Opened::Screens(Arc::new(Shared::new(cx.changes()))),
                    "events" => Opened::Events(Arc::new(Shared::new(work.job(job)?.events()))),
                    _ => {
                        let period = Duration::try_from_secs_f64(seconds);
                        let period = period.map_err(|error| error.to_string())?;
                        Opened::Screens(Arc::new(Shared::new(cx.every(period))))
                    }
                };
                work.streams.insert(stream, opened);
            }
            other => return Err(format!("there is no {other}")),
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Over {
    ok: bool,
    text: String,
}

impl Over {
    fn done(self) -> Done {
        let Self { ok, text } = self;
        Done {
            ok,
            text: text.into(),
        }
    }
}

/// What one run of its code has asked for.
struct Work<'a> {
    cx: &'a Cx,
    jobs: HashMap<u64, Arc<Job>>,
    streams: HashMap<u64, Opened>,
    /// What is answered, and whether that is something its code has to have heard before those who
    /// work for it go on.
    asked: Asked<(Answer, bool)>,
}

type Shared<T> = tokio::sync::Mutex<T>;

enum Opened {
    Screens(Arc<Shared<Screens>>),
    Events(Arc<Shared<Events>>),
}

#[derive(Deserialize)]
struct Shown {
    frame: FrameId,
    picture: Blob,
}

impl Shown {
    fn screen(self, pictures: &[Bytes]) -> Result<Screen, String> {
        Ok(Screen {
            frame: self.frame,
            picture: self.picture.of(pictures)?,
            changed: Changed::Nothing {},
        })
    }
}

impl Work<'_> {
    fn job(&self, number: u64) -> Result<&Arc<Job>, String> {
        self.jobs.get(&number).ok_or("there is no such job".into())
    }

    /// What answers a request of its code's.
    fn asks(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
        pictures: &[Bytes],
    ) -> Result<(), String> {
        let cx = self.cx.clone();
        match method {
            "work" | "start" => {
                #[derive(Deserialize)]
                struct Given {
                    member: String,
                    goal: String,
                }
                let Given { member, goal } = read(params)?;
                let job = Arc::new(match method {
                    "work" => cx.work(&member, goal),
                    _ => cx.start(&member, goal),
                });
                self.jobs.insert(id, job.clone());
                self.asked.push(id, async move {
                    let done = job.done().await;
                    (Ok((over(&done), Vec::new())), true)
                })
            }
            "next" => {
                #[derive(Deserialize)]
                struct Next {
                    stream: u64,
                }
                let Next { stream } = read(params)?;
                let stream = self.streams.get(&stream).ok_or("there is no such stream")?;
                match stream {
                    Opened::Screens(screens) => {
                        let screens = screens.clone();
                        self.asked.push(id, async move {
                            let screen = screens.lock().await.next().await;
                            (Ok(shown(&screen)), false)
                        })
                    }
                    Opened::Events(events) => {
                        let events = events.clone();
                        self.asked.push(id, async move {
                            let mut events = events.lock().await;
                            let event = loop {
                                match events.next().await.map(happened) {
                                    Some(None) => {}
                                    event => break event.flatten(),
                                }
                            };
                            (Ok((event.unwrap_or(Value::Null), Vec::new())), true)
                        })
                    }
                }
            }
            "screen" => {
                // In Rust nobody is asked either between the screen and what is made of it.
                (self.asked).push(id, async move { (Ok(shown(&cx.screen().await)), true) })
            }
            "ask" => {
                #[derive(Deserialize)]
                struct Whom {
                    votes: Vec<String>,
                    /// 0: one is asked, and there is no vote.
                    need: usize,
                }
                #[derive(Deserialize)]
                struct Ask {
                    whom: Whom,
                    screen: Shown,
                    text: String,
                    choices: Vec<(String, String)>,
                }
                let Ask {
                    whom: Whom { votes, need },
                    screen,
                    text,
                    choices,
                } = read(params)?;
                let screen = screen.screen(pictures)?;
                let query = match choices.is_empty() {
                    true => Query::from(text),
                    false => Query::which(text, choices),
                };
                self.asked.push(id, async move {
                    let asked = async {
                        let mut of = Vec::new();
                        for model in &votes {
                            of.push(cx.ability(model)?);
                        }
                        let whom: Arc<dyn Ability> = match need {
                            0 => of.remove(0),
                            _ => Arc::new(Votes { of, need }),
                        };
                        cx.ask(whom, &screen, query).await
                    };
                    let answer = asked.await.map(|answer| (answered(&answer), Vec::new()));
                    (answer.map_err(none), false)
                })
            }
            "write" => {
                #[derive(Deserialize)]
                struct Write {
                    model: String,
                    screens: Vec<Shown>,
                    text: String,
                }
                let Write {
                    model,
                    screens,
                    text,
                } = read(params)?;
                let screens = screens.into_iter().map(|one| one.screen(pictures));
                let screens = screens.collect::<Result<Vec<_>, _>>()?;
                self.asked.push(id, async move {
                    let written = cx.write(&model, &screens, text).await;
                    let written = written.map(|text| (text.into(), Vec::new()));
                    (written.map_err(none), false)
                })
            }
            "let_act" => {
                #[derive(Deserialize)]
                struct To {
                    member: String,
                }
                let To { member } = read(params)?;
                self.asked.push(id, async move {
                    let given = cx.let_act(&member).await;
                    let given = given.map(|()| (Value::Null, Vec::new()));
                    (given.map_err(refused), false)
                })
            }
            "ask_user" => {
                #[derive(Deserialize)]
                struct Text {
                    text: String,
                }
                let Text { text } = read(params)?;
                self.asked.push(id, async move {
                    let said = cx.ask_user(text).await;
                    (Ok((said.into(), Vec::new())), false)
                })
            }
            other => return Err(format!("there is no {other}")),
        }
        Ok(())
    }
}

fn over(done: &Done) -> Value {
    json!({ "ok": done.ok, "text": done.text })
}

fn shown(screen: &Screen) -> (Value, Vec<Bytes>) {
    let shown = json!({ "frame": screen.frame, "changed": screen.changed });
    (shown, vec![screen.picture.clone()])
}

/// `None` for what a Python file is not told of.
fn happened(event: Event) -> Option<Value> {
    let who = event.who;
    let told = match event.did {
        Did::Sent(text) => json!({ "who": who, "kind": "sent", "text": text }),
        Did::Round {
            lines,
            ran,
            refused,
            changed,
            idle,
            ..
        } => json!({
            "who": who, "kind": "round", "lines": lines, "ran": ran, "refused": refused,
            "changed": changed, "idle": idle > 0,
        }),
        Did::Said(text) => json!({ "who": who, "kind": "said", "text": text }),
        Did::Asked(text) => json!({ "who": who, "kind": "asked", "text": text }),
        Did::Reports(text) => json!({ "who": who, "kind": "reports", "text": text }),
        Did::Gave { to, what } => json!({ "who": who, "kind": "gave", "to": to, "text": what }),
        Did::Over { of, done } => {
            json!({ "who": who, "kind": "over", "of": of, "done": over(&done) })
        }
        Did::Waited | Did::HandsOver(_) | Did::Stalled { .. } => return None,
    };
    Some(told)
}

pub(crate) fn answered(answer: &ability::Answer) -> Value {
    let said = match &answer.said {
        Said::Is(Verdict::Yes) => Some("yes"),
        Said::Is(Verdict::No) => Some("no"),
        Said::Is(Verdict::Unsure) => Some("unsure"),
        Said::Chosen { choice, .. } => Some(choice.as_str()),
        // The rest is asked for by no [`Query`], or is no answer.
        _ => None,
    };
    let likely: HashMap<_, _> = match &answer.said {
        Said::Chosen { likely, .. } => likely.iter().cloned().collect(),
        _ => HashMap::new(),
    };
    json!({
        "is_for": answer.is_for(),
        "said": said,
        "sure": answer.sure,
        "why": answer.why,
        "likely": likely,
    })
}

pub(crate) fn none(none: NoAnswer) -> Error {
    let mut failure = None;
    let why = match none {
        NoAnswer::NoModel(name) => format!("the session has no model {name}"),
        NoAnswer::Budget => "it can cost more than is left of the budget".into(),
        NoAnswer::Failed(error) => {
            failure = Some(Failure::from(&error));
            error.message.unwrap_or(error.detail).into()
        }
        NoAnswer::Over => "what it was for is over".into(),
    };
    let data = Raised {
        failure,
        ..Raised::default()
    };
    Error {
        data: Some(data),
        ..Error::new(NO_ANSWER, why)
    }
}

pub(crate) fn refused(Refused(why): Refused) -> Error {
    Error::new(REFUSED, why)
}
