//! What the flow of `crate::locate` asks while it decides where an action lands: the shell, for
//! the control at a point or the controls of a name ([`ra_protocol::Locate`]) and, where that is
//! configured ([`crate::Config::find_text`]), for the text on the picture (`locate/read.rs`); and
//! the pointing model ([`crate::Config::pointer`]), a model tool as the judge is: one question, one
//! answer, no role, and off unless configured. So is whoever says which of several controls is
//! meant (`locate/which.rs`). Every caller starts a target here and takes its result when
//! it is ready: Live's calls, a task's agent, a policy (which never waits: the frame's table
//! alone), and an MCP client ([`crate::Outside::Locate`]).

mod read;
mod which;

use std::collections::HashMap;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use ra_model::Model;
use ra_protocol::{
    Action, Confirm, CoreMessage, Element, FrameId, Geometry, Locate as Asked, LocateFailed,
    LocateQuery, Located, Point,
};
use ra_words::say;
use serde_json::json;
use tokio::time::Instant;

use super::alone::{By, Client};
use super::effect::Screen;
use crate::ability::{Ability, Inquiry, Pointing, Said};
use crate::locate::{
    self, Answer, Away, Can, Found, How, Locating, Missed, NOWHERE, Next, Query, Want,
};
use crate::session::checks::asks::{Over, Purpose, Put};
use crate::session::task::breaks::Break;
use crate::session::{Run, Session, Timer};
use crate::{Config, NotPlaced};

pub(in crate::session) use read::for_a_target;

/// How long the shell has to answer: its search by name stops at 150 ms, and one that cannot
/// answer at all is not waited for longer than a person would notice.
const SHELL_WAIT: Duration = Duration::from_secs(1);
/// How long the pointing model has to answer. A model that does not answer in time is as if
/// none were configured.
const SIGHT_WAIT: Duration = Duration::from_secs(10);
/// The targets being located, and what they ask.
pub(in crate::session) struct Locates {
    next: u64,
    out: HashMap<u64, Out>,
    /// The shell said in its hello that it answers [`Asked`].
    pub(in crate::session) shell: bool,
    /// The text on the picture is looked at.
    text: bool,
    /// The pointing model.
    pointer: Option<Arc<dyn Ability>>,
    /// Who says which of several controls is meant, and how long that may take.
    choose: Option<(Arc<dyn Ability>, Duration)>,
}

impl Locates {
    /// The pointing model the configuration names, if any, and whoever chooses between several
    /// controls; an error when one is not among `models`.
    pub(in crate::session) fn new(
        config: &Config,
        models: &HashMap<String, Arc<dyn Model>>,
    ) -> Result<Self, String> {
        let pointer = match &config.pointer {
            None => None,
            Some(pointer) => {
                let model = models.get(&pointer.model).cloned().ok_or_else(|| {
                    format!(
                        "the pointing model is `{}`, which is not among the session's models",
                        pointer.model
                    )
                })?;
                let pointing = Pointing::new(model, pointer)?;
                Some(Arc::new(pointing) as Arc<dyn Ability>)
            }
        };
        let choose = config.choose.as_ref().map(|asked| {
            let ability = asked.ability(models);
            let ability = ability.map_err(|why| format!("hand.find: choose: {why}"))?;
            Ok::<_, String>((ability, asked.wait()))
        });
        Ok(Self {
            next: 0,
            out: HashMap::new(),
            shell: false,
            text: config.find_text,
            pointer,
            choose: choose.transpose()?,
        })
    }
}

impl Locates {
    /// A new id for a question to the shell, of the flow's or of a search (`find.rs`).
    pub(in crate::session) fn request(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// A target being located.
struct Out {
    flow: Locating,
    /// The agent it is for: the pointing model's records and books carry it.
    agent: usize,
    line: String,
    /// The frame whose controls it is looked for among, and the one the action was decided on.
    frame: FrameId,
    decided_on: FrameId,
    geometry: Geometry,
    window: Option<(i64, u32)>,
    wait: Wait,
    /// What became of the reading of the picture, for the records.
    read: Option<read::Reading>,
    /// Whether the records get it once it is done: a policy's action carries its own.
    recorded: bool,
    began: Instant,
    /// For a client outside the shell.
    outside: Option<Box<Client>>,
    done: Option<Result<Found, Missed>>,
}

enum Wait {
    Nothing,
    Shell {
        request_id: u64,
        query: Query,
        until: Instant,
    },
    /// For the text of the frame `of`.
    Read {
        request_id: u64,
        of: FrameId,
        until: Instant,
    },
    /// For a model's answer, by the id of the question to it.
    Asked(u64),
}

/// A target's result, now or later.
pub(in crate::session) enum Locate {
    Now(Result<Found, Missed>),
    /// Ask [`Session::located`] for it.
    Later(u64),
}

/// The frame a target is located on.
pub(in crate::session) struct Basis<'a> {
    pub(in crate::session) frame: FrameId,
    pub(in crate::session) geometry: Geometry,
    pub(in crate::session) screen: &'a Screen,
}

impl Session {
    /// Where an action written as `line` by agent `i` on `basis` lands, or why it is not sent:
    /// the one way to the gate for whatever acts at a point. `want` is what the line means to act
    /// on. With `asks`, the shell and the pointing model may be asked; a policy's action is
    /// located on the frame's table alone.
    pub(in crate::session) fn locate(
        &mut self,
        i: usize,
        line: &str,
        want: Want,
        basis: Basis<'_>,
        asks: bool,
    ) -> Locate {
        let can = self.can(i, asks);
        self.locate_with(i, line, want, basis, can)
    }

    fn can(&self, i: usize, asks: bool) -> Can {
        let helped = asks && self.by_shared_hand(i);
        Can {
            asks,
            saw: asks,
            shell: asks && self.locates.shell,
            window: true,
            text: helped && self.locates.text,
            sight: helped && self.locates.pointer.is_some(),
            choose: helped && self.locates.choose.is_some(),
            // A policy works in the app its guard names, and the gate refuses any other.
            away: self.away().filter(|_| asks),
        }
    }

    fn locate_with(
        &mut self,
        i: usize,
        line: &str,
        want: Want,
        basis: Basis<'_>,
        can: Can,
    ) -> Locate {
        let id = self.locate_start(i, line, want, basis, can, None);
        match self.located(id) {
            Some(result) => Locate::Now(result),
            None => Locate::Later(id),
        }
    }

    /// Starts locating `want`, among the controls as the newest frame shows them: what the agent
    /// saw may have moved or gone since. Its result goes to `outside` when one is given, else it
    /// waits for [`Session::located`].
    fn locate_start(
        &mut self,
        i: usize,
        line: &str,
        want: Want,
        basis: Basis<'_>,
        mut can: Can,
        outside: Option<Box<Client>>,
    ) -> u64 {
        let newest = self
            .world
            .frame
            .as_ref()
            .map(|frame| &frame.meta)
            .filter(|meta| meta.geometry == basis.geometry)
            .map(|meta| (meta.frame_id, Screen::of(meta)))
            .filter(|(_, screen)| screen.elements.is_some());
        let (seen_on, screen) = match &newest {
            Some((frame, screen)) => (*frame, screen),
            None => (basis.frame, basis.screen),
        };
        can.window = screen.window.is_some();
        let recorded = can.asks;
        // Only the agents' own actions bring a control into view that is scrolled out of it.
        let mut table = screen.elements.clone();
        if let Some(table) = table.as_mut().filter(|_| outside.is_some() || !can.asks) {
            table.items.retain(|control| !control.out_of_sight);
        }
        let saw = basis.screen.elements.as_ref();
        let (flow, next) = Locating::start(want, saw, table.as_ref(), can);
        self.locates.next += 1;
        let id = self.locates.next;
        self.locates.out.insert(
            id,
            Out {
                flow,
                agent: i,
                line: line.to_string(),
                frame: seen_on,
                decided_on: basis.frame,
                geometry: basis.geometry,
                window: screen.window,
                wait: Wait::Nothing,
                read: None,
                recorded,
                began: Instant::now(),
                outside,
                done: None,
            },
        );
        self.locate_next(id, next);
        id
    }

    /// The result of the target `id`, once it is ready; it is then forgotten.
    pub(in crate::session) fn located(&mut self, id: u64) -> Option<Result<Found, Missed>> {
        self.locates.out.get(&id)?.done.as_ref()?;
        self.locates.out.remove(&id)?.done
    }

    /// The target `id` is no longer wanted.
    pub(in crate::session) fn locate_drop(&mut self, id: u64) {
        if let Some(out) = self.locates.out.remove(&id)
            && let Wait::Asked(question) = out.wait
        {
            self.break_questions(|id, _| id == question);
        }
    }

    /// The targets being located, when work is broken off. What a model is asked for them goes with
    /// [`Session::asks_break`].
    pub(in crate::session) fn locates_break(&mut self, by: Break<'_>) {
        match by {
            // The session stopped acting. A client outside the shell that waits is told so.
            Break::Pause | Break::Stop { .. } => {
                for (_, out) in self.locates.out.drain() {
                    if let Some(client) = out.outside {
                        let why = "the session stopped acting".into();
                        let _ = client.answer.send(Err(NotPlaced::NotFound(why)));
                    }
                }
            }
            // Each goes with the reply or the call it is for.
            Break::Words | Break::Heard { .. } | Break::Begins => {}
            Break::Halt | Break::Ends | Break::Ended | Break::Told => {}
            Break::Left => {}
        }
    }

    /// Does what the flow needs next for the target `id`.
    fn locate_next(&mut self, id: u64, next: Next) {
        match next {
            Next::Done(result) => self.locate_done(id, result),
            Next::Shell(query) => {
                let out = self.locates.out.get(&id).expect("the caller has it");
                let query_sent = match &query {
                    Query::Point(at) => LocateQuery::Point { at: *at },
                    Query::Name(name) => {
                        let (pid, window) = out.window.expect("asked by name only with a window");
                        LocateQuery::Name {
                            name: name.clone(),
                            pid,
                            window,
                            out_of_sight: false,
                        }
                    }
                };
                let frame_id = out.frame;
                self.locates.next += 1;
                let request_id = self.locates.next;
                self.send(CoreMessage::Locate(Asked {
                    request_id,
                    frame_id,
                    query: query_sent,
                }));
                let out = self.locates.out.get_mut(&id).expect("seen above");
                out.wait = Wait::Shell {
                    request_id,
                    query,
                    until: Instant::now() + SHELL_WAIT,
                };
                self.after(SHELL_WAIT, Timer::Tick);
            }
            Next::Read => {
                let seen = self.locates.out[&id].decided_on;
                self.ask_text(id, seen);
            }
            Next::Sight => {
                if !self.ask_pointer(id) {
                    let out = self.locates.out.get_mut(&id).expect("the caller has it");
                    let next = out.flow.seen(Err(()));
                    self.locate_next(id, next);
                }
            }
            Next::Choose => {
                if !self.ask_which(id) {
                    let out = self.locates.out.get_mut(&id).expect("the caller has it");
                    let next = out.flow.chosen(None);
                    self.locate_next(id, next);
                }
            }
        }
    }

    /// The flow decided: the result waits for its caller, or goes to the client outside.
    fn locate_done(&mut self, id: u64, mut result: Result<Found, Missed>) {
        let Some(out) = self.locates.out.get_mut(&id) else {
            unreachable!("the caller has it");
        };
        out.wait = Wait::Nothing;
        // The model's own point, and one found on the picture, are checked against what the
        // model saw.
        if let Ok(found) = result.as_mut()
            && matches!(
                found.how,
                How::Number | How::Name | How::PointChecked | How::Chosen
            )
            && out.frame != out.decided_on
        {
            found.frame = Some(out.frame);
        }
        // Text is checked where it was read.
        if let Ok(found) = result.as_mut()
            && found.how == How::Text
            && let Some(read) = &out.read
            && read.frame_id != out.decided_on
        {
            found.frame = Some(read.frame_id);
        }
        // By its number it is told from the others after a scroll to it.
        if let Ok(found) = result.as_mut()
            && found.how == How::Chosen
        {
            let control = found.control.as_ref().expect("one of them was chosen");
            found.number = self.world.numbers.number_of(control);
        }
        if let Ok(found) = result.as_mut()
            && out.flow.in_front(found)
        {
            found.pid = out.window.map(|(pid, _)| pid);
        }
        if out.recorded {
            let out = &self.locates.out[&id];
            let mut record = json!({
                "kind": "locate",
                "agent": self.agents[out.agent].config.name,
                "line": out.line,
                "frame_id": out.decided_on,
                "said": out.flow.want.said,
                "from": out.flow.want.at,
                "found": result.as_ref().ok(),
                "refused": result.as_ref().err().map(|missed| self.missed(missed, &out.flow.want.said)),
                "ms": (Instant::now() - out.began).as_secs_f64() * 1000.0,
            });
            if let Some(read) = &out.read {
                record["read"] = json!(read);
            }
            self.record(record);
        }
        let out = self.locates.out.get_mut(&id).expect("seen above");
        let Some(client) = out.outside.take() else {
            out.done = Some(result);
            return;
        };
        let said = out.flow.want.said.clone();
        self.locates.out.remove(&id);
        match result {
            Ok(found) => self.client_lands(*client, &said, Some(found)),
            Err(missed) => {
                // Its list has numbers of its own.
                let why = missed.for_model(&said, |_| None);
                let _ = client.answer.send(Err(NotPlaced::NotFound(why)));
            }
        }
    }

    /// What the model is told of a target that is not acted on, by the name `said` it wrote.
    pub(in crate::session) fn missed(&self, missed: &Missed, said: &str) -> String {
        let known = self.world.numbers.known();
        let number = |control: &Element| {
            let one = known.iter().find(|one| one.element == *control)?;
            Some(one.number)
        };
        missed.for_model(said, number)
    }

    /// The question before a click whose point only the pointing model found, when the
    /// configuration asks for one and the model that acts did not ask its own.
    pub(super) fn sight_confirm(
        &self,
        found: &Found,
        said: &str,
        confirm: Option<Confirm>,
    ) -> Option<Confirm> {
        let asks = (self.config.pointer.as_ref()).is_some_and(|pointer| pointer.confirm);
        if confirm.is_some() || found.how != locate::How::Sight || !asks {
            return confirm;
        }
        Some(Confirm {
            text: say!("ask.by_sight", name = said),
            timeout_ms: self.config.confirm_timeout_ms,
            about: None,
            folder: None,
        })
    }

    pub(in crate::session) fn on_located(&mut self, located: Located) {
        let answer = Answer {
            elements: located.elements,
            beside: located.beside,
        };
        self.locate_answered(located.request_id, Ok(answer));
    }

    pub(in crate::session) fn on_locate_failed(&mut self, failed: LocateFailed) {
        self.locate_answered(failed.request_id, Err(failed.reason));
    }

    fn locate_answered(&mut self, request_id: u64, answer: Result<Answer, String>) {
        if self.arriving.answered(request_id) {
            return;
        }
        let Some((&id, out)) = self.locates.out.iter_mut().find(
            |(_, out)| matches!(&out.wait, Wait::Shell { request_id: r, .. } if *r == request_id),
        ) else {
            return;
        };
        let Wait::Shell { query, .. } = std::mem::replace(&mut out.wait, Wait::Nothing) else {
            unreachable!("found above");
        };
        let next = out.flow.answered(&query, answer);
        self.locate_next(id, next);
    }

    /// What the shell did not answer in time counts as no answer.
    pub(in crate::session) fn locates_overdue(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self
            .locates
            .out
            .iter()
            .filter(|(_, out)| matches!(&out.wait, Wait::Shell { until, .. } if now >= *until))
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            let out = self.locates.out.get_mut(&id).expect("listed above");
            let Wait::Shell { query, .. } = std::mem::replace(&mut out.wait, Wait::Nothing) else {
                unreachable!("listed for it");
            };
            let late = Err("the shell did not answer in time".into());
            let next = out.flow.answered(&query, late);
            self.locate_next(id, next);
        }
        self.reads_overdue(now);
    }

    /// Asks the pointing model where the target `id` is, on the newest frame when it is laid out
    /// as the target's own. False when it cannot be asked.
    fn ask_pointer(&mut self, id: u64) -> bool {
        let Some(pointer) = self.locates.pointer.clone() else {
            return false;
        };
        let out = &self.locates.out[&id];
        let Some(frame) = self
            .world
            .frame
            .as_ref()
            .filter(|frame| frame.meta.geometry == out.geometry)
        else {
            return false;
        };
        if self.over_budget() {
            return false;
        }
        let (said, image) = (&out.flow.want.said, out.geometry.image);
        let put = Put {
            ability: pointer,
            inquiry: Inquiry::point(said, frame.jpeg.clone(), image),
            agents: vec![out.agent],
            basis: out.frame,
            limit: Some(SIGHT_WAIT),
            purpose: Purpose::Point(id),
            step: None,
        };
        let question = self.put_question(put);
        let out = self.locates.out.get_mut(&id).expect("seen above");
        out.wait = Wait::Asked(question);
        true
    }

    /// The pointing model answered where the target `id` is, or failed.
    pub(in crate::session) fn pointed(&mut self, over: Over, id: u64) {
        let said = self.locates.out[&id].flow.want.said.clone();
        let seen = match over.answer().map(|answer| &answer.said) {
            Some(Said::At(at)) => Ok(Some(*at)),
            Some(Said::Is(_)) => Ok(None),
            _ => Err(()),
        };
        let more = json!({"pointer": said, "text": over.text, "seen": seen.as_ref().ok()});
        self.settle(&over.call, over.end, more);
        self.locate_seen(id, seen);
    }

    /// The pointing model did not answer in time: as if none were configured.
    pub(in crate::session) fn point_overdue(&mut self, reply_id: &str, id: u64) {
        self.record(json!({
            "kind": "locate",
            "event": "pointer_overdue",
            "reply_id": reply_id,
        }));
        self.locate_seen(id, Err(()));
    }

    fn locate_seen(&mut self, id: u64, seen: Result<Option<Point>, ()>) {
        // The budget may have run out with the answer, and all is then taken back.
        if let Some(out) = self.locates.out.get_mut(&id) {
            out.wait = Wait::Nothing;
            let next = out.flow.seen(seen);
            self.locate_next(id, next);
        }
    }

    /// Where the action of `line`, which agent `i`'s reply `run` is reading, lands: `Ok(None)`
    /// for one without a point. `Pending` while the shell or the pointing model is asked (the line
    /// is read again on the next input), and `Err` with why when it is not found. `numbered` is
    /// the control the line names by its number, if it does.
    pub(super) fn run_locate(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        action: &Action,
        numbered: Option<Want>,
    ) -> Poll<Result<Option<Found>, String>> {
        let Some(want) = numbered.or_else(|| Want::of(line, action, &self.config.control_words))
        else {
            return Poll::Ready(Ok(None));
        };
        let known = match run.located.take() {
            Some((of, state)) if of == line => Some(state),
            Some((_, Locate::Later(id))) => {
                self.locate_drop(id);
                None
            }
            _ => None,
        };
        let state = known.unwrap_or_else(|| {
            let basis = Basis {
                frame: run.basis,
                geometry: run.geometry,
                screen: &run.screen,
            };
            let can = Can {
                saw: !run.was_prepared(),
                ..self.can(i, true)
            };
            self.locate_with(i, line, want, basis, can)
        });
        let result = match state {
            Locate::Now(result) => result,
            Locate::Later(id) => match self.located(id) {
                Some(result) => result,
                None => {
                    run.located = Some((line.to_string(), Locate::Later(id)));
                    return Poll::Pending;
                }
            },
        };
        Poll::Ready(match result {
            Ok(found) => {
                // Kept until the action is sent: the line is read again while the right to act
                // or a review is awaited.
                run.located = Some((line.to_string(), Locate::Now(Ok(found.clone()))));
                Ok(Some(found))
            }
            Err(missed) => {
                let said = ra_commands::acts_on(line).unwrap_or_default();
                let why = self.missed(&missed, said.trim());
                run.missed = Some(Box::new(missed));
                Err(why)
            }
        })
    }

    /// A client outside the shell asks where its action lands ([`crate::Outside::Locate`]).
    pub(in crate::session) fn locate_outside(
        &mut self,
        client: Client,
        numbered: Option<Want>,
        basis: Basis<'_>,
        away: Option<Away>,
    ) {
        if client.work != self.work {
            let _ = client.answer.send(Err(NotPlaced::Outlived));
            return;
        }
        let own = &self.config.control_words;
        let want = numbered.or_else(|| Want::of(&client.line, &client.action, own));
        let Some(want) = want else {
            return self.client_lands(client, "", None);
        };
        let can = Can {
            asks: By::Client.goes().asks_where,
            saw: true,
            shell: self.locates.shell,
            window: true,
            text: self.locates.text,
            sight: self.locates.pointer.is_some(),
            // What its user wants is not known here, and that is what tells them apart.
            choose: false,
            away,
        };
        let (actor, line) = (self.actor, client.line.clone());
        self.locate_start(actor, &line, want, basis, can, Some(Box::new(client)));
    }
}
