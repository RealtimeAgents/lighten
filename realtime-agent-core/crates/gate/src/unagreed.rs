//! What the user was asked about and did not say yes to.
//!
//! A question before an action, the model's `confirm` or the shell's own, that ended without a yes
//! stands for the rest of the task: the same action at the same target is not posted without one,
//! whoever sends it and whether or not it asks. Left unanswered, or taken back, the question is put
//! again by the gate itself, [`crate::Settings::questions`] times at most; after a no, and after
//! that many, the action is refused, until the user says or does something. Their word is not taken
//! for the yes: it may have been to do something else first.
//!
//! It stands for what the question was about: with a question of its own that is about another
//! order, file or recipient the same button is asked about anew, and counted apart
//! ([`Gate::is_another`]). Without one nothing says that it is another, and in other words alone it is
//! the same.
//!
//! What is one target: a control of the same kind and name, wherever it has moved, in the window it
//! was in; where the control is not known, a point near the other, or what the shell asks about in
//! the same words. For keys and text, the same ones in that window. And a button and Return, where
//! Return may press the button, or Space, where the button may have the keyboard.

use ra_protocol::words::has_as_words;
use ra_protocol::{
    Act, Action, Asker, Button, Confirm, Element, ElementRole, Elements, Frontmost, Micros, NotOn,
    Platform, is_line_end,
};
use ra_words::say;

use crate::check::{points, window};
use crate::{Answer, Asked, FrameNote, Gate, Saw, anywhere};

/// A question that ended without a yes, and what it was about.
#[derive(Debug)]
pub(crate) struct Unagreed {
    action: Action,
    /// The control it was to land on, when that is known and has a name.
    control: Option<Element>,
    /// The window in front as the user was asked.
    front: Option<Frontmost>,
    by: Asker,
    question: Confirm,
    /// The model's question before that action, which the user may have said yes to before the shell
    /// asked.
    of_model: Option<Confirm>,
    /// What the window held then, and the last action that was carried out before.
    saw: Option<Saw>,
    after: Option<String>,
    /// The user said no, and nothing since.
    denied: bool,
    /// How often they were asked and did not answer, since they last said or did something.
    unanswered: u32,
}

/// How an action meets one the user has not said yes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Meets {
    /// It is the same.
    Same,
    /// It is Return, or has one in it, which may press the button, or send what stands there.
    Return,
    /// It is Space, which presses the button that has the keyboard.
    Space,
    /// Its text is still being written, and may become the same or get a Return in it.
    Perhaps,
}

/// The mouse button an action presses.
pub(crate) fn pressed(action: &Action) -> Option<Button> {
    match action {
        Action::Click { button, .. } | Action::MouseDown { button, .. } => Some(*button),
        _ => None,
    }
}

fn keys(action: &Action) -> Option<&[String]> {
    match action {
        Action::Key { keys, .. } | Action::KeyDown { keys } | Action::HoldKey { keys, .. } => {
            Some(keys)
        }
        _ => None,
    }
}

pub(crate) fn has_return(action: &Action) -> bool {
    match action {
        Action::Type { text } => text.contains(is_line_end),
        action => keys(action).is_some_and(|keys| keys.iter().any(|key| key == "enter")),
    }
}

/// Whether it is Return by itself, as a key.
pub(crate) fn is_return(action: &Action) -> bool {
    matches!(keys(action), Some([key]) if key == "enter")
}

/// Whether it may change what a button does: not when it only waits or looks.
pub(crate) fn changes(action: &Action) -> bool {
    !matches!(
        action,
        Action::Wait { .. } | Action::Move { .. } | Action::Scroll { .. }
    )
}

/// Whether it is Space by itself, as a key and not as a sign in a text.
fn is_space(action: &Action) -> bool {
    matches!(keys(action), Some([key]) if key == "space")
}

/// Whether typing the sign may take the keyboard from one control to another.
fn goes_on(sign: char) -> bool {
    sign == '\t' || is_line_end(sign)
}

/// Whether it has a Return after the first key that may take the keyboard out of a field: the second
/// Return, or one after a Tab.
fn has_return_beyond(action: &Action) -> bool {
    match action {
        Action::Type { text } => (text.replace("\r\n", "\n").split_once(goes_on))
            .is_some_and(|(_, beyond)| beyond.contains(is_line_end)),
        Action::Key { repeat, .. } => has_return(action) && *repeat > 1,
        _ => false,
    }
}

/// Whether it may take the keyboard from one control to another.
fn has_tab(action: &Action) -> bool {
    match action {
        Action::Type { text } => text.contains('\t'),
        action => keys(action).is_some_and(|keys| keys.iter().any(|key| key == "tab")),
    }
}

/// A control read again: of its kind and name, and not one of several that the text around them
/// tells apart.
fn one_control(a: &Element, b: &Element) -> bool {
    let apart = a.within.is_some() && b.within.is_some() && a.within != b.within;
    a.role == b.role && a.name == b.name && !apart
}

/// Whether it is one window, for all that is known: by its number, or by its title, as a dialog that
/// was closed comes back as another window.
fn one_window(a: Option<&Frontmost>, b: Option<&Frontmost>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return true;
    };
    a.app == b.app
        && match (&a.window, &b.window) {
            (Some(a), Some(b)) => a.id == b.id || a.title.is_some() && a.title == b.title,
            _ => true,
        }
}

/// Whether two questions of one asker are about two things: by the facts that both came with, else
/// by their words.
fn differ(a: &Confirm, b: &Confirm) -> bool {
    let two = |a: &Option<String>, b: &Option<String>| a.is_some() && b.is_some() && a != b;
    match (&a.about, &b.about) {
        (Some(a), Some(b)) => two(&a.to, &b.to) || two(&a.sends, &b.sends),
        _ => a.text != b.text,
    }
}

/// Whether both questions tell of one message to one recipient.
fn tell_the_same(a: &Confirm, b: &Confirm) -> bool {
    match (&a.about, &b.about) {
        (Some(a), Some(b)) => a.sends.is_some() && (&a.sends, &a.to) == (&b.sends, &b.to),
        _ => false,
    }
}

impl Unagreed {
    /// The question of `asker` before that action.
    fn question_of(&self, asker: Asker) -> Option<&Confirm> {
        match asker {
            asker if asker == self.by => Some(&self.question),
            Asker::Model => self.of_model.as_ref(),
            Asker::Shell => None,
        }
    }

    /// Why the action is refused without a question, in words for whoever sent it; `None` while the
    /// user may be asked.
    fn refuses(&self, meets: Meets, most: u32) -> Option<String> {
        let key = match meets {
            Meets::Return => Some("Return"),
            Meets::Space => Some("Space"),
            _ => None,
        };
        let what = key.map_or(String::new(), |key| {
            let asked = &self.question.text;
            format!("{key} may do what they were asked: \u{201c}{asked}\u{201d}. ")
        });
        let told = "do not try it again, in this way or another, before they have said something";
        if self.denied {
            return Some(format!("{what}{told}"));
        }
        (most > 0 && self.unanswered >= most).then(|| {
            let times = match self.unanswered {
                1 => "once".to_owned(),
                n => format!("{n} times"),
            };
            format!(
                "{what}asked {times}: {told}. Ask them in words, or go on with what does not \
                 need it"
            )
        })
    }

    /// The question put again, for an action on `control` that came without one.
    pub(crate) fn again(
        &self,
        meets: Meets,
        control: Option<&Element>,
        platform: Platform,
    ) -> Confirm {
        let asked = &self.question.text;
        // A browser of the app's own has the keyboard of the computer it runs on.
        let system = match platform {
            Platform::Macos | Platform::Fake => "macos",
            Platform::Windows => "windows",
            Platform::Linux => "linux",
            Platform::Page => std::env::consts::OS,
        };
        let text = match (meets, self.by) {
            (Meets::Return, _) => {
                say!(&ra_words::on(system, "ask.return_unagreed"), asked = asked)
            }
            // In its very words: a yes to them is what the shell goes by.
            (_, Asker::Shell) => return self.question.clone(),
            (_, Asker::Model) => {
                let of = |control: Option<&Element>| control.and_then(|one| one.within.clone());
                // It was alone then, and may be another one's by now.
                match of(control).filter(|_| of(self.control.as_ref()).is_none()) {
                    None => say!("ask.unagreed", asked = asked),
                    Some(now) => say!("ask.unagreed_of", asked = asked, now = now),
                }
            }
        };
        Confirm {
            text,
            timeout_ms: self.question.timeout_ms,
            about: None,
            folder: None,
        }
    }
}

impl Gate {
    /// The user said or did something: they may be asked again about all they have not agreed to.
    pub(crate) fn user_is_there(&mut self) {
        self.sure = None;
        for one in &mut self.unagreed {
            (one.denied, one.unanswered) = (false, 0);
        }
    }

    /// A task began. What the user left unanswered belonged to the one before; a no of theirs that
    /// they have said nothing after stands on, as a client or Live may begin a task by itself.
    pub fn new_task(&mut self) {
        self.task_over();
        self.unagreed.retain(|one| one.denied);
    }

    /// The task is over, and with it what the user said yes to for all of it: what a client or an
    /// instant command does next is none of it, though no other task began.
    pub fn task_over(&mut self) {
        self.for_task.clear();
        self.sure = None;
    }

    /// The question about `action_id` ended without a yes; without an `answer`, it was taken back.
    pub(crate) fn not_agreed(&mut self, action_id: &str, asked: Asked, answer: Option<Answer>) {
        let Asked::Shown(by, question, front) = asked else {
            return;
        };
        self.was_no_try(action_id);
        let act = &self.known[action_id].act;
        let own = self.own_question(action_id).is_some();
        let before = (self.unagreed.iter()).position(|one| {
            self.was_asked_of(one, act, own, &question.text)
                && (!own || self.is_another(one, action_id) == Some(false))
        });
        let new = Unagreed {
            action: act.action.clone(),
            control: self.control(act),
            front,
            by,
            question,
            of_model: act.confirm.clone(),
            saw: self.saw.clone(),
            after: self.applied.back().map(|(id, _)| id.clone()),
            denied: false,
            unanswered: 0,
        };
        let one = match before {
            Some(at) => &mut self.unagreed[at],
            None => self.unagreed.push_mut(new),
        };
        match answer {
            Some(Answer::No) => one.denied = true,
            Some(Answer::TimedOut) => one.unanswered += 1,
            Some(Answer::Yes | Answer::YesForTask) | None => {}
        }
    }

    /// The user said yes to the action: what it was asked about before is agreed to, but for another
    /// order, file or recipient. For a Return that is the one thing that the question named, of all that it may do in the window.
    pub(crate) fn agreed(&mut self, action_id: &str) {
        let act = &self.known[action_id].act;
        let own = (self.own_question(action_id)).map(|question| question.text.as_str());
        let meets = |one| {
            let meets = self.meets(one, act, own);
            meets.filter(|_| self.is_another(one, action_id) != Some(true))
        };
        let met: Vec<_> = self.unagreed.iter().map(meets).collect();
        // The question put again is about the first of them ([`Unagreed::again`]).
        let first = met.iter().position(Option::is_some);
        let named = first.filter(|_| own.is_none());
        let mut at = 0..met.len();
        self.unagreed.retain(|_| {
            let at = at.next().expect("one for each");
            match met[at] {
                Some(Meets::Same) => false,
                Some(Meets::Return | Meets::Space) => named != Some(at),
                Some(Meets::Perhaps) | None => true,
            }
        });
    }

    /// The action did not run for want of a yes: that says nothing of what trying it does.
    pub(crate) fn was_no_try(&mut self, action_id: &str) {
        self.tries.list.retain(|one| one.action_id != action_id);
    }

    /// Whether the question before `act` was about `one` too. One that the act brought itself, its
    /// `own`, before a Return says nothing of the button that this may press.
    fn was_asked_of(&self, one: &Unagreed, act: &Act, own: bool, text: &str) -> bool {
        match self.meets(one, act, Some(text)) {
            Some(Meets::Same) => true,
            Some(Meets::Return | Meets::Space) => !own,
            Some(Meets::Perhaps) | None => false,
        }
    }

    /// The question of `asker` that the action came with. The shell has one when it held it back.
    fn question_of(&self, action_id: &str, asker: Asker) -> Option<&Confirm> {
        match asker {
            Asker::Model => self.known[action_id].act.confirm.as_ref(),
            Asker::Shell => {
                let held = self.shell_asks.as_ref();
                (held.filter(|(held, _)| held == action_id)).map(|(_, confirm)| confirm)
            }
        }
    }

    /// The question the action came with: the shell's, when it held it back, else the model's.
    fn own_question(&self, action_id: &str) -> Option<&Confirm> {
        let of = |asker| self.question_of(action_id, asker);
        of(Asker::Shell).or_else(|| of(Asker::Model))
    }

    /// Whether the questions of the action are about something else than those before `one` were;
    /// `None` when no asker asked both times: the shell says which button it is, and to whom a message
    /// goes, where it knows; the model says what for, in words that it may change for the same thing.
    fn is_another(&self, one: &Unagreed, action_id: &str) -> Option<bool> {
        let both = |asker| Some((one.question_of(asker)?, self.question_of(action_id, asker)?));
        let (of_shell, of_model) = (both(Asker::Shell), both(Asker::Model));
        match (of_shell, of_model) {
            (Some((then, now)), _) if differ(then, now) => Some(true),
            (Some((then, now)), _) if tell_the_same(then, now) => Some(false),
            (_, Some((then, now))) => Some(then.text != now.text && !self.is_as_then(one)),
            (of_shell, None) => of_shell.map(|_| false),
        }
    }

    /// Whether all is as it was when the user was asked about `one`: nothing was done since that may
    /// change what the button does, and the fields hold what they held. Another question is then the
    /// same one in other words.
    fn is_as_then(&self, one: &Unagreed) -> bool {
        let since = self.applied.iter().rev();
        let mut since = since.take_while(|(id, _)| one.after.as_ref() != Some(id));
        let changes = |(id, _): &(String, Micros)| {
            (self.known.get(id)).is_none_or(|known| changes(&known.act.action))
        };
        let fields = |saw: &Saw| saw.fields.clone();
        let (then, now) = (
            one.saw.as_ref().map(fields),
            self.sees().as_ref().map(fields),
        );
        !since.any(changes) && (then.is_none() || now.is_none() || then == now)
    }

    /// What the action meets that the user has not said yes to, and how; without what its own
    /// question tells it apart from.
    pub(crate) fn unagreed_to(&self, action_id: &str) -> impl Iterator<Item = (&Unagreed, Meets)> {
        let act = &self.known[action_id].act;
        let asks = self
            .own_question(action_id)
            .map(|question| question.text.as_str());
        let of_model = act.confirm.is_some();
        let met = move |one| {
            let meets = self.meets(one, act, asks)?;
            (!self.is_another(one, action_id).unwrap_or(of_model)).then_some((one, meets))
        };
        self.unagreed.iter().filter_map(met)
    }

    /// Why the action is refused, when the user is not to be asked again about what it meets.
    /// They are not about what a policy does unless it has a question for it: the rest of what it
    /// does would stand still until they answer.
    pub(crate) fn refuses(&self, action_id: &str) -> Option<String> {
        let most = self.settings.questions;
        let mut met = self.unagreed_to(action_id).peekable();
        let of_a_policy =
            self.known[action_id].act.guard.is_some() && self.own_question(action_id).is_none();
        let waits = of_a_policy && met.peek().is_some();
        let refuses = |(one, meets): (&Unagreed, Meets)| one.refuses(meets, most);
        met.find_map(refuses).or_else(|| {
            let why = "they have not answered yet, and a policy does not wait for them";
            waits.then(|| why.to_owned())
        })
    }

    /// The control the act presses, as the core found it or as the basis frame shows it there; one
    /// without a name would not be known again.
    pub(crate) fn control(&self, act: &Act) -> Option<Element> {
        let under = || {
            let at = *points(&act.action).first()?;
            let table = self.frame_note(act.basis_frame)?.elements.as_ref()?;
            table.at(at).cloned()
        };
        pressed(&act.action)?;
        let control = act.control.clone().or_else(under);
        control.filter(|control| control.name.is_some())
    }

    /// Whether `act` is what `one` is about; `asks` is the question before it, when it has one.
    fn meets(&self, one: &Unagreed, act: &Act, asks: Option<&str>) -> Option<Meets> {
        let control = self.control(act);
        // The shell's question says what the action lands on, as far as nothing else does.
        let known = one.control.is_some() && control.is_some();
        if !known && one.by == Asker::Shell && asks == Some(one.question.text.as_str()) {
            return Some(Meets::Same);
        }
        let (before, now) = (&one.action, &act.action);
        if let (
            Action::Open { target, app, .. },
            Action::Open {
                target: t, app: a, ..
            },
        ) = (before, now)
        {
            return ((target, app) == (t, a)).then_some(Meets::Same);
        }
        let front = self
            .frames
            .back()
            .and_then(|frame| frame.frontmost.as_ref());
        if !one_window(one.front.as_ref(), front) {
            return None;
        }
        let near = || {
            (points(before).iter().zip(&points(now)))
                .all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) <= self.settings.same_target_px)
        };
        let same = match (pressed(before), pressed(now)) {
            (Some(a), Some(b)) => {
                a == b
                    && match (&one.control, &control) {
                        (Some(a), Some(b)) => one_control(a, b),
                        _ => near(),
                    }
            }
            // The keys were to do what a button there does, by the question's words. A link or a
            // row that they name besides does something else.
            (None, Some(Button::Left)) if points(before).is_empty() => {
                let does = |control: &Element| {
                    matches!(control.role, ElementRole::Button | ElementRole::MenuItem)
                };
                let name = control.filter(does).and_then(|control| control.name);
                name.is_some_and(|name| has_as_words(&one.question.text, &name))
            }
            _ => match (before, now) {
                (Action::Type { text }, Action::Type { text: begun }) if act.more => {
                    return text.starts_with(begun.as_str()).then_some(Meets::Perhaps);
                }
                _ => match (keys(before), keys(now)) {
                    (Some(a), Some(b)) => a.len() == b.len() && a.iter().all(|key| b.contains(key)),
                    _ => anywhere(before) == anywhere(now) && near(),
                },
            },
        };
        if same {
            return Some(Meets::Same);
        }
        if is_space(now) && pressed(before) == Some(Button::Left) {
            let has_it = self.may_have_the_keyboard(one.control.as_ref());
            return (has_it && self.shows(one.control.as_ref())).then_some(Meets::Space);
        }
        let returns = match before {
            // Two texts are two messages, or two commands.
            Action::Type { .. } => has_return(before) && !matches!(now, Action::Type { .. }),
            Action::Key { .. } => has_return(before) && matches!(now, Action::Type { .. }),
            _ => pressed(before) == Some(Button::Left) && self.shows(one.control.as_ref()),
        };
        if !returns {
            return None;
        }
        let presses = match self.in_search_field() {
            true => has_return_beyond(now),
            false => has_return(now),
        };
        // What follows of a text goes to the executor as it comes, past the checks: where a Return in
        // it needs a yes, the whole text is waited for.
        match presses {
            true => Some(Meets::Return),
            false => act.more.then_some(Meets::Perhaps),
        }
    }

    /// The buttons of this window that a Space in the action may press, for the shell, which sees what
    /// has the keyboard.
    pub(crate) fn not_on(&self, action_id: &str) -> Vec<NotOn> {
        let act = &self.known[action_id].act;
        let has_space = match &act.action {
            Action::Type { text } => text.contains(' ') || act.more,
            action => is_space(action),
        };
        if !has_space {
            return Vec::new();
        }
        let front = (self.frames.back()).and_then(|frame| frame.frontmost.as_ref());
        let of = |one: &Unagreed| {
            let there =
                pressed(&one.action) == Some(Button::Left) && one_window(one.front.as_ref(), front);
            let control = one.control.as_ref().filter(|_| there)?;
            let why = one.refuses(Meets::Space, self.settings.questions).unwrap_or_else(|| {
                let asked = &one.question.text;
                format!(
                    "Space may do what they were asked: \u{201c}{asked}\u{201d}. They have not said yes: \
                     click it, and they are asked again"
                )
            });
            Some(NotOn {
                role: control.role,
                name: control.name.clone()?,
                why,
            })
        };
        self.unagreed.iter().filter_map(of).collect()
    }

    /// Whether the newest frame may show the control: not when it lists all there are without it.
    fn shows(&self, control: Option<&Element>) -> bool {
        let table = self.frames.back().and_then(|frame| frame.elements.as_ref());
        let (Some(control), Some(Elements { items, truncated })) = (control, table) else {
            return true;
        };
        *truncated || items.iter().any(|item| one_control(control, item))
    }

    /// Whether the agent itself put the keyboard into a search field, where Return searches, and
    /// nothing since then may have taken it elsewhere.
    fn in_search_field(&self) -> bool {
        for act in self.done_since_the_user() {
            match &act.action {
                Action::Type { text } if !text.contains(goes_on) => {}
                Action::Move { .. } | Action::Scroll { .. } | Action::Wait { .. } => {}
                action if pressed(action).is_some() => {
                    let window_of = |frame: Option<&FrameNote>| frame.and_then(window);
                    let there = window_of(self.frame_note(act.basis_frame));
                    let role = self.control(act).map(|control| control.role);
                    return role == Some(ElementRole::SearchField)
                        && there == window_of(self.frames.back());
                }
                _ => return false,
            }
        }
        false
    }

    /// Whether the control may have the keyboard by what the agent did: it was clicked last, or Tab
    /// was pressed since the last click.
    fn may_have_the_keyboard(&self, control: Option<&Element>) -> bool {
        let mut done = self.done_since_the_user();
        let last = done.find(|act| has_tab(&act.action) || pressed(&act.action).is_some());
        last.is_some_and(|act| {
            has_tab(&act.action)
                || (control.zip(self.control(act).as_ref())).is_some_and(|(a, b)| one_control(a, b))
        })
    }

    /// What the agents did since the user last did something themselves, the last one first.
    fn done_since_the_user(&self) -> impl Iterator<Item = &Act> {
        let since_us = self.last_input_us.unwrap_or(0);
        (self.applied.iter().rev())
            .take_while(move |(_, end_us)| *end_us >= since_us)
            .filter_map(|(id, _)| Some(&self.known.get(id)?.act))
    }
}
