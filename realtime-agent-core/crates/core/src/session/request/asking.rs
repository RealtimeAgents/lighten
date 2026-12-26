//! When an agent is asked, and with what: whether it may be asked now, and has something new to be asked
//! about ([`Session::ready`]); the request itself ([`Session::compose`]); and what its last reply came to,
//! as the next request tells it ([`Session::results`]).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Lines, Points, Space};
use ra_model::{Model, Observation, Part, Request, Role, Turn};
use ra_protocol::{FrameId, Reason};
use tokio::time::Instant;

use crate::marks::Mark;
use crate::progress::RequestKind;
use crate::prompt::{Controls, ResultLine, Sticky};
use crate::retry::Who;
use crate::session::action::track::Track;
use crate::session::request::pieces::Beside;
use crate::session::request::reading::{Cmd, Cut, Last, Run, What};
use crate::session::request::requests::{Making, Owner, Reading};
use crate::session::request::tell::{Token, Whom};
use crate::session::screen::looks::Showed;
use crate::session::task::of_task::{Task, TaskState, When};
use crate::session::{Call, Seen, Session, action, checks, live, request, screen};
use crate::{marks, prompt};

/// The model an agent's request also goes to when its reply is slow to begin, and goes to alone
/// while the agent's own model is down.
pub(in crate::session) struct Backup {
    pub(in crate::session) after: Duration,
    pub(in crate::session) model: Arc<dyn Model>,
    pub(in crate::session) points: Points,
    pub(in crate::session) observation: Observation,
}

pub(in crate::session) struct Exchange {
    pub(in crate::session) reply_id: String,
    pub(in crate::session) user: String,
    pub(in crate::session) assistant: String,
    /// The reply in a line, once the next one is there ([`replies`]).
    pub(in crate::session) line: Option<String>,
}

/// A request, the model it is for and how its answer is read: the agent's own, or the one to its
/// backup model, made with it and sent if the reply to it is slow to begin.
#[derive(Clone)]
pub(crate) struct Hedge {
    pub(crate) model: Arc<dyn Model>,
    pub(crate) request: Request,
    /// The frame of the picture in it that is of the app before (`app_before.rs`).
    pub(crate) before: Option<FrameId>,
    pub(crate) space: Space,
    pub(crate) observation: Observation,
}

impl Session {
    /// Whether the agent should be asked now: it may be, nothing it began is under way, and there is
    /// something it has not seen, or a little time has passed.
    pub(in crate::session) fn ready(&self, i: usize) -> bool {
        let (Some(task), Some(frame)) = (&self.task, &self.world.frame) else {
            return false;
        };
        self.may_be_asked_at_all(i, task) && !self.is_busy(i) && self.has_news(i, task, frame)
    }

    fn may_be_asked_at_all(&self, i: usize, task: &Task) -> bool {
        let acts = self.acts_now(i);
        let under_way = match task.state {
            TaskState::Running => true,
            // Those who work beside the agent that watches go on.
            TaskState::Watching { .. } => !acts && self.members.ends(i).is_some(),
            TaskState::Paused { .. } => false,
            TaskState::WaitingUser | TaskState::Ended => !acts,
        };
        let asks = match self.asks_backup(i) {
            true => Who::Backup,
            false => Who::Main,
        };
        let retry = &self.agents[i].mind.retry;
        under_way
            && !self.reach_holds(acts)
            && self.may_be_asked(i)
            && retry.away(asks, task.ran()).is_zero()
            && !self.over_budget()
            && !self.screen_hidden()
    }

    /// Whether something the agent began is not over: a reply, a wait, a look, a question about
    /// what it did.
    fn is_busy(&self, i: usize) -> bool {
        let (mind, of) = (&self.agents[i].mind, screen::zoom::For::Agent(i));
        mind.run.is_some()
            || mind.waiting.is_some()
            || self.looks_wait(&of)
            || self.desk.follow.as_ref().is_some_and(|f| f.agent == i)
            || self.acts_now(i) && self.judge_holds()
            || self.waits_for_an_answer(i)
            || self.policy_begins(i)
    }

    fn has_news(&self, i: usize, task: &Task, frame: &Seen) -> bool {
        if task.look_after.is_some_and(|at| frame.received <= at) {
            return false;
        }
        let agent = &self.agents[i];
        let last = agent.mind.last.as_ref();
        if let When::Later { at, changed } = agent.mind.next {
            // What keeps changing by itself is no news to a model, which costs money.
            let change = match self.thinks(i) {
                true => self.world.changes.last_change(),
                false => self.world.changes.last_new(),
            };
            if Instant::now() < at && changed.is_none_or(|since| change <= Some(since)) {
                return false;
            }
        }
        if !self.acts_now(i) {
            return self.is_to_look(i);
        }
        // A team's own code says what it does meanwhile.
        if !self.thinks(i) && self.asked_about().is_some() {
            return self.came_meanwhile(i, task);
        }
        // After a request nothing came of a persistent task, and a team, asks about the same screen
        // again, unless its actions may have changed that; an ordinary task waits for a newer.
        let same = self.rules().tries_again || self.thinks(i);
        let acts = |cmd: &Cmd| matches!(cmd.what, What::Action(_));
        match agent.mind.next {
            When::Now => true,
            When::Later { .. } => last.is_none_or(|last| {
                same && !last.cmds.iter().any(acts) || self.at_rest(last, frame)
            }),
            When::Rest => {
                task.user.len() > agent.mind.seen_user
                    || last.is_none_or(|last| self.at_rest(last, frame))
            }
        }
    }

    /// Whether everything the reply set off is over and the newest frame shows the result.
    pub(in crate::session) fn at_rest(&self, last: &Last, frame: &Seen) -> bool {
        let mut resolved = last.ended;
        let mut applied = false;
        // The latest frame any of the reply's actions came to rest on.
        let mut rest: Option<FrameId> = None;
        for cmd in &last.cmds {
            let What::Action(id) = &cmd.what else {
                continue;
            };
            let Some(track) = self.world.actions.get(id) else {
                continue;
            };
            // Every action that ran, not the last alone: after `click` and a short `wait` the
            // wait is over at once, and the click's screen may still be changing.
            let Some(fin) = track.fin.as_ref().filter(|_| !track.open()) else {
                return false;
            };
            // A later line dropped because an earlier one was not run says nothing new about the
            // screen; the gate's word on it comes after the next frame when the line reached the
            // gate only after that frame was taken.
            if fin.reason != Some(Reason::PriorRejected) {
                resolved = resolved.max(track.resolved.unwrap_or(resolved));
            }
            if let Some(settled) = &track.settled {
                applied = true;
                rest = rest.max(settled.frame_id);
            }
        }
        if applied {
            // A shell that names no frame saw no change, or stopped waiting: the newest frame
            // there is will do.
            rest.is_none_or(|at_rest| frame.meta.frame_id >= at_rest)
        } else {
            // Nothing ran: a frame that arrived after that was known.
            frame.received > resolved
        }
    }

    /// An action the agent was told had no result yet has one: it is told with its next request.
    pub(in crate::session) fn tell_late(&mut self, id: &str) {
        let Some(track) = self.world.actions.get(id).filter(|track| track.known()) else {
            return;
        };
        let i = track.agent;
        let note = format!("Your earlier `{}` -> {}", track.line, track.told());
        let unresolved = &mut self.agents[i].mind.unresolved;
        let Some(at) = unresolved.iter().position(|open| open == id) else {
            return;
        };
        unresolved.remove(at);
        self.tell(Whom::Agent(i), note);
    }

    pub(in crate::session) fn request(&mut self, i: usize) {
        if !self.policy_first(i) {
            return;
        }
        self.memories_still();
        let acts = self.acts_now(i);
        if acts {
            self.jobs_tell(i);
        }
        if self.thinks(i) {
            return self.think(i);
        }
        let began = self.began_for(i, false).is_some();
        let (mut own, mut hedge, lasting, token) = self.compose(i, None);
        let Ok(most) = self.set_aside(&own, hedge.as_ref()) else {
            return;
        };
        if began {
            self.began_used();
        }
        let check = self.check_beside(i);
        let open = self.open_actions(i);
        let backup = self.asks_backup(i);
        if let Some(instead) = hedge.take_if(|_| backup) {
            own = instead;
        }
        let (model, observation) = (own.model.name().to_string(), own.observation);
        let before = own.before;
        let sent = self.send_request((i, self.next_run + 1), own, &mut hedge, backup, false);
        let kind = if acts {
            RequestKind::Act
        } else {
            self.looks_now(i);
            RequestKind::Help
        };
        let call = self.out(Making {
            owner: Owner::Reply,
            agent: i,
            model,
            most: most.filter(|_| !sent.own_reply),
            basis: self.newest_frame(),
            step: Some((kind, None)),
            reply: Reading::Here(sent.reply),
        });
        if hedge.is_some() {
            self.hedge_after(i, call.id);
        }
        let call = Call {
            space: sent.space,
            observation,
            before,
            ..call
        };
        let mut run = self.new_run(call, hedge, lasting, acts);
        run.backup = backup;
        if let Some(check) = check {
            let step = Some((RequestKind::Check, Some(run.call.reply_id.clone())));
            run.check = Some(self.put_question(checks::asks::Put { step, ..check }));
        }
        self.begin(i, run, token, open);
    }

    /// The request agent `i` would get now, with the request for its backup model and the
    /// lasting part of its text and the token of what it was told in it. With `said`, the request of
    /// the agent that would act on those words, as if the user had just said them: they start a
    /// task, or go to the one there is.
    pub(in crate::session) fn compose(
        &self,
        i: usize,
        said: Option<&str>,
    ) -> (Hedge, Option<Hedge>, String, Token) {
        let now = Instant::now();
        let acting = said.is_some() || self.acts_now(i);
        let agent = &self.agents[i];
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let image = frame.meta.geometry.image;
        // Words that start a task find the agent as `start_task` leaves it, knowing nothing of
        // before.
        let fresh = said.is_some() && !self.live();
        let (task_text, said_before, mut said_now, remembered): (
            &str,
            &[String],
            Vec<String>,
            &[String],
        ) = if fresh {
            (said.expect("fresh only with words"), &[], Vec::new(), &[])
        } else {
            let task = self.task.as_ref().expect("a request is made for a task");
            (
                &task.text,
                &task.user[..agent.mind.seen_user],
                task.user[agent.mind.seen_user..].to_vec(),
                &task.remembered,
            )
        };
        if let Some(said) = said.filter(|_| !fresh) {
            said_now.push(said.to_string());
        }
        let (results, cut, prose) = match &agent.mind.last {
            Some(last) if !last.reported && !fresh => self.results(last),
            _ => (Vec::new(), None, 0),
        };
        let (told, token) = match fresh {
            true => Default::default(),
            false => agent.mind.mail.take(),
        };
        let exchanges = (!fresh).then_some(&agent.mind.exchanges);
        let mut lasting = told.again;
        lasting.push_str(&prompt::sticky(&Sticky {
            results: &results,
            cut: cut.as_deref(),
            prose,
            notes: &told.notes,
            inbox: &told.inbox,
            user: &said_now,
        }));
        let lead = self.lead(task_text, said_before, "", &self.part_text(i));
        let older = match fresh {
            true => String::new(),
            false => agent.mind.in_lines.told(),
        };
        let mut turns = Vec::new();
        for (k, exchange) in exchanges.into_iter().flatten().enumerate() {
            let text = if k == 0 {
                format!("{lead}{older}{}", exchange.user)
            } else {
                exchange.user.clone()
            };
            turns.push(Turn {
                role: Role::User,
                parts: vec![Part::Text(text)],
            });
            turns.push(Turn {
                role: Role::Assistant,
                parts: vec![Part::Text(exchange.assistant.clone())],
            });
        }
        let lead = if turns.is_empty() { lead.as_str() } else { "" };
        let remembered = prompt::remembered(remembered);
        let mut list = self.list_text(acting, fresh, said.is_none());
        if acting && !fresh {
            list.push_str(&self.jobs_text());
        }
        let others = self.others(i);
        let others: Vec<(&str, bool)> = (others.iter())
            .map(|(name, may_act)| (name.as_str(), *may_act))
            .collect();
        let system = self.told_of_the_session(i, acting);
        let before = (!fresh).then(|| self.app_before()).flatten();
        // Nothing is said of it to a model that takes no picture.
        let before_for = |observation| {
            before
                .as_ref()
                .filter(|_| observation != Observation::A11yTree)
        };
        // What `recent` gave goes before the screenshot, once; so does the screen when the user
        // began their words.
        let sheet = agent.mind.sheet.as_ref().filter(|_| !fresh);
        let began = self.began_for(i, said.is_some());
        // What it asked to see goes after the screenshot. Of a close-up the words say how its points
        // map, in those of the model it asked as.
        let showed = match fresh {
            true => Showed::default(),
            false => self.showed(&screen::zoom::For::Agent(i)),
        };
        let beside = Beside {
            sheet,
            began,
            showed,
            holder: self.holder_told(i, acting),
            local: self.clock.local(),
        };
        let on = self.on_the_newest(frame, now);
        // A model that takes no picture gets none of these either.
        let shown =
            |observation| (observation != Observation::A11yTree).then(|| self.shown(observation));
        let own = agent.config.observation.unwrap_or_default();
        let own_picture = shown(own);
        // The request for a model that writes points so, and is shown this of the screen: the text
        // with the screenshot says how.
        let request = |points, observation| {
            let picture = match observation == own {
                true => own_picture.clone(),
                false => shown(observation),
            };
            let mut turns = turns.clone();
            let mut text = format!("{lead}{lasting}{remembered}");
            if observation == Observation::Screenshot {
                request::shown::without_finds(&mut turns, &mut text);
            }
            let mut parts = Vec::new();
            if let Some(before) = before_for(observation) {
                text.push_str(&before.words(now));
                parts.push(Part::Text(std::mem::take(&mut text)));
                parts.push(Part::Jpeg(before.jpeg().clone()));
            }
            text.push_str(&list);
            parts.extend(self.screen_parts(text, &on, &beside, points, observation, picture));
            turns.push(Turn {
                role: Role::User,
                parts,
            });
            Request {
                system: self.instructions(i, acting, &others, observation, &system),
                turns,
                max_output_tokens: agent.reply_tokens(),
                effort: None,
            }
        };
        let asks = |model: &Arc<dyn Model>, points, observation| Hedge {
            model: model.clone(),
            request: {
                let mut request = request(points, observation);
                request.system += &request::pieces::of_its_own(&**model);
                request
            },
            before: before_for(observation).map(|before| before.frame()),
            space: Space {
                points,
                image,
                from: [0.0; 2],
            },
            observation,
        };
        let hedge = agent.backup.as_ref();
        let hedge = hedge.map(|backup| asks(&backup.model, backup.points, backup.observation));
        (asks(&agent.model, agent.points, own), hedge, lasting, token)
    }

    /// Numbers the controls of the newest frame. Whatever changes that frame's table calls it.
    pub(in crate::session) fn number(&mut self) {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let elements = frame.meta.elements.as_ref();
        let awaited = self.agents.iter().any(|agent| agent.mind.run.is_some())
            || self.speculation.is_some()
            || self.live_mode.is_on()
            // The commands it prepared may call controls by their numbers.
            || (self.task.as_ref()).is_some_and(|task| !task.awaits.is_empty());
        self.world.numbers.follow(frame.window(), elements, awaited);
        let frame = self.world.frame.as_mut().expect("seen above");
        frame.numbers = self.world.numbers.now();
    }

    /// The front window's controls on the newest frame, for a model.
    pub(in crate::session) fn controls(&self) -> Controls<'_> {
        let frame = self.world.frame.as_ref();
        let window = frame.and_then(Seen::window);
        let table = frame.and_then(|frame| frame.meta.elements.as_ref());
        Controls {
            numbered: table.map_or(&[], |_| self.world.numbers.known()),
            truncated: table.is_some_and(|table| table.truncated),
            near: self
                .world
                .aimed
                .and_then(|(of, at)| (of == window).then_some(at)),
        }
    }

    /// The newest frame's picture as a model of this observation is shown it: with the controls'
    /// numbers drawn on it for [`Observation::Som`]. Whatever checks or compares pictures uses
    /// the frame's own.
    pub(in crate::session) fn shown(&self, observation: Observation) -> Bytes {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        self.shown_on(&frame.jpeg, self.controls(), observation)
    }

    /// The same of the picture `jpeg` with these controls on it.
    pub(in crate::session) fn shown_on(
        &self,
        jpeg: &Bytes,
        controls: Controls<'_>,
        observation: Observation,
    ) -> Bytes {
        if observation != Observation::Som {
            return jpeg.clone();
        }
        let marks: Vec<Mark> = controls
            .marked()
            .into_iter()
            .map(|one| Mark {
                number: one.number,
                rect: one.element.rect,
            })
            .collect();
        marks::draw(jpeg, &marks).unwrap_or_else(|| jpeg.clone())
    }

    /// A request of agent `i` to its own model, just sent.
    pub(in crate::session) fn call(&self, i: usize, id: u64) -> Call {
        let agent = &self.agents[i];
        Call {
            id,
            reply_id: request::requests::reply_id(id),
            task: self.task.as_ref().map_or(0, |task| task.id),
            model: agent.model.name().to_string(),
            space: Space {
                points: agent.points,
                // Without a frame only the user's words to a paused task are read, whose reply
                // names no point.
                image: (self.world.frame.as_ref())
                    .map_or([0, 0], |frame| frame.meta.geometry.image),
                from: [0.0; 2],
            },
            observation: agent.config.observation.unwrap_or_default(),
            sent: None,
            hedge_of: None,
            speculative: false,
            before: None,
        }
    }

    pub(in crate::session) fn newest_frame(&self) -> Option<FrameId> {
        self.world.frame.as_ref().map(|frame| frame.meta.frame_id)
    }

    /// The reply to `call`, made on the newest frame, to be read.
    pub(in crate::session) fn new_run(
        &self,
        call: Call,
        hedge: Option<Hedge>,
        user_text: String,
        acting: bool,
    ) -> Run {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let on = live::Basis {
            numbers: self.world.numbers.now(),
            ..live::Basis::of(frame)
        };
        Self::run_on(on, call, hedge, user_text, acting)
    }

    /// The reply to `call`, made on the frame `on`, to be read.
    pub(in crate::session) fn run_on(
        on: live::Basis,
        call: Call,
        hedge: Option<Hedge>,
        user_text: String,
        acting: bool,
    ) -> Run {
        Run {
            call,
            hedge,
            rival: None,
            won: false,
            backup: false,
            basis: on.id,
            proposed_on: on.id,
            numbers: on.numbers,
            geometry: on.geometry,
            screen: on.screen,
            frame_captured_us: on.captured_us,
            frame_sent_us: on.sent_us,
            frame_received: on.received,
            user_text,
            text: String::new(),
            text_cut: false,
            lines: Some(Lines::default()),
            backlog: VecDeque::new(),
            answer: None,
            says: Vec::new(),
            read: Vec::new(),
            cmds: Vec::new(),
            acts: 0,
            looks: Vec::new(),
            confirm: None,
            said: false,
            first_byte: None,
            first_text: None,
            ended: false,
            error: None,
            stopped: None,
            acting,
            decides: false,
            progress: false,
            noted: false,
            listed: false,
            truncated: false,
            used_up: false,
            check: None,
            after_epoch: None,
            located: None,
            missed: None,
            revealing: None,
            awaited: None,
            on_line: action::act::OnLine::default(),
            awaits_effect: false,
            typing: None,
            work: None,
            thinks: None,
        }
    }

    /// The actions of the agent's latest reply that a request made now says have no result yet.
    pub(in crate::session) fn open_actions(&self, i: usize) -> Vec<String> {
        match &self.agents[i].mind.last {
            Some(last) if !last.reported => last
                .cmds
                .iter()
                .filter_map(|cmd| match &cmd.what {
                    What::Action(id) => Some(id),
                    _ => None,
                })
                .filter(|id| (self.world.actions.get(*id)).is_some_and(|track| !track.known()))
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Makes `run` the agent's reply being read. Its request told the agent what `token` stands
    /// for, what the user had said, and that the actions `open` had no result yet: it is told the
    /// rest with its next request.
    pub(in crate::session) fn begin(
        &mut self,
        i: usize,
        run: Run,
        token: Token,
        open: Vec<String>,
    ) {
        let seen_user = self.task.as_ref().map_or(0, |task| task.user.len());
        // A round that a team thinks up counts from its beginning.
        let decides = run.thinks.is_none() && self.decides(i);
        let agent = &mut self.agents[i];
        agent.mind.run = Some(Run { decides, ..run });
        agent.mind.next = When::Rest;
        agent.mind.came = false;
        agent.mind.seen_user = seen_user;
        agent.mind.mail.told(token);
        agent.mind.sheet = None;
        if let Some(last) = agent.mind.last.as_mut() {
            last.reported = true;
        }
        self.looks_done(&screen::zoom::For::Agent(i));
        for id in open {
            self.agents[i].mind.unresolved.push(id.clone());
            // A guess may have been made before the action's result came.
            self.tell_late(&id);
        }
    }

    /// The agent's reply has had its time to begin: unless something of it has come, the same
    /// request goes to its backup model too. A reply that has begun may have acted, and is never
    /// hedged. Nor is a backup asked whose provider wants to be left alone.
    pub(in crate::session) fn hedge(&mut self, i: usize, id: u64) {
        let away = (self.agents[i].mind.retry).away(Who::Backup, self.task_ran());
        if self.over_budget() || !away.is_zero() {
            return;
        }
        let Some(run) = self.agents[i]
            .mind
            .run
            .as_mut()
            .filter(|run| run.call.id == id)
        else {
            return;
        };
        if run.first_byte.is_some() || run.first_text.is_some() || run.ended {
            return;
        }
        let hedge = run
            .hedge
            .take()
            .expect("the timer is set only for a reply with a hedge, and goes off once");
        let (primary, basis) = (run.call.reply_id.clone(), run.basis);
        let rival = self.out(Making {
            owner: Owner::Reply,
            agent: i,
            model: hedge.model.name().to_string(),
            // What both can cost is set aside for the one it races with.
            most: None,
            basis: Some(basis),
            step: Some((RequestKind::Backup, Some(primary.clone()))),
            reply: Reading::Here(hedge.model.stream(hedge.request)),
        });
        let rival = Call {
            space: hedge.space,
            observation: hedge.observation,
            hedge_of: Some(primary),
            before: hedge.before,
            ..rival
        };
        self.agents[i].mind.run.as_mut().expect("seen above").rival = Some(rival);
    }

    /// What became of each line of a reply, why it was cut, and how many lines were not
    /// commands.
    pub(in crate::session) fn results(
        &self,
        last: &Last,
    ) -> (Vec<ResultLine>, Option<String>, usize) {
        let mut lines = Vec::new();
        let mut prose = 0;
        for cmd in &last.cmds {
            if matches!(cmd.what, What::Prose) {
                prose += 1;
                continue;
            }
            let outcome = self.came_of_it(&cmd.what);
            lines.push(ResultLine {
                line: cmd.line.clone(),
                outcome: self.config.told(outcome),
            });
        }
        (lines, self.cut_in_words(last.cut), prose)
    }

    /// Agent `i`'s latest reply in a line ([`replies`]).
    pub(in crate::session) fn last_in_a_line(&self, i: usize) -> Option<String> {
        let last = self.agents[i].mind.last.as_ref()?;
        self.line_of((last.cmds.iter()).map(|cmd| (cmd.line.clone(), self.came(&cmd.what))))
    }

    /// What came of a line, for the model that wrote it.
    pub(in crate::session) fn came_of_it(&self, what: &What) -> String {
        match what {
            What::Prose => "not a command".to_string(),
            What::Fine => "done".to_string(),
            What::Listed(number) => format!("on the list already, as item {number}"),
            What::Bad(why) => format!("not carried out: {why}"),
            What::Look(look) => self.look_outcome(*look, "sent with the next screenshot"),
            What::Action(id) => self
                .world
                .actions
                .get(id)
                .map_or_else(|| "no result yet".to_string(), Track::told),
        }
    }

    /// Why the rest of a reply was not read.
    pub(in crate::session) fn cut_in_words(&self, cut: Option<Cut>) -> Option<String> {
        match cut {
            Some(Cut::Parse) => Some("a line was not a valid command".to_string()),
            Some(Cut::Limit) => Some(format!(
                "a reply runs at most {} actions",
                self.config.actions_per_reply
            )),
            Some(Cut::NotRun) => Some("a command was not run".to_string()),
            Some(Cut::Steered) => Some("the user said something new".to_string()),
            Some(Cut::Lost) => Some("the user took control".to_string()),
            Some(Cut::Over) => Some("the task ended".to_string()),
            Some(Cut::Changed) => Some("the screen changed while you were answering".to_string()),
            Some(Cut::Taken) => Some("the one you work for took it back".to_string()),
            Some(Cut::Ended) | None => None,
        }
    }
}
