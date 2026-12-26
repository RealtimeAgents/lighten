//! Carries out what the core lets happen: an action after another, on the control itself where
//! that is asked for and works, or as input events; a question first where the shell's own rule
//! has one. A text may be handed over while the model still writes it ([`Post::more`]).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use ra_core::broke;
use ra_embed::{OutcomeName, ShellEvent};
use ra_protocol::{
    About, Action, Confirm, ElementRole, Geometry, HasKeyboard, Means, Micros, NotOn, Point,
    Progress, Rect, TypeMore, Way, is_line_end,
};

use crate::combo::Combo;
use crate::controls::{
    Call, Choice, Controls, Ended, Miss, READ_BACK, Value, choose, focus, named, press, read_back,
    reveal,
};
use crate::elements::Table;
use crate::landing::{Landing, keys_refusal};
use crate::later::{self, Later};
use crate::message::Draft;
use crate::open_target;
use crate::passwords::{self, Moved};
use crate::place::{Shows, middle};
use crate::plan::{BorrowedClick, Held, KeyMap, Plan, Step, borrowed_click, plan};
use crate::poster::{Ending, EventSink, Posted, Poster};
use crate::risk::{Ask, Asks, Question, Rules, Told, Under};

/// The core, as far as a shell's parts speak to it.
pub trait Core: Send + Sync {
    fn send(&self, event: ShellEvent, block: Bytes);
    fn now_us(&self) -> Micros;
}

impl Core for ra_embed::Embedded {
    fn send(&self, event: ShellEvent, block: Bytes) {
        self.event(event, block);
    }

    fn now_us(&self) -> Micros {
        ra_embed::Embedded::now_us(self)
    }
}

/// What an [`Action::Open`] names.
pub struct Opening<'a> {
    pub target: &'a str,
    pub within: Option<&'a str>,
    pub prefer: &'a [i64],
    pub window: Option<u32>,
}

/// The file or folder an [`Action::Open`] names by its path.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub path: PathBuf,
    /// The app it is opened in, by its name and, where that is known, its id.
    pub within: Option<(String, Option<String>)>,
}

/// Opens an app, a file or a page through the system.
pub trait Opener: Send {
    /// The file or folder that `target` names, when it names one by its path.
    fn file(&self, target: &str, within: Option<&str>) -> Option<Named> {
        Some(Named {
            path: open_target::file(target, &std::env::home_dir()?)?,
            within: within.map(|app| (app.into(), None)),
        })
    }
    /// The id of the app it opened in, where the system says it; or why nothing opened. An app
    /// that runs is gone back to, at the window [`crate::open_target::window_of`] says.
    fn open(&self, what: &Opening) -> Result<Option<String>, String>;
}

/// The system's parts of an executor.
pub struct System<C> {
    pub sink: Box<dyn EventSink>,
    pub keys: Arc<dyn KeyMap>,
    pub under: Arc<dyn Under>,
    pub opener: Box<dyn Opener>,
    /// Made on the executor's own thread, which alone uses it.
    pub controls: Box<dyn FnOnce() -> C + Send>,
    /// Hot keys an action never presses, each with a sentence on what it does.
    pub never: Vec<(Combo, String)>,
}

#[derive(Debug, Clone)]
pub struct Post {
    pub action_id: String,
    pub action: Action,
    pub geometry: Geometry,
    pub background: bool,
    pub pointer: bool,
    pub borrow: bool,
    pub pid: Option<i64>,
    pub window: Option<u32>,
    /// The action is a text that is still being written: the rest comes with [`Executor::type_more`],
    /// and it is one action, reported once.
    pub more: bool,
    pub not_on: Vec<NotOn>,
}

/// Read and written between the poster's events only: once `abort` or `close` has returned, the
/// action it stopped posts nothing more, but for giving a borrowed pointer back.
#[derive(Default)]
struct Flow {
    /// The action handed over last, until it has reported.
    current: Option<String>,
    aborted: bool,
    closed: bool,
    pressing: bool,
    /// The question on the screen: its action and its text.
    asked: Option<(String, String)>,
    /// The user's yes, for one action, spent when the next one is handed over.
    allowed: Option<(String, String)>,
    /// Of a text that is typed while it is written: what has come of it and is not typed yet.
    coming: Option<Coming>,
}

#[derive(Default)]
struct Coming {
    text: String,
    /// The text ends with it.
    last: bool,
}

impl Flow {
    fn goes_on(&self) -> bool {
        !self.aborted && !self.closed
    }
}

fn is_space(step: &Step) -> bool {
    later::pressing(step).is_some_and(|key| key.name == "space")
}

/// What a frame says that an action is judged by.
#[derive(Default)]
struct Seen {
    table: Option<Table>,
    landing: Landing,
}

struct Shared {
    poster: Poster<Flow>,
    seen: Mutex<Seen>,
    core: Arc<dyn Core>,
    question_ms: u32,
}

/// An action to carry out, and what the user said yes to for it.
struct Job {
    post: Post,
    yes: Option<String>,
    /// What the model asks before it, when the action is only to be judged.
    judges: Option<Confirm>,
}

pub struct Executor {
    shared: Arc<Shared>,
    jobs: Mutex<Option<Sender<Job>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    /// Wakes a worker that waits for more of a text, after what it waits for changed.
    comes: SyncSender<()>,
}

/// Why nothing goes into a password field where the rules say so ([`Rules::types_passwords`]).
pub const PASSWORD: &str = "a password is the user's own to type, and never typed here";
/// How long the gate has to answer that the pointer is at a borrowed click's target.
const ARRIVAL_ANSWER: Duration = Duration::from_millis(100);
/// How long after a click on a password field what has the keyboard may still be told wrong.
const FOCUS_SETTLES_US: Micros = 1_000_000;

impl Executor {
    pub fn start<C: Controls + 'static>(
        core: Arc<dyn Core>,
        system: System<C>,
        rules: Rules,
    ) -> Self {
        let now = core.clone();
        let shared = Arc::new(Shared {
            poster: Poster::new(system.sink, move || now.now_us(), Flow::default()),
            seen: Mutex::default(),
            core,
            question_ms: rules.question_ms,
        });
        let (jobs, queue) = channel::<Job>();
        let (comes, came) = sync_channel(1);
        let worker = {
            let shared = shared.clone();
            let (keys, under, opener, never) =
                (system.keys, system.under, system.opener, system.never);
            let make = system.controls;
            std::thread::spawn(broke::heard(move || {
                let mut worker = Worker {
                    shared,
                    keys,
                    under,
                    opener,
                    never,
                    rules: Arc::new(rules),
                    controls: make(),
                    came,
                    password_clicked: None,
                    moved: None,
                    focus_moved: None,
                    draft: Draft::default(),
                    told: Told::default(),
                };
                for Job { post, yes, judges } in queue {
                    let event = worker.carry_out(&post, yes, judges);
                    worker.shared.poster.between(|flow| flow.current = None);
                    worker.shared.core.send(event, Bytes::new());
                }
            }))
        };
        Self {
            shared,
            jobs: Mutex::new(Some(jobs)),
            worker: Mutex::new(Some(worker)),
            comes,
        }
    }

    pub fn pointer(&self) -> Point {
        self.shared.poster.pointer()
    }

    /// The controls of the front window, as the newest frame's list has them.
    pub fn controls(&self, table: Option<Table>) {
        self.shared.seen().table = table;
    }

    /// Where actions may land from now on.
    pub fn may_land(&self, landing: Landing) {
        self.shared.seen().landing = landing;
    }

    pub fn post(&self, post: Post) {
        self.hands_over(post, None);
    }

    /// Says what is to be asked before the action, and does nothing of it: the question of the shell's
    /// own rules, or the model's, `confirm`, where these have none.
    pub fn judge(&self, post: Post, confirm: Confirm) {
        self.hands_over(post, Some(confirm));
    }

    fn hands_over(&self, post: Post, judges: Option<Confirm>) {
        let yes = self.shared.poster.between(|flow| {
            flow.current = Some(post.action_id.clone());
            flow.aborted = false;
            flow.pressing = false;
            flow.coming = match &post.action {
                Action::Type { text } if post.more => Some(Coming {
                    text: text.clone(),
                    last: false,
                }),
                _ => None,
            };
            let allowed = flow.allowed.take();
            allowed.filter(|(id, _)| *id == post.action_id)
        });
        let jobs = self.jobs.lock().expect("no holder panics");
        if let Some(jobs) = jobs.as_ref() {
            // It fails only when the worker is gone, and then so is the session.
            // One that is only judged is asked about as it is now, whatever was said yes to before.
            let yes = yes.filter(|_| judges.is_none()).map(|(_, text)| text);
            let _ = jobs.send(Job { post, yes, judges });
        }
    }

    /// What follows of the text of an action that was posted with [`Post::more`]. For one that is over it
    /// changes nothing.
    pub fn type_more(&self, more: TypeMore) {
        self.shared.poster.between(|flow| {
            if flow.current.as_ref() == Some(&more.action_id)
                && let Some(coming) = &mut flow.coming
            {
                coming.text += &more.text;
                coming.last = more.last;
            }
        });
        self.wakes();
    }

    fn wakes(&self) {
        // One that was not heard yet does for this change too.
        let _ = self.comes.try_send(());
    }

    pub fn question_shown(&self, action: &str, text: &str) {
        let asked = (action.to_string(), text.to_string());
        self.shared.poster.between(|flow| flow.asked = Some(asked));
    }

    pub fn user_said_yes(&self, action: &str) {
        self.shared.poster.between(|flow| {
            if let Some(asked) = flow.asked.as_ref().filter(|(id, _)| id == action) {
                flow.allowed = Some(asked.clone());
            }
        });
    }

    /// The core has the user's yes from elsewhere.
    pub fn allow(&self, action: &str, text: &str) {
        let allowed = (action.to_string(), text.to_string());
        self.shared
            .poster
            .between(|flow| flow.allowed = Some(allowed));
    }

    pub fn press(&self, action: &str) {
        self.shared.poster.between(|flow| {
            if flow.current.as_deref() == Some(action) {
                flow.pressing = true;
            }
        });
    }

    pub fn abort(&self, action: &str) {
        self.shared.poster.between(|flow| {
            // The gate may ask after the action ended, before it heard so; the next action is not
            // the one it meant.
            if flow.current.as_deref() == Some(action) {
                flow.aborted = true;
            }
        });
        self.wakes();
    }

    /// Lets go of every key and button that is down, at once; an action at work posts nothing more.
    pub fn release_all(&self) {
        // A text that is typed while it is written goes out in several plans, of which the poster ends one.
        (self.shared.poster).between(|flow| flow.aborted |= flow.coming.is_some());
        self.wakes();
        self.shared.poster.release_all();
    }

    /// Stops what is under way, waits until it has reported and lets go of everything.
    pub fn close(&self) {
        self.shared.poster.between(|flow| flow.closed = true);
        self.wakes();
        drop(self.jobs.lock().expect("no holder panics").take());
        if let Some(worker) = self.worker.lock().expect("no holder panics").take() {
            // A worker that panicked has said so; what is down is let go of all the same.
            let _ = worker.join();
        }
        self.shared.poster.release_all();
    }
}

impl Shared {
    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().expect("no holder panics")
    }

    fn goes_on(&self) -> bool {
        self.poster.between(|flow| flow.goes_on())
    }

    /// What has come of the text of the action at work and is not typed yet; with `to_type` it is typed
    /// next.
    fn has_come(&self, to_type: bool) -> Come {
        self.poster.between(|flow| {
            let stops = !flow.goes_on();
            let coming = flow.coming.get_or_insert_default();
            let text = match to_type {
                true => std::mem::take(&mut coming.text),
                false => coming.text.clone(),
            };
            Come {
                text,
                last: coming.last,
                stops,
            }
        })
    }
}

struct Come {
    text: String,
    last: bool,
    stops: bool,
}

/// What [`Worker::types_as_written`] came to.
enum Written {
    Over(Report),
    /// Nothing is typed yet, and this is the whole text.
    Whole(String),
}

struct Worker<C: Controls> {
    shared: Arc<Shared>,
    keys: Arc<dyn KeyMap>,
    under: Arc<dyn Under>,
    opener: Box<dyn Opener>,
    never: Vec<(Combo, String)>,
    rules: Arc<Rules>,
    controls: C,
    came: Receiver<()>,
    password_clicked: Option<Micros>,
    /// What was done last in a window that lists a password field and may have moved the keyboard.
    moved: Option<Moved>,
    /// When something was last done here that may take the keyboard to another control: an action, or a
    /// Return or a Tab in a text.
    focus_moved: Option<Micros>,
    draft: Draft,
    told: Told,
}

/// How an action ended, before it is told.
struct Report {
    start_us: Micros,
    end_us: Micros,
    outcome: OutcomeName,
    detail: Option<String>,
    progress: Option<Progress>,
    way: Option<Way>,
}

impl Report {
    fn new(start_us: Micros, end_us: Micros, outcome: OutcomeName, detail: Option<String>) -> Self {
        Self {
            start_us,
            end_us,
            outcome,
            detail,
            progress: None,
            way: None,
        }
    }

    /// Nothing of it was done.
    fn stopped(at: Micros) -> Self {
        Self {
            progress: Some(Progress { done: 0, of: 1 }),
            ..Self::new(at, at, OutcomeName::Interrupted, None)
        }
    }

    fn by(self, by: Means, why: impl Into<String>, opened: Option<String>) -> Self {
        Self {
            way: Some(Way {
                by,
                why: why.into(),
                opened,
                passwords: None,
                into: None,
            }),
            ..self
        }
    }
}

/// The shell has no question of its own before the action: the model's stands.
fn asks_as_the_model(confirm: Confirm) -> ShellEvent {
    let sends = None;
    ShellEvent::NeedsConfirm { confirm, sends }
}

impl<C: Controls> Worker<C> {
    fn now(&self) -> Micros {
        self.shared.core.now_us()
    }

    fn told(&self, report: Report) -> ShellEvent {
        ShellEvent::Posted {
            start_us: report.start_us,
            end_us: report.end_us,
            outcome: report.outcome,
            detail: report.detail,
            progress: report.progress,
            held: self.shared.poster.held().names(),
            way: report.way,
        }
    }

    fn carry_out(
        &mut self,
        post: &Post,
        yes: Option<String>,
        judges: Option<Confirm>,
    ) -> ShellEvent {
        let began = self.now();
        self.shared.poster.begins(&post.action);
        let asks = Asks::of(&post.action);
        if asks == Asks::Opening
            && let Some(asked) = self.asks_to_open(&post.action)
            && !self
                .told
                .agreed(&post.action_id, yes.as_deref(), &asked, None)
        {
            return self.asks(asked, None);
        }
        // What the shell's own rules have no question about is the model's to ask.
        let judges = match (asks, judges) {
            (Asks::Opening | Asks::Nothing, Some(confirm)) => return asks_as_the_model(confirm),
            (_, judges) => judges,
        };
        match &post.action {
            Action::Open {
                target,
                app,
                prefer,
                window,
            } => {
                let what = Opening {
                    target,
                    within: app.as_deref(),
                    prefer,
                    window: *window,
                };
                let report = self.open(&what, began);
                self.focus_moved = Some(self.now());
                self.told(report)
            }
            Action::Reveal { role, name, rect } => {
                let report = self.reveal(*role, name, rect, &post.geometry);
                self.told(report)
            }
            _ => {
                let whole;
                let post = match post.more.then(|| self.types_as_written(post, began)) {
                    Some(Written::Over(report)) => return self.told(report),
                    Some(Written::Whole(text)) => {
                        whole = Post {
                            action: Action::Type { text },
                            ..post.clone()
                        };
                        &whole
                    }
                    None => post,
                };
                self.input(post, yes, judges, began).unwrap_or_else(|why| {
                    self.told(Report::new(began, began, OutcomeName::Failed, Some(why)))
                })
            }
        }
    }

    fn asks(&self, asked: Question, about: Option<About>) -> ShellEvent {
        ShellEvent::NeedsConfirm {
            confirm: Confirm {
                text: asked.text,
                timeout_ms: self.shared.question_ms,
                about: about.map(Box::new),
                folder: None,
            },
            sends: asked.sends,
        }
    }

    fn asks_to_open(&self, action: &Action) -> Option<Question> {
        let Action::Open { target, app, .. } = action else {
            return None;
        };
        let file = self.opener.file(target, app.as_deref())?;
        let within = file.within.as_ref();
        let within = within.map(|(name, id)| (name.as_str(), id.as_deref()));
        self.rules.opening(&file.path, within)
    }

    /// An open posts no input: the system opens what it names, as the taskbar would.
    fn open(&self, what: &Opening, began: Micros) -> Report {
        if !self.shared.goes_on() {
            return Report::stopped(began);
        }
        let opened = self.opener.open(what);
        let end = self.now();
        let (opened, report) = match opened {
            Ok(opened) => (opened, Report::new(began, end, OutcomeName::Done, None)),
            Err(why) => (
                None,
                Report::new(began, end, OutcomeName::Failed, Some(why)),
            ),
        };
        report.by(Means::System, "the system opens it", opened)
    }

    fn input(
        &mut self,
        post: &Post,
        yes: Option<String>,
        judges: Option<Confirm>,
        began: Micros,
    ) -> Result<ShellEvent, String> {
        let keys = self.keys.clone();
        let held = self.shared.poster.held();
        let plan = self.plans(&post.action, &post.geometry)?;
        let acts = plan.acts(&held);
        let (table, landing) = {
            let seen = self.shared.seen();
            (seen.table.clone(), seen.landing.clone())
        };
        let refused = |refusal: crate::landing::Refusal| {
            let detail = Some(refusal.detail.to_string());
            self.told(Report::new(began, began, refusal.outcome, detail))
        };
        if let Some(refusal) = landing.refusal(&acts, post.pid, &*self.under) {
            return Ok(refused(refusal));
        }
        let mut choice = match post.background {
            true => choose(&post.action, plan.click_point(), table.as_ref(), &*keys),
            false => Choice::Events("input events were asked for".into()),
        };
        let mut found = None;
        if let (Choice::Press(listed) | Choice::Focus(listed), Some(table), Some(at)) =
            (&choice, &table, plan.click_point())
        {
            match self.controls.find(listed, table.pid, at) {
                Ok(one) => found = Some(one),
                Err(Miss::NoAnswer) => {
                    choice = Choice::Events(
                        "the app did not answer through Accessibility in time".into(),
                    );
                }
                Err(Miss::Other(why)) => choice = Choice::Events(why),
            }
        }
        let lent = match post.borrow {
            true => borrowed_click(&*keys, &post.action, &post.geometry, &held)?,
            false => None,
        };
        // Held back for the pointer before anything is asked or done.
        let needs_pointer = plan.uses_pointer() && !post.pointer && lent.is_none();
        if let Choice::Events(why) = &choice
            && needs_pointer
        {
            return Ok(self.hold_for_pointer(post, yes, why.clone()));
        }
        let settling = |clicked: Micros| began.saturating_sub(clicked) < FOCUS_SETTLES_US;
        let into = self.password_clicked.is_some_and(settling);
        let types = matches!(post.action, Action::Type { .. });
        if types && !self.rules.types_passwords {
            let focus = self.under.focus().and_then(|focus| focus.role);
            if into || focus == Some(ElementRole::PasswordField) {
                return Ok(self.told(self.password_refused(post, began)));
            }
        }
        // Space presses what has the keyboard, and the user has not said yes to some of it.
        let not_agreed = |step: &Step| {
            let focus = self.under.focus()?;
            let is =
                |one: &&NotOn| focus.role == Some(one.role) && focus.name.trim() == one.name.trim();
            (is_space(step).then(|| post.not_on.iter().find(is))?).map(|one| one.why.clone())
        };
        if !post.not_on.is_empty()
            && let mut steps = plan.steps.iter().take_while(|step| !later::may_move(step))
            && let Some(why) = steps.find(|step| is_space(step)).and_then(not_agreed)
        {
            let detail = Some(why);
            return Ok(self.told(Report::new(began, began, OutcomeName::NotAgreed, detail)));
        }
        let listed = || table.as_ref();
        let ask = Ask {
            rules: &self.rules,
            under: &*self.under,
            table: &listed,
            landing: &landing,
            draft: Some(&self.draft),
            into_password: into,
        };
        let asked = ask.question(&acts);
        // Read last: from here to the first key there is nothing to wait for.
        if plan.uses_keys()
            && let (Some(pid), Some(window)) = (post.pid, post.window)
            && let Some(refusal) = keys_refusal(pid, window, &*self.under)
        {
            return Ok(refused(refusal));
        }
        let asked = asked.map(|(asked, about)| {
            // The list has a short text only.
            let read = |field: &ra_protocol::Element| {
                let table = table.as_ref()?;
                let found = self.controls.find(field, table.pid, middle(&field.rect));
                match self.controls.value(&found.ok()?)? {
                    Value::Text(text) => Some(text),
                    _ => None,
                }
            };
            (asked, about.map(|about| ask.with_letter(about, read)))
        });
        let listed = passwords::listed(table.as_ref());
        let watched = types && (listed || asked.is_some());
        let had_yes = asked.as_ref().map(|(asked, _)| asked.plain().to_string());
        if let Some((asked, about)) = asked
            && !(self.told).agreed(&post.action_id, yes.as_deref(), &asked, about.as_ref())
        {
            return Ok(self.asks(asked, about));
        }
        if let Some(confirm) = judges {
            return Ok(asks_as_the_model(confirm));
        }
        if let Some(at) = plan.click_point() {
            let field = table.as_ref().and_then(|table| table.at(at));
            let password = field.is_some_and(|field| field.role == ElementRole::PasswordField);
            self.password_clicked = password.then(|| self.now());
        } else if (plan.steps.iter()).any(|step| matches!(step, Step::KeyDown(_))) {
            self.password_clicked = None;
        }
        self.draft.did(&acts);
        self.moved.take_if(|moved| !settling(moved.at));
        if listed && !types && (plan.uses_keys() || plan.click_point().is_some()) {
            self.moved = Some(Moved {
                at: self.now(),
                from: self.under.focus(),
                onto: plan
                    .click_point()
                    .and_then(|at| table.as_ref()?.at(at).cloned()),
            });
        }
        let is_fresh = self.focus_moved.is_some_and(settling);
        let why = match self.on_control(choice, found) {
            Ok(report) => {
                self.focus_moved = Some(self.now());
                return Ok(self.told(report));
            }
            Err(why) if needs_pointer => return Ok(self.hold_for_pointer(post, yes, why)),
            Err(why) => why,
        };
        // Where the text goes. An app says somewhat late that a click or a key moved the keyboard, so
        // it is asked when the text is out, unless the text itself takes the keyboard elsewhere.
        let typed = match &post.action {
            Action::Type { text } if lent.is_none() => {
                Some(!text.contains(|sign| sign == '\t' || is_line_end(sign)))
            }
            _ => None,
        };
        let had = (typed == Some(false))
            .then(|| self.has_keyboard())
            .flatten();
        let asks = |key: &Plan| {
            if !post.not_on.is_empty() && key.steps.iter().find_map(not_agreed).is_some() {
                return true;
            }
            let ask = Ask {
                rules: &self.rules,
                under: &*self.under,
                table: &|| table.as_ref(),
                landing: &landing,
                draft: None,
                into_password: false,
            };
            ask.question(&key.acts(&self.shared.poster.held()))
                .is_some_and(|(asked, _)| {
                    let yes = yes.as_ref().is_some_and(|yes| asked.is_covered(yes));
                    // The question before the action, which may have quoted the message, has its yes.
                    !yes && had_yes.as_deref() != Some(asked.plain())
                })
        };
        let mut later = Later::of(&plan, &*self.under, &asks, is_fresh);
        let judged = |step: &Step| later.before(step);
        let (posted, passwords) = match &lent {
            None if watched => {
                let (shared, under) = (&self.shared, &*self.under);
                let mut judged = judged;
                let post =
                    |part: &Plan| shared.poster.post_judged(part, Flow::goes_on, &mut judged);
                let (posted, went) = passwords::typed(&plan, under, &mut self.moved, into, post);
                (posted, Some(went))
            }
            _ => (self.posts(&plan, lent.as_ref(), judged), None),
        };
        let mut report = self.as_events(&post.action, &plan, lent.is_some(), posted, began, why);
        if let Some(way) = &mut report.way {
            way.passwords = passwords;
            way.into = match typed {
                Some(true) => self.has_keyboard(),
                _ => had,
            };
        }
        self.focus_moved = Some(self.now());
        Ok(self.told(report))
    }

    /// The plan of `action` now; an error for one that would press a key it must not, too.
    fn plans(&self, action: &Action, geometry: &Geometry) -> Result<Plan, String> {
        let poster = &self.shared.poster;
        let (pointer, held) = (poster.pointer(), poster.held());
        let plan = plan(&*self.keys, action, geometry, pointer, &held)?;
        self.refuse_own_keys(&plan)?;
        Ok(plan)
    }

    /// What has the keyboard, by its name; `None` when it has none or is a password field.
    fn has_keyboard(&self) -> Option<HasKeyboard> {
        let control = self.under.focus()?;
        let name = control.name.trim().to_string();
        let told = !name.is_empty() && control.role != Some(ElementRole::PasswordField);
        told.then_some(HasKeyboard {
            role: control.role,
            name,
        })
    }

    /// Types the text of the action at work as it comes, with the keyboard, wherever a field that was
    /// given the keyboard through the system's accessibility takes it from too.
    ///
    /// It waits for the whole text instead, to be typed as any other, where a control must get no
    /// Space, and where the user would be asked about it, now or once a Return comes in it: they are
    /// asked before its first character, and once. So it does where the window lists a password field,
    /// which a Tab in the text may go to. And where it is not known what has the keyboard, since then
    /// nobody could tell when it goes to another control in the middle of the text.
    ///
    /// Before each piece the keyboard must still be where the text began ([`Self::left`]). If it is not,
    /// nothing more is typed, and the report says how far the text came. So it is where a key after a Tab
    /// or a Return in it would press what needs the user's yes ([`Later`]).
    fn types_as_written(&mut self, post: &Post, began: Micros) -> Written {
        let (table, landing) = {
            let seen = self.shared.seen();
            (seen.table.clone(), seen.landing.clone())
        };
        let settling = |moved: Micros| began.saturating_sub(moved) < FOCUS_SETTLES_US;
        let into_password = self.password_clicked.is_some_and(settling);
        let is_fresh = self.focus_moved.is_some_and(settling);
        let (rules, under) = (self.rules.clone(), self.under.clone());
        let asks_of = |plan: &Plan, held: &Held, into_password| {
            let listed = || table.as_ref();
            let ask = Ask {
                rules: &rules,
                under: &*under,
                table: &listed,
                landing: &landing,
                draft: None,
                into_password,
            };
            ask.question(&plan.acts(held)).is_some()
        };
        let begins = self.shared.has_come(false).text;
        let target = post.pid.zip(post.window).filter(|_| {
            let as_returned = Action::Type {
                text: format!("{begins}\n"),
            };
            let plan = self.plans(&as_returned, &post.geometry);
            let held = self.shared.poster.held();
            post.not_on.is_empty()
                && !passwords::listed(table.as_ref())
                && plan.is_ok_and(|plan| !asks_of(&plan, &held, into_password))
        });
        let target = target.and_then(|target| Some((target, self.under.keyboard()?)));
        let Some(((pid, window), mut home)) = target else {
            return self.waits_for_its_end(began);
        };

        let shared = self.shared.clone();
        let asks = |press: &Plan| asks_of(press, &shared.poster.held(), false);
        let mut later = Later::written(&*under, &asks, is_fresh);
        let (mut typed, mut all) = (0, 0);
        let (mut first_us, mut last_us, mut into) = (None, None, None);
        // The move of the keyboard after which `home` was read anew.
        let mut settled = None;
        let characters =
            |why: String, typed: u64| format!("{why}, {typed} characters into the text");
        let (outcome, detail) = loop {
            let come = shared.has_come(true);
            all += come.text.chars().count() as u64;
            if come.stops {
                break (OutcomeName::Interrupted, None);
            }
            if come.text.is_empty() {
                if come.last {
                    break (OutcomeName::Done, None);
                }
                let moved = self.focus_moved.filter(|moved| settled != Some(*moved));
                let Some(moved) = moved else {
                    // It fails once the executor is gone, and then this is told to stop.
                    let _ = self.came.recv();
                    continue;
                };
                // However long the model takes for the rest of the text: it goes where a Return or a Tab
                // before it has taken the keyboard by then.
                let rest = (moved + FOCUS_SETTLES_US).saturating_sub(self.now());
                let more = self.came.recv_timeout(Duration::from_micros(rest));
                if more == Err(RecvTimeoutError::Timeout) {
                    home = self.under.keyboard().unwrap_or(home);
                    settled = Some(moved);
                }
                continue;
            }
            if let Some(why) = self.left(&mut home, pid, window) {
                break match typed {
                    0 => (OutcomeName::Stale, Some(why)),
                    _ => (OutcomeName::Interrupted, Some(why)),
                };
            }
            let text = Action::Type { text: come.text };
            let piece = match self.plans(&text, &post.geometry) {
                Ok(plan) if typed > 0 => plan.after_text(),
                Ok(plan) => plan,
                Err(why) => break (OutcomeName::Failed, Some(characters(why, typed))),
            };
            let moves = piece.presses_keys();
            if first_us.is_none() && moves {
                into = self.has_keyboard();
            }
            let held = shared.poster.held();
            let posted =
                (shared.poster).post_judged(&piece, Flow::goes_on, |step| later.before(step));
            if first_us.is_none() && !moves {
                into = self.has_keyboard();
            }
            self.draft.did(&piece.acts(&held));
            typed += piece.characters(posted.done);
            first_us = first_us.or(posted.first_us);
            last_us = posted.last_us.or(last_us);
            if moves {
                self.focus_moved = Some(self.now());
                self.password_clicked = None;
            }
            match posted.ending {
                Ending::Finished => {}
                Ending::Interrupted => break (OutcomeName::Interrupted, None),
                Ending::Failed(why) => {
                    break (OutcomeName::Failed, Some(characters(why, typed)));
                }
            }
        };
        let (start, end) = (first_us.unwrap_or(began), last_us.unwrap_or(self.now()));
        let mut report = Report::new(start, end, outcome, detail);
        if outcome == OutcomeName::Interrupted {
            report.progress = Some(progress(typed, all));
        }
        if typed > 0 {
            report = report.by(
                Means::Keyboard,
                "it is typed while the model writes it",
                None,
            );
            report.way.as_mut().expect("it was just given").into = into;
        }
        Written::Over(report)
    }

    /// The whole text of the action at work, once it is there; nothing of it is typed before.
    fn waits_for_its_end(&self, began: Micros) -> Written {
        loop {
            let come = self.shared.has_come(false);
            if come.stops {
                let all = come.text.chars().count() as u64;
                let report = Report::new(began, began, OutcomeName::Interrupted, None);
                return Written::Over(Report {
                    progress: Some(progress(0, all)),
                    ..report
                });
            }
            if come.last {
                return Written::Whole(come.text);
            }
            let _ = self.came.recv();
        }
    }

    /// Why no more of a text goes where the keyboard is now, `None` when that is where the text began: in
    /// `window` of the app `pid`, and there in the control `home`. A click before the text, or a Return
    /// or a Tab in it, takes the keyboard to another control itself, which an app may say somewhat
    /// later: that one is `home` from then on. Where the app does not say what has the keyboard, as one
    /// at work may not, the text goes on, as one typed in one go does.
    fn left(&self, home: &mut u64, pid: i64, window: u32) -> Option<String> {
        if let Some(refusal) = keys_refusal(pid, window, &*self.under) {
            return Some(refusal.detail.into());
        }
        let known = *home;
        let since = |moved: Micros| self.now().saturating_sub(moved);
        let settling = (self.focus_moved).is_some_and(|moved| since(moved) < FOCUS_SETTLES_US);
        let mut other = None;
        read_back(READ_BACK, || {
            let stays = self.under.keeps_keyboard(known) == Some(true);
            other = if stays { None } else { self.under.keyboard() };
            stays || settling && other.is_some()
        });
        let other = other?;
        if !settling {
            return Some("another control has the keyboard now".into());
        }
        *home = other;
        None
    }

    /// The text was to go into a password field, and stays out of the core's files all the same.
    fn password_refused(&self, post: &Post, began: Micros) -> Report {
        let characters = match &post.action {
            Action::Type { text } => text.chars().count() as u32,
            _ => 0,
        };
        let why = Some(PASSWORD.to_string());
        let report = Report::new(began, began, OutcomeName::Refused, why);
        let mut report = report.by(Means::Keyboard, "", None);
        if let Some(way) = &mut report.way {
            way.passwords = Some(vec![[0, characters]]);
        }
        report
    }

    /// The system gives a hot key to the app that registered it, whoever pressed it: an action
    /// that pressed one would be the agent working this app.
    fn refuse_own_keys(&self, plan: &Plan) -> Result<(), String> {
        let mut held = self.shared.poster.held();
        for step in &plan.steps {
            held.note(step);
            let Step::KeyDown(key) = step else {
                continue;
            };
            let never = (self.never.iter()).find(|(combo, _)| combo.is_pressed(key, &held));
            if let Some((_, does)) = never {
                return Err(format!("{does}; an action never presses it"));
            }
        }
        Ok(())
    }

    /// Does it on the control, or says why it goes as input events.
    fn on_control(&self, choice: Choice, found: Option<C::One>) -> Result<Report, String> {
        let start = self.now();
        let shared = &self.shared;
        let act =
            |request: &dyn Fn() -> Call| shared.poster.between(|flow| flow.goes_on().then(request));
        let (ended, why) = match (&choice, found) {
            (Choice::Events(why), _) => return Err(why.clone()),
            _ if !shared.goes_on() => return Ok(Report::stopped(start)),
            (Choice::Press(listed), Some(one)) => (
                press(&self.controls, &one, listed, &act),
                format!("{} of the controls table is pressed", named(listed)),
            ),
            (Choice::Focus(listed), Some(one)) => (
                focus(&self.controls, &one, listed, &act),
                format!(
                    "{} of the controls table is given the keyboard",
                    named(listed)
                ),
            ),
            (Choice::Press(_) | Choice::Focus(_), None) => {
                unreachable!("a press or a focus is chosen only with its control found")
            }
        };
        let (outcome, detail) = match ended {
            Ended::Stopped => return Ok(Report::stopped(start)),
            Ended::Refused(why) => return Err(why),
            ended => outcome_of(ended),
        };
        Ok(Report::new(start, self.now(), outcome, detail).by(Means::Accessibility, why, None))
    }

    fn reveal(&self, role: ElementRole, name: &str, rect: &Rect, geometry: &Geometry) -> Report {
        let start = self.now();
        let Some(table) = self.shared.seen().table.clone() else {
            let why = "no controls were read for the window in front".to_string();
            return Report::new(start, start, OutcomeName::Failed, Some(why));
        };
        let act = |request: &dyn Fn() -> Call| {
            self.shared
                .poster
                .between(|flow| flow.goes_on().then(request))
        };
        let place = geometry.on_screen(middle(rect));
        let ended = reveal(
            &self.controls,
            role,
            name,
            place,
            &table,
            &geometry.source,
            &act,
        );
        if ended == Ended::Stopped {
            return Report::stopped(start);
        }
        let (outcome, detail) = outcome_of(ended);
        Report::new(start, self.now(), outcome, detail).by(
            Means::Accessibility,
            "it is scrolled into view, and the pointer stays where it is",
            None,
        )
    }

    fn hold_for_pointer(&self, post: &Post, yes: Option<String>, why: String) -> ShellEvent {
        self.shared.poster.between(|flow| {
            if let Some(yes) = yes {
                flow.allowed = Some((post.action_id.clone(), yes));
            }
        });
        ShellEvent::NeedsPointer { why }
    }

    /// Posts the plan, or the click `lent` the pointer in its place.
    fn posts(
        &self,
        plan: &Plan,
        lent: Option<&BorrowedClick>,
        judged: impl FnMut(&Step) -> Option<Ending>,
    ) -> Posted {
        let poster = &self.shared.poster;
        match lent {
            Some(lent) => poster.borrow(lent, |moved| self.ask_gate(moved), Flow::goes_on),
            None => poster.post_judged(plan, Flow::goes_on, judged),
        }
    }

    /// How a plan went that was posted as input events.
    fn as_events(
        &self,
        action: &Action,
        plan: &Plan,
        borrowed: bool,
        posted: Posted,
        began: Micros,
        mut why: String,
    ) -> Report {
        if borrowed {
            // The blue cursor's page reads these words: it shows such a click where it happened
            // (realtime-agent-ui/src/cursor/path.ts).
            why += "; the pointer was borrowed and put back";
        }
        let end = self.now();
        let Posted {
            ending,
            first_us,
            last_us,
            done,
            of,
        } = posted;
        let (outcome, detail) = match ending {
            Ending::Finished => (OutcomeName::Done, None),
            Ending::Failed(why) => (OutcomeName::Failed, Some(why)),
            Ending::Interrupted => (OutcomeName::Interrupted, None),
        };
        let mut report = Report::new(
            first_us.unwrap_or(began),
            last_us.unwrap_or(end),
            outcome,
            detail,
        );
        if outcome == OutcomeName::Interrupted {
            let count = |steps: u64| match action {
                Action::Type { .. } => plan.characters(steps),
                _ => steps,
            };
            report.progress = Some(progress(count(done), count(of)));
        }
        if plan.uses_pointer() {
            report.by(Means::Pointer, why, None)
        } else if plan.uses_keys() || plan.presses_system_key() {
            report.by(Means::Keyboard, why, None)
        } else {
            report
        }
    }

    /// With the pointer borrowed and at its target: `None` when the gate lets it press.
    fn ask_gate(&self, moved_us: Micros) -> Option<Ending> {
        let shared = &self.shared;
        shared
            .core
            .send(ShellEvent::Arrived { moved_us }, Bytes::new());
        let end = Instant::now() + ARRIVAL_ANSWER;
        loop {
            let (press, goes_on) = shared
                .poster
                .between(|flow| (flow.pressing, flow.goes_on()));
            if !goes_on {
                return Some(Ending::Interrupted);
            }
            if press {
                return None;
            }
            if Instant::now() >= end {
                return Some(Ending::Failed(format!(
                    "the gate gave no answer within {} ms of the pointer's arrival; nothing was \
                     pressed",
                    ARRIVAL_ANSWER.as_millis()
                )));
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }
}

/// Of more than the number holds, as many as it can: with a high `repeat` there are more steps than a `u32` holds.
fn progress(done: u64, of: u64) -> Progress {
    let clamped = |count: u64| u32::try_from(count).unwrap_or(u32::MAX);
    Progress {
        done: clamped(done),
        of: clamped(of),
    }
}

fn outcome_of(ended: Ended) -> (OutcomeName, Option<String>) {
    match ended {
        Ended::Done => (OutcomeName::Done, None),
        Ended::NoEffect(why) => (OutcomeName::NoEffect, Some(why)),
        Ended::NoAnswer(why) | Ended::Refused(why) => (OutcomeName::Failed, Some(why)),
        Ended::Stopped => (OutcomeName::Interrupted, None),
    }
}
