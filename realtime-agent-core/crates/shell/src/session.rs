//! A session of the core with a shell's parts around it: what the core asks for goes to the
//! executor, the frames and the screen, and what the person does goes to the core. The Mac's
//! `Shell/ShellSession.swift`.

use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::Duration;

use bytes::Bytes;
use ra_core::Standing;
use ra_core::broke::{self, Faults, Here};
use ra_embed::{AnswerName, Embedded, ShellCommand, ShellEvent, Sink};
use ra_protocol::{
    AllowedApps, Capability, CaptureTarget, Confirm, Display, Geometry, Hello, HotkeyName,
    KeyPhase, Locate, LocateFailed, LocateQuery, Located, Micros, Ocr, OcrFailed, OcrLine,
    OcrRegion, OcrResult, PROTOCOL, PauseAnswer, PauseAnswered, Perceive, Permissions, Persistent,
    Platform, PolicyAnswer, PolicyAnswered, Question, QuestionFolder, Rect, Show, Status,
    StatusCode, Zoom, ZoomFailed,
};
use ra_words::Wording;
use serde_json::Value;

use crate::change::Picture;
use crate::combo::{Binding, answers};
use crate::controls::Controls;
use crate::executor::{Core, Executor, Post, System};
use crate::frames::{Frames, Held, Parts, Settings, blackened, encoded, scaled};
use crate::keyboard;
use crate::landing::Landing;
use crate::mcp::Server;
use crate::person::{Input, Open, Person};
use crate::place::{Shows, fitted};
use crate::questions::Questions;
use crate::reading::Reading;
use crate::risk::Rules;

/// What the person sees of a session.
pub trait Face: Send + Sync {
    /// The display the agent works on, at the start and when it is another one.
    fn display(&self, id: u32);
    fn show(&self, show: Show);
    /// The question to answer, or none any more.
    fn question(&self, question: Option<&Confirm>);
    fn step(&self, step: ra_core::Progress);
    /// Who acts now beside the agent: the name of a program or of a client.
    fn driver(&self, name: Option<String>);
    /// The task under way and the user's two switches, at the session's start and each time one of
    /// them changes.
    fn stands(&self, standing: Standing);
    /// One of the core's `live_*`, in the order they came. Nothing comes of it in a shell that
    /// never turns Live on.
    fn live(&self, _: ShellCommand) {}
    /// The core is gone, and why.
    fn ended(&self, error: Option<Wording>);
    /// Whether the pointer is on one of the app's own windows.
    fn has_pointer(&self) -> bool;
}

/// Reads the text in a picture; `None` for a system without it.
pub trait ReadText: Send + Sync {
    /// Its lines, each in the picture's own pixels.
    fn read(&self, picture: &Picture) -> Result<Vec<OcrLine>, String>;
}

/// The text of the page in front, also of what is scrolled out of sight.
pub trait ReadPage: Send + Sync {
    fn lines(&self) -> Result<Vec<String>, String>;
}

pub struct Machine<C> {
    pub platform: Platform,
    pub system: System<C>,
    pub frames: Parts,
    pub text: Option<Arc<dyn ReadText>>,
    /// `None` for a system that has a page's text in pictures only.
    pub page: Option<Arc<dyn ReadPage>>,
    pub permissions: Permissions,
    pub displays: Vec<Display>,
}

pub struct Options {
    /// The shell's name and version.
    pub shell: String,
    pub allowed: AllowedApps,
    pub rules: Rules,
    pub person: Person,
}

impl Options {
    /// Those of a configuration with the app's hot keys `own`, and what of it could not be read.
    pub fn read(config: &Value, shell: String, own: &[Binding]) -> (Self, Option<Wording>) {
        let (rules, wrong) = Rules::read(keyboard::System::HERE, config);
        let keep = [HotkeyName::Talk, HotkeyName::Card];
        let theirs = own.iter().filter(|one| keep.contains(&one.name));
        let person = Person::new(
            theirs.map(|one| one.combo.clone()).collect(),
            answers().into(),
        );
        let options = Self {
            shell,
            allowed: AllowedApps::All {},
            rules,
            person,
        };
        (options, wrong)
    }
}

/// The core, once it runs: the shell's parts are made before it.
#[derive(Default)]
struct Link(RwLock<Option<Embedded>>);

impl Core for Link {
    fn send(&self, event: ShellEvent, block: Bytes) {
        if let Some(core) = &*self.0.read().expect("no holder panics") {
            core.event(event, block);
        }
    }

    fn now_us(&self) -> Micros {
        let core = self.0.read().expect("no holder panics");
        core.as_ref().map_or(0, Embedded::now_us)
    }
}

pub struct Session(Arc<Inner>);

struct Inner {
    core: Arc<Link>,
    /// The core's: what panics of the parts here ends the session too.
    faults: Faults,
    /// Where this session's records go: whoever reads them does so once it is over.
    records: Option<PathBuf>,
    executor: Arc<Executor>,
    frames: Frames,
    reading: Option<Arc<Reading>>,
    text: Option<Arc<dyn ReadText>>,
    page: Option<Arc<dyn ReadPage>>,
    questions: Questions,
    face: Arc<dyn Face>,
    person: Mutex<(Person, Open)>,
    allowed: AllowedApps,
    settings: Mutex<Option<Settings>>,
    /// While other programs may use the computer through this app.
    mcp: Mutex<Option<Server>>,
}

impl Session {
    /// `core` starts the core with this shell's hello and its way to be told what to do
    /// (`Embedded::start`).
    pub fn start<C: Controls + 'static>(
        core: impl FnOnce(Hello, Sink) -> Result<Embedded, Wording>,
        machine: Machine<C>,
        options: Options,
        face: Arc<dyn Face>,
    ) -> Result<Self, Wording> {
        let hello = Hello {
            protocol: PROTOCOL.into(),
            platform: machine.platform,
            shell: options.shell,
            displays: machine.displays,
            layout: 1,
            capabilities: [
                Capability::Capture,
                Capability::Input,
                Capability::Overlay,
                Capability::Hotkeys,
                Capability::Judge,
                Capability::Microphone,
                Capability::Locate,
            ]
            .into_iter()
            .chain(machine.page.iter().map(|_| Capability::PageText))
            .collect(),
            permissions: machine.permissions,
            allowed_apps: options.allowed.clone(),
            // The core puts in what the configuration says.
            pre_authorized: false,
        };
        let link = Arc::new(Link::default());
        let (orders, queue) = channel::<ShellCommand>();
        // An abort does not wait its turn: the thread that told the core of the person's input
        // stops the action at work before it returns. It is carried out in its turn too, for an
        // action whose post is still on the queue before it.
        let at_once: Arc<OnceLock<Arc<Executor>>> = Arc::default();
        let core = {
            let (at_once, orders) = (at_once.clone(), Mutex::new(orders));
            let sink = move |command: ShellCommand| {
                if let ShellCommand::Abort { action_id } = &command
                    && let Some(executor) = at_once.get()
                {
                    executor.abort(action_id);
                }
                let orders: MutexGuard<Sender<_>> = orders.lock().expect("no holder panics");
                // It fails only once the session is over.
                let _ = orders.send(command);
            };
            core(hello, Box::new(sink))?
        };
        let records = core.records_file().map(Into::into);
        let faults = core.faults().clone();
        let _here = faults.here();
        *link.0.write().expect("no holder panics") = Some(core);
        let core: Arc<dyn Core> = link.clone();
        let executor = Arc::new(Executor::start(core.clone(), machine.system, options.rules));
        // Nothing was posted before: the queue is read from below.
        let _ = at_once.set(executor.clone());
        let mut parts = machine.frames;
        let reading = parts.reading.clone();
        let (hears, others) = (executor.clone(), parts.controls);
        parts.controls = Box::new(move |table| {
            others(table.clone());
            hears.controls(table);
        });
        let frames = Frames::start(core.clone(), parts);
        let questions = {
            let (face, executor) = (face.clone(), executor.clone());
            Questions::new(
                Box::new(move |question| face.question(question)),
                Box::new(move |id, answer| {
                    if matches!(answer, AnswerName::Yes | AnswerName::YesForTask) {
                        executor.user_said_yes(id);
                    }
                    let event = ShellEvent::ConfirmAnswered {
                        action_id: id.to_string(),
                        answer,
                    };
                    core.send(event, Bytes::new());
                }),
            )
        };
        let ours = faults.clone();
        let inner = Arc::new(Inner {
            core: link,
            faults,
            records,
            executor,
            frames,
            reading,
            text: machine.text,
            page: machine.page,
            questions,
            face,
            person: Mutex::new((options.person, Open::default())),
            allowed: options.allowed,
            settings: Mutex::default(),
            mcp: Mutex::default(),
        });
        let carries = Arc::downgrade(&inner);
        std::thread::spawn(broke::heard(move || {
            for command in queue {
                let Some(inner) = carries.upgrade() else {
                    return;
                };
                // Where one panics, those that end the session are still to be carried out: they let
                // go of what is down.
                let _ = ours.hears(|| inner.carry_out(command));
            }
        }));
        Ok(Self(inner))
    }

    pub fn send(&self, event: ShellEvent) {
        self.0.send(event);
    }

    /// The core, for what sends more than events ([`crate::live::controller::Live`]). It hears
    /// nothing once the session is stopped.
    pub fn core(&self) -> Arc<dyn Core> {
        self.0.core.clone()
    }

    pub fn now_us(&self) -> Micros {
        self.0.core.now_us()
    }

    /// What this thread starts works for the session until what is returned is dropped: a thread that
    /// panics ends it.
    pub fn here(&self) -> Here {
        self.0.faults.here()
    }

    /// Serves MCP at this place from now on, or nowhere: every client's connection ends first.
    pub fn serve_mcp(&self, place: Option<&Path>) -> Result<(), Wording> {
        let before = self.0.mcp().take();
        drop(before);
        let server = place.map(|place| Server::start(place, self.core()));
        *self.0.mcp() = server.transpose()?;
        Ok(())
    }

    /// Also after [`Self::stop`], with which the file is whole.
    pub fn records_file(&self) -> Option<PathBuf> {
        self.0.records.clone()
    }

    /// Whether a picture of the screen has come.
    pub fn has_picture(&self) -> bool {
        self.0.frames.newest().is_some()
    }

    pub fn is_asking(&self) -> bool {
        self.0.questions.is_open()
    }

    /// The person's words, typed.
    pub fn says(&self, text: &str) {
        self.send(ShellEvent::UserText { text: text.into() });
    }

    /// More words for the task `task` from `client`, which are not the person's.
    pub fn client_says(&self, client: &str, task: u64, text: &str) {
        if let Some(core) = &*self.0.core.0.read().expect("no holder panics") {
            core.client_says(client, task, text);
        }
    }

    pub fn hotkey(&self, key: HotkeyName, phase: KeyPhase) {
        self.send(ShellEvent::Hotkey { key, phase });
    }

    pub fn stop_button(&self) {
        self.send(ShellEvent::StopButton {});
    }

    /// The answer to the question on the screen.
    pub fn answer(&self, yes: bool) {
        self.0.questions.answer(yes);
    }

    /// Takes the question on the screen, which is about work in a folder, away while the person looks for
    /// another one; whoever does then says with [`Self::question_folder`] what came of it.
    pub fn set_question_aside(&self) -> Option<String> {
        self.0.questions.set_aside()
    }

    /// The whole path of the folder they chose for that question, or none.
    pub fn question_folder(&self, question_id: String, folder: Option<String>) {
        self.send(ShellEvent::QuestionFolder(QuestionFolder {
            question_id,
            folder,
        }));
    }

    /// Yes to it, and to all of its kind until the next task.
    pub fn agree_for_task(&self) {
        self.0.questions.agree_for_task();
    }

    /// `pause` is the number of the pause that was on the screen: an answer to another than the one
    /// the task stands in does nothing.
    pub fn answer_pause(&self, pause: u64, answer: PauseAnswer) {
        self.send(ShellEvent::PauseAnswered(PauseAnswered { pause, answer }));
    }

    /// `question` is the number of the question about a policy that was on the screen, and `policy` the
    /// name of the one it is about, when that is whether it is kept.
    pub fn answer_policy(&self, question: u64, answer: PolicyAnswer, policy: Option<String>) {
        self.send(ShellEvent::PolicyAnswered(PolicyAnswered {
            question,
            answer,
            policy,
        }));
    }

    /// The core says what came of it ([`Face::stands`]).
    pub fn turn_persistent(&self, on: bool) {
        self.send(ShellEvent::Persistent(Persistent { on }));
    }

    /// The person did something with the mouse or the keyboard.
    pub fn person(&self, input: &Input) {
        let event = {
            let mut person = self.0.person.lock().expect("no holder panics");
            let mut open = person.1;
            open.question = self.0.questions.is_open();
            let at = self.0.core.now_us();
            person.0.did(input, at, open, || self.0.face.has_pointer())
        };
        if let Some(event) = event {
            self.0.send(event);
        }
    }

    /// A paused task's card is on the screen, or the talk key listens.
    pub fn open(&self, change: impl FnOnce(&mut Open)) {
        change(&mut self.0.person.lock().expect("no holder panics").1);
    }

    /// The person's input goes unseen, or is seen again.
    pub fn input_unseen(&self, why: Option<Wording>) {
        let (code, detail) = match why {
            Some(why) => (StatusCode::InputMonitorFailed, why),
            None => {
                // What the system would not let go of when the right to act was taken away.
                self.0.executor.release_all();
                let seen = "the user's input is seen again".into();
                (StatusCode::InputMonitorRecovered, seen)
            }
        };
        self.0.status(code, detail);
    }

    /// Lets go of everything and ends the core.
    pub fn stop(&self) {
        let server = self.0.mcp().take();
        drop(server);
        self.0.executor.close();
        self.0.frames.stop();
        let core = self.0.core.0.write().expect("no holder panics").take();
        if let Some(mut core) = core {
            core.stop();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn send(&self, event: ShellEvent) {
        self.core.send(event, Bytes::new());
    }

    fn status(&self, code: StatusCode, detail: Wording) {
        self.send(ShellEvent::Status(Status {
            code,
            detail: Some(detail),
            permissions: None,
            allowed_apps: None,
        }));
    }

    /// An action lands in no password manager that shows beside the front window: no model sees it.
    fn keeps_out_managers(&self) {
        let settings = self.settings();
        let own = settings
            .iter()
            .flat_map(|settings| settings.excluded.clone());
        self.executor.may_land(Landing {
            excluded: own.chain(self.frames.managers()).collect(),
            allowed: self.allowed.clone(),
        });
    }

    fn carry_out(self: &Arc<Self>, command: ShellCommand) {
        match command {
            ShellCommand::Post {
                action_id,
                action,
                geometry,
                background,
                pointer,
                borrow,
                pid,
                window,
                more,
                not_on,
            } => {
                self.keeps_out_managers();
                self.executor.post(Post {
                    action_id,
                    action,
                    geometry,
                    background,
                    pointer,
                    borrow,
                    pid,
                    window,
                    more,
                    not_on,
                });
            }
            ShellCommand::Judge {
                action_id,
                action,
                geometry,
                pid,
                window,
                confirm,
            } => {
                self.keeps_out_managers();
                let post = Post {
                    action_id,
                    action,
                    geometry,
                    background: false,
                    pointer: true,
                    borrow: false,
                    pid,
                    window,
                    more: false,
                    not_on: Vec::new(),
                };
                self.executor.judge(post, confirm);
            }
            ShellCommand::TypeMore(more) => self.executor.type_more(more),
            ShellCommand::Press { action_id } => self.executor.press(&action_id),
            ShellCommand::Abort { action_id } => self.executor.abort(&action_id),
            ShellCommand::Release { .. } => self.executor.release_all(),
            ShellCommand::Allow { action_id, text } => self.executor.allow(&action_id, &text),
            ShellCommand::ShowConfirm { action_id, confirm } => {
                self.executor.question_shown(&action_id, &confirm.text);
                self.questions.ask(&action_id, confirm);
            }
            // Not told to the executor: a yes to it allows no action.
            ShellCommand::ShowQuestion(Question {
                question_id,
                confirm,
            }) => self.questions.ask(&question_id, confirm),
            ShellCommand::HideConfirm { action_id } => self.questions.take_back(&action_id),
            // The user answered it somewhere else: a yes is their word as one given here is.
            ShellCommand::EndConfirm { action_id, yes } => {
                if yes {
                    self.executor.user_said_yes(&action_id);
                }
                self.questions.take_back(&action_id);
            }
            ShellCommand::Configure { capture } => {
                let display = match capture.target {
                    CaptureTarget::Display { id } => id,
                    _ => {
                        let why = "this shell watches a display, not one window or app".into();
                        return self.status(StatusCode::CaptureStopped, why);
                    }
                };
                self.executor.may_land(Landing {
                    excluded: capture.excluded_apps.clone(),
                    allowed: self.allowed.clone(),
                });
                let settings = Settings {
                    display,
                    max_image: capture.max_image,
                    max_fps: capture.max_fps,
                    heartbeat: Duration::from_millis(capture.heartbeat_ms.into()),
                    quality: capture.jpeg_quality,
                    excluded: capture.excluded_apps,
                };
                *self.settings() = Some(settings.clone());
                self.frames.configure(settings);
                self.face.display(display);
            }
            ShellCommand::Perceive(Perceive {
                mode,
                max_fps,
                elements,
            }) => self.frames.perceive(mode, max_fps, elements),
            ShellCommand::Show { show } => self.face.show(show),
            ShellCommand::Driver { name } => self.face.driver(name),
            ShellCommand::Progress { progress } => self.face.step(progress),
            ShellCommand::Standing { standing } => self.face.stands(standing),
            ShellCommand::Ended { error } => self.face.ended(error),
            // The three below take a while: each on a thread of its own, with the frame as it is
            // held now.
            ShellCommand::Ocr(Ocr {
                request_id,
                frame_id,
                rects,
            }) => {
                let held = self.frames.held(frame_id);
                self.beside(move |inner| {
                    inner.send(match inner.read_text(held, &rects) {
                        Ok((regions, elapsed_us)) => ShellEvent::OcrResult(OcrResult {
                            request_id,
                            frame_id,
                            regions,
                            elapsed_us,
                        }),
                        Err(reason) => ShellEvent::OcrFailed(OcrFailed { request_id, reason }),
                    });
                });
            }
            ShellCommand::Zoom(Zoom {
                request_id,
                frame_id,
                rect,
                max_image,
            }) => {
                let held = self.frames.held(frame_id);
                self.beside(move |inner| match inner.close_up(held, &rect, max_image) {
                    Ok((image, jpeg)) => {
                        let event = ShellEvent::ZoomResult { request_id, image };
                        inner.core.send(event, jpeg);
                    }
                    Err(reason) => {
                        inner.send(ShellEvent::ZoomFailed(ZoomFailed { request_id, reason }));
                    }
                });
            }
            ShellCommand::Locate(Locate {
                request_id,
                frame_id,
                query,
            }) => {
                let held = self.frames.held(frame_id);
                self.beside(move |inner| {
                    let located = inner.locate(request_id, held, query);
                    inner.send(located.unwrap_or_else(|reason| {
                        ShellEvent::LocateFailed(LocateFailed { request_id, reason })
                    }));
                });
            }
            command @ (ShellCommand::LiveState(_)
            | ShellCommand::LiveAudio { .. }
            | ShellCommand::LiveDrop(_)
            | ShellCommand::LiveWords(_)
            | ShellCommand::LiveUsage(_)
            | ShellCommand::LiveAction(_)
            | ShellCommand::LiveSwitch { .. }) => self.face.live(command),
            ShellCommand::McpReply { connection, line } => {
                if let Some(server) = &*self.mcp() {
                    server.reply(connection, line);
                }
            }
        }
    }

    fn beside(self: &Arc<Self>, does: impl FnOnce(&Self) + Send + 'static) {
        let inner = self.clone();
        std::thread::spawn(broke::heard(move || does(&inner)));
    }

    /// The frame, unless a password shows on the screen now: a password manager's controls name
    /// the accounts it keeps, and its picture shows them.
    fn seen(&self, held: Option<Held>) -> Result<Held, String> {
        if self.frames.hidden() {
            return Err("the screen is hidden from the models while a password is typed".into());
        }
        held.ok_or_else(|| "the frame is no longer known".into())
    }

    /// The frame's picture with what it left out in black, and where that picture sits. With
    /// `anew`, and for a frame whose picture is not held any more, it is the newest one of the
    /// same place, at the display's own pixels.
    fn pictured(
        &self,
        held: Option<Held>,
        anew: bool,
    ) -> Result<(Geometry, Arc<Picture>, Geometry), String> {
        let held = self.seen(held)?;
        let frame = held.geometry;
        let shown = match held.picture {
            Some(_) if !anew => Some(held),
            _ => self.frames.newest().filter(|newest| {
                newest.geometry.display == frame.display && newest.geometry.source == frame.source
            }),
        };
        let shown = shown.and_then(|shown| Some((shown.picture?, shown.masks)));
        let (picture, masks) = shown.ok_or("no picture of that part of the screen is held")?;
        let full = Geometry {
            image: picture.size,
            ..frame
        };
        Ok((frame, blackened(&picture, &full, &masks), full))
    }

    fn close_up(
        &self,
        held: Option<Held>,
        rect: &Rect,
        max_image: [u32; 2],
    ) -> Result<([u32; 2], Bytes), String> {
        let (frame, picture, full) = self.pictured(held, true)?;
        let pixels = full
            .pixels_of(&frame.rect_on_screen(rect))
            .ok_or("the rectangle has no pixels in the frame's image")?;
        let shown = picture.part(&pixels);
        let size = fitted(shown.size, max_image);
        let shown = match size == shown.size {
            true => shown,
            false => scaled(&shown, size),
        };
        // A frame that is held was made with settings.
        let quality = self.settings().as_ref().map_or(1.0, |all| all.quality);
        Ok((size, encoded(&shown, quality)))
    }

    fn read_text(
        &self,
        held: Option<Held>,
        rects: &[Rect],
    ) -> Result<(Vec<OcrRegion>, Micros), String> {
        let beyond = |held: &Held| {
            let height = f64::from(held.geometry.image[1]);
            (rects.iter().copied()).find(|rect| rect.y < 0.0 || rect.y + rect.h > height)
        };
        if let Some(page) = &self.page
            && let Some(rect) = held.as_ref().and_then(beyond)
        {
            self.seen(held)?;
            let began = std::time::Instant::now();
            let line = |text| OcrLine {
                text,
                rect,
                confidence: 1.0,
            };
            let lines = page.lines()?.into_iter().map(line).collect();
            let regions = vec![OcrRegion { rect, lines }];
            return Ok((regions, began.elapsed().as_micros() as Micros));
        }
        let reader = self.text.as_ref();
        let reader = reader.ok_or("this shell reads no text from pictures")?;
        let (frame, picture, full) = self.pictured(held, false)?;
        let began = std::time::Instant::now();
        let mut regions = Vec::new();
        for rect in rects {
            let mut lines = Vec::new();
            if let Some(pixels) = full.pixels_of(&frame.rect_on_screen(rect)) {
                lines = reader.read(&picture.part(&pixels))?;
                for line in &mut lines {
                    line.rect.x += f64::from(pixels.x);
                    line.rect.y += f64::from(pixels.y);
                    line.rect = frame.rect_in_image(&full.rect_on_screen(&line.rect));
                }
            }
            regions.push(OcrRegion { rect: *rect, lines });
        }
        Ok((regions, began.elapsed().as_micros() as Micros))
    }

    fn locate(
        &self,
        request_id: u64,
        held: Option<Held>,
        query: LocateQuery,
    ) -> Result<ShellEvent, String> {
        let reading = self.reading.as_ref();
        let reading = reading.ok_or("this session reads no controls")?;
        let held = self.seen(held)?;
        let excluded = match &*self.settings() {
            Some(settings) => settings.excluded.clone(),
            None => Vec::new(),
        };
        let found = reading.locate(query, held.geometry, excluded);
        let found = found.map_err(|skip| skip.in_words().to_string())?;
        Ok(ShellEvent::Located(Located {
            request_id,
            elements: found.elements,
            surface: found.surface,
            beside: found.beside,
            controls: found.controls,
            truncated: found.truncated,
            elapsed_us: found.elapsed_us,
        }))
    }

    fn mcp(&self) -> MutexGuard<'_, Option<Server>> {
        self.mcp.lock().expect("no holder panics")
    }

    fn settings(&self) -> MutexGuard<'_, Option<Settings>> {
        self.settings.lock().expect("no holder panics")
    }
}
