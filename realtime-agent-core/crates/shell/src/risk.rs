//! Which actions need the user's word whatever the model wrote, judged from what lies under them. The
//! one judgement for every system: a shell says what is there ([`Under`]) and what each key does on it
//! ([`System`]). The model can ask for more with `confirm`; it cannot ask for less.

// The control under a click decides, found among a few roles, by words in its name, in the languages of
// `data/ask-first.json`, and a control with no name counts too. Return asks only where it sends (a chat app's
// text field) or on a button whose name is risky, never in a search field, and typing into a password field
// asks.
//
// The rules the user can switch off ([`Rules`]): Return and a paste in a terminal, the Delete key
// with Command in the file manager, and the words remove, uninstall, clear, reset, format, move,
// rename, replace, install, merge and deploy, with the names that only look costly passed over. The
// quit and close shortcuts ask, a close only when the window would lose something.

use std::path::Path;

use ra_protocol::{About, Action, ElementRole, Point};
use ra_words::{Wording, say};
use serde::Deserialize;
use serde_json::Value;

use crate::about::tells_of_another;
use crate::ask_first::{Apps, AskFirst, ControlName};
use crate::elements::Table;
use crate::keyboard::{KeyDoes, System};
use crate::landing::{Landing, WindowAt};
use crate::message::{Draft, is_field, it_may_send, letter};
use crate::passwords;
use crate::plan::{Act, Mods};

/// A control as the system's accessibility reads it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Control {
    /// Its app's name, for the user.
    pub app: Wording,
    pub app_id: Option<String>,
    /// `None` for what is no control: a window, a picture, a text.
    pub role: Option<ElementRole>,
    /// The button of a window's own frame that closes it.
    pub closes_window: bool,
    /// A menu, or its name in the menu bar, which only opens it.
    pub is_menu: bool,
    /// It was read, and is none of the kinds of `role`: a list, a picture. Without this one that has
    /// the keyboard and no role may be anything, a chat's own text field too.
    pub is_other: bool,
    pub name: String,
    /// What a field shows while it is empty.
    pub placeholder: Option<String>,
}

/// What is selected in the app in front.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selected {
    /// Those that could be read of the first few, as the app has them: more of them in one question
    /// nobody reads.
    pub names: Vec<String>,
    /// How many are selected.
    pub count: usize,
}

impl Selected {
    pub(crate) fn more(&self) -> usize {
        self.count.saturating_sub(self.names.len())
    }

    /// As a question lists them: "a.txt", "b.txt" and 3 more.
    fn listed(&self) -> Wording {
        let quoted = |name: &String| say!("text.quoted", name = name);
        let mut all: Vec<Wording> = self.names.iter().map(quoted).collect();
        if self.more() > 0 {
            all.push(say!("text.more", count = self.more()));
        }
        let last = all.pop();
        let first = all
            .into_iter()
            .reduce(|list, next| say!("text.names", first = list, next = next));
        match (first, last) {
            (Some(first), Some(last)) => say!("text.names_last", first = first, next = last),
            (first, last) => first.or(last).unwrap_or_default(),
        }
    }
}

/// What the system says is under an action, asked just before it is done.
pub trait Under: Send + Sync {
    fn control(&self, at: Point) -> Option<Control>;
    /// What has the keyboard; `role` is `None` where it cannot be read.
    fn focus(&self) -> Option<Control>;
    /// The same by a number of its own for as long as one action lasts, by which it is told from another
    /// control that looks the same; `None` where the system or the app gives none.
    fn keyboard(&self) -> Option<u64> {
        None
    }
    /// Whether the control of that number has the keyboard still; `None` where its app does not answer.
    fn keeps_keyboard(&self, _: u64) -> Option<bool> {
        None
    }
    /// The button that Enter presses in the window with the keyboard, wherever in it that is;
    /// `None` where there is none, or the system does not say.
    fn default_button(&self) -> Option<Control> {
        None
    }
    /// The text in what has the keyboard; `None` where the app does not say.
    fn written(&self) -> Option<String>;
    /// The title of the window at `at`, or of the one with the keyboard.
    fn title(&self, at: Option<Point>) -> Option<String>;
    /// Whether that window has changes that are not saved: by its title, which begins or ends with one
    /// of these marks then, unless the system says it otherwise.
    fn is_unsaved(&self, at: Option<Point>, marks: &[String]) -> bool {
        let title = self.title(at).unwrap_or_default();
        let has =
            |mark: &String| title.starts_with(mark.as_str()) || title.ends_with(mark.as_str());
        marks.iter().any(has)
    }
    /// What is selected where the keyboard is, which a key deletes; with `item`, a menu's item there,
    /// what that acts on. `None` where the system does not say.
    fn selection(&self, item: Option<Point>) -> Option<Selected> {
        let _ = item;
        None
    }
    fn windows(&self, at: Point) -> Vec<WindowAt>;
    fn window(&self, at: Point) -> Option<u32>;
    /// The app and the window in front.
    fn front(&self) -> Option<(i64, Option<u32>)>;
    /// The window of this app that has the keyboard, as the app says, where that may be another than
    /// the one in front.
    fn has_keyboard(&self, pid: i64) -> Option<u32> {
        let (front, window) = self.front()?;
        window.filter(|_| front == pid)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Question {
    pub text: Wording,
    /// The name of the control in it, which says what that does.
    pub names: Option<String>,
    /// The message that is about to be sent, when it is known for certain
    /// ([`Draft::sent_for_certain`]).
    pub sends: Option<String>,
    /// What is about to be deleted, when it is what is selected and the app says that.
    pub deletes: Option<Selected>,
    /// The question as it is while that is not known, where `text` has the message or the names of what
    /// is deleted: a yes to it covers this one.
    pub unquoted: Option<String>,
}

impl Question {
    fn of(text: Wording) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    /// In English, as it is while it is not known what is sent or deleted.
    pub fn plain(&self) -> &str {
        self.unquoted.as_deref().unwrap_or(self.text.as_str())
    }

    /// Whether `question` was this one. A yes to any other says nothing about this action, whatever
    /// words it shares with it: "Keep the file and skip Delete?" is no yes to Delete. The gate may
    /// have put to this question what it knows of the message
    /// ([`ra_embed::ShellEvent::NeedsConfirm`]).
    pub fn is_covered(&self, question: &str) -> bool {
        let is_this = (question.strip_prefix(self.text.as_str()))
            .is_some_and(|more| more.is_empty() || self.sends.is_some() && more.starts_with(' '));
        is_this || self.unquoted.as_deref() == Some(question)
    }
}

/// What the user was told of the action they were asked about last.
#[derive(Debug, Clone, Default)]
pub struct Told(Option<(String, About)>);

impl Told {
    /// Whether the user said `yes` to this question about this action, knowing what it does now. If
    /// not, it is what they are asked next.
    pub fn agreed(
        &mut self,
        action: &str,
        yes: Option<&str>,
        asked: &Question,
        about: Option<&About>,
    ) -> bool {
        let told = self.0.as_ref().filter(|(id, _)| id == action);
        let agreed = yes.is_some_and(|yes| asked.is_covered(yes))
            && !told.is_some_and(|(_, told)| tells_of_another(told, about));
        if !agreed {
            self.0 = about.map(|about| (action.into(), about.clone()));
        }
        agreed
    }
}

/// The rules the user can switch off, and the lists they go by. Those about sending, paying, deleting,
/// granting and passwords are not among them: they always apply.
#[derive(Debug, Clone)]
pub struct Rules {
    pub system: System,
    pub quit_and_close: bool,
    pub terminal: bool,
    pub file_delete: bool,
    pub change_words: bool,
    /// Text goes into a password field once the user said yes to it. Without this it never does,
    /// and nobody is asked.
    pub types_passwords: bool,
    pub question_ms: u32,
    pub ask_first: AskFirst,
}

impl Default for Rules {
    fn default() -> Self {
        Self::of(System::HERE)
    }
}

impl Rules {
    pub fn of(system: System) -> Self {
        Self {
            system,
            quit_and_close: true,
            terminal: true,
            file_delete: true,
            change_words: true,
            types_passwords: true,
            question_ms: 30_000,
            ask_first: AskFirst::standard(system),
        }
    }

    /// As the configuration file has them. A part of it that cannot be read says so in the second
    /// place, and the app's own stand.
    pub fn read(system: System, config: &Value) -> (Self, Option<Wording>) {
        let on = |name: &str| config["safety"]["ask"][name] != Value::Bool(false);
        let standard = Self::of(system);
        let (ask_first, wrong) = match AskFirst::with(system, &config["safety"]["ask_first"]) {
            Ok(lists) => (lists, None),
            Err(why) => (standard.ask_first, Some(why)),
        };
        let asked = config["session"]["confirm_timeout_ms"].as_u64();
        let rules = Self {
            system,
            quit_and_close: on("quit_close"),
            terminal: on("terminal"),
            file_delete: on("finder_delete"),
            change_words: on("change_words"),
            types_passwords: standard.types_passwords,
            question_ms: asked
                .and_then(|ms| u32::try_from(ms).ok())
                .filter(|ms| *ms > 0)
                .unwrap_or(standard.question_ms),
            ask_first,
        };
        (rules, wrong)
    }

    fn apps(&self) -> &Apps {
        &self.ask_first.apps
    }

    /// Whether the rule about what a key does is on.
    fn covers(&self, does: KeyDoes) -> bool {
        match does {
            KeyDoes::Quits { .. } | KeyDoes::ClosesApp | KeyDoes::Closes { .. } => {
                self.quit_and_close
            }
            KeyDoes::Pastes => self.terminal,
            KeyDoes::Trashes => self.file_delete,
            // What is deleted for good is so whatever is switched off.
            KeyDoes::Deletes | KeyDoes::EmptiesTrash => true,
            KeyDoes::Enter | KeyDoes::Space | KeyDoes::SendsMail => true,
        }
    }
}

/// By what the user's word on an action is asked. Every kind of action has its place here: one that is
/// added to the protocol does not build before somebody has said which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    /// By what lies under its clicks and keys ([`Ask::question`]).
    Input,
    /// By what is opened ([`Rules::opening`]).
    Opening,
    /// Never: it moves a control into sight, and no app takes it for a click or a key.
    Nothing,
}

impl Asks {
    pub fn of(action: &Action) -> Self {
        match action {
            Action::Click { .. }
            | Action::MouseDown { .. }
            | Action::MouseUp { .. }
            | Action::Move { .. }
            | Action::Drag { .. }
            | Action::Scroll { .. }
            | Action::Type { .. }
            | Action::Key { .. }
            | Action::KeyDown { .. }
            | Action::KeyUp { .. }
            | Action::HoldKey { .. }
            | Action::Wait { .. }
            | Action::ReleaseAll {} => Self::Input,
            Action::Open { .. } => Self::Opening,
            Action::Reveal { .. } => Self::Nothing,
        }
    }
}

impl Rules {
    /// The question before a file is opened that runs then: opening a script is running it. An installed
    /// app is opened without one, as from the Dock, and so are a page and a document. `within` is the
    /// app it is opened in, by its name and its id: any other than a terminal shows it. Whatever is
    /// on another computer is asked about, and nothing looks at it before the yes: a look is enough
    /// for Windows to go there and to offer it the user's sign-in.
    pub fn opening(&self, file: &Path, within: Option<(&str, Option<&str>)>) -> Option<Question> {
        if self.system == System::Windows && is_elsewhere(file) {
            let what = say!("text.quoted", name = file.display().to_string());
            let asked = match within {
                None => say!("ask.open", what = what),
                Some((app, _)) => say!("ask.open_in", what = what, app = app),
            };
            return Some(Question::of(asked.then(say!("does.elsewhere"))));
        }
        let file = file.canonicalize().unwrap_or_else(|_| file.into());
        let runs = match file.extension() {
            Some(end) => {
                let end = end.to_string_lossy().to_lowercase();
                self.ask_first.programs.contains(&end)
            }
            None => is_executable(&file),
        };
        let shown = say!("text.quoted", name = file.display().to_string());
        match within {
            _ if !runs => None,
            None => Some(Question::of(
                say!("ask.open", what = shown).then(say!("does.runs_program")),
            )),
            Some((app, id)) => {
                let words = &self.ask_first.words;
                let named = ControlName::new(app).says(&words.terminal, words).is_some();
                let terminal = &self.apps().terminal;
                let known = |name: &str| terminal.iter().any(|one| one.eq_ignore_ascii_case(name));
                (named || known(app) || id.is_some_and(known)).then(|| {
                    Question::of(
                        say!("ask.open_in", what = shown, app = app)
                            .then(say!("does.runs_program")),
                    )
                })
            }
        }
    }
}

/// Whether a path of Windows leads to another computer, as `\\server\share` does, with either sign: all
/// that begin with two of them count, for `\\?\UNC` and others lead there too.
fn is_elsewhere(file: &Path) -> bool {
    let name = file.to_string_lossy();
    let mut signs = name.chars();
    let mut is_sign = || matches!(signs.next(), Some('\\' | '/'));
    is_sign() && is_sign()
}

#[cfg(unix)]
fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0)
}

/// Windows goes by the end of the name alone.
#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

/// The controls whose names are looked at, as a question calls them.
fn control_word(role: ElementRole) -> Option<Wording> {
    match role {
        ElementRole::Button => Some(say!("control.button")),
        ElementRole::MenuButton => Some(say!("control.menu_button")),
        ElementRole::MenuItem => Some(say!("control.menu_item")),
        ElementRole::Link => Some(say!("control.link")),
        _ => None,
    }
}

fn is_text(role: Option<ElementRole>) -> bool {
    matches!(
        role,
        Some(ElementRole::TextArea | ElementRole::TextField | ElementRole::PasswordField)
    )
}

/// Whether what has the keyboard takes Enter itself: a text of several lines, a search and an open
/// menu. Anywhere else, in a field of one line too, it presses the window's default button.
fn keeps_enter(focus: &Control) -> bool {
    use ElementRole::{MenuItem, SearchField, TextArea};
    focus.is_menu || matches!(focus.role, Some(TextArea | SearchField | MenuItem))
}

fn is(list: &[String], app: &Control) -> bool {
    app.app_id.as_ref().is_some_and(|id| list.contains(id))
}

/// A window as far as closing it could lose something.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WindowState {
    pub unsaved: bool,
    /// How many tabs the newest list of controls has of the window in front.
    pub tabs: usize,
}

/// The controls of the window in front as the newest frame has them, read only where they matter.
pub type Listed<'a, 't> = &'a (dyn Fn() -> Option<&'t Table> + 'a);

pub(crate) struct Judge<'a, 't> {
    pub rules: &'a Rules,
    pub table: Listed<'a, 't>,
    /// What is sent, asked for only where a message is.
    message: &'a dyn Fn() -> Option<String>,
}

/// How a control is pressed.
struct Pressed<'a> {
    /// The keys that press it in the mouse's place.
    keys: Option<&'a str>,
    /// What a menu's item there acts on, asked for only for one that deletes.
    selected: &'a dyn Fn() -> Option<Selected>,
}

impl Judge<'_, '_> {
    pub(crate) fn is_terminal(&self, focus: &Control) -> bool {
        let words = &self.rules.ask_first.words;
        is(&self.rules.apps().terminal, focus)
            || (is_text(focus.role)
                && ControlName::new(&focus.name)
                    .says(&words.terminal, words)
                    .is_some())
    }

    fn sends_messages(&self, app: &Control) -> bool {
        is(&self.rules.apps().chat, app) || is(&self.rules.apps().mail, app)
    }

    pub(crate) fn pastes(&self, name: &ControlName) -> bool {
        let words = &self.rules.ask_first.words;
        words.paste.iter().any(|paste| name.begins(paste))
    }

    /// The question `ask` about a control of this name, with why it is asked; `None` when it is not.
    fn says(&self, ask: &Wording, name: &ControlName, on: &Control) -> Option<Wording> {
        let words = &self.rules.ask_first.words;
        if name.says(&words.ask, words).is_some() {
            return Some(ask.clone());
        }
        // A link with the word opens a page.
        let quits = || name.says(&words.quit, words).is_some();
        if self.rules.quit_and_close && on.role != Some(ElementRole::Link) && quits() {
            return Some(ask.clone().then(say!("does.quits")));
        }
        if self.rules.terminal && is(&self.rules.apps().terminal, on) && self.pastes(name) {
            return Some(ask.clone().then(say!("does.paste_runs")));
        }
        let word = name.says(&words.change, words)?;
        let because = || say!("does.word", word = word);
        (self.rules.change_words).then(|| ask.clone().then(because()))
    }

    fn click(
        &self,
        on: &Control,
        by: Pressed,
        window: impl FnOnce() -> WindowState,
        focus: impl FnOnce() -> Option<Control>,
    ) -> Option<Question> {
        if self.rules.quit_and_close && on.closes_window {
            let ask = say!("ask.click_close", app = &on.app);
            return closing(window(), true, ask, None);
        }
        let word = control_word(on.role?)?;
        let name = on.name.trim();
        if name.is_empty() {
            return self.sends_messages(on).then(|| {
                Question::of(match by.keys {
                    Some(keys) => say!("ask.press", keys = keys, app = &on.app),
                    None => say!("ask.click_unnamed", control = word, app = &on.app),
                })
            });
        }
        let read = ControlName::new(name);
        let ask = match by.keys {
            Some(keys) => {
                say!(
                    "ask.press_on",
                    keys = keys,
                    control = word,
                    name = name,
                    app = &on.app
                )
            }
            None => say!("ask.click", control = word, name = name, app = &on.app),
        };
        let words = &self.rules.ask_first.words;
        let question = |text| Question {
            names: Some(name.to_string()),
            ..Question::of(text)
        };
        if let Some(asked) = self.says(&ask, &read, on) {
            let sends = (read.says(&words.send, words)).and_then(|_| (self.message)());
            let deletes = (on.role == Some(ElementRole::MenuItem) && self.deletes(name))
                .then(by.selected)
                .flatten();
            let text = match &deletes {
                Some(what) => (asked.clone()).then(say!("does.selected", what = what.listed())),
                None => asked.clone(),
            };
            return Some(Question {
                sends,
                unquoted: deletes.as_ref().map(|_| asked.into()),
                deletes,
                ..question(text)
            });
        }
        if self.rules.terminal
            && self.pastes(&read)
            && focus().is_some_and(|focus| self.is_terminal(&focus))
        {
            return Some(question(ask.then(say!("does.paste_runs"))));
        }
        // A dialog's own Close button closes the dialog.
        let closes = || words.close.iter().any(|close| read.begins(close));
        if self.rules.quit_and_close && on.role == Some(ElementRole::MenuItem) && closes() {
            let whole = words.whole_window.iter().any(|word| read.mentions(word));
            return closing(window(), whole, ask, Some(name));
        }
        None
    }

    /// What the key does, where that can raise a question: only then is what has the keyboard read.
    pub(crate) fn may_ask(&self, key: &str, held: Mods) -> Option<KeyDoes> {
        let does = self.rules.system.does(key, held);
        does.filter(|does| self.rules.covers(*does))
    }

    fn press(
        &self,
        key: &str,
        held: Mods,
        focus: &Control,
        window: impl FnOnce() -> WindowState,
        selected: impl FnOnce() -> Option<Selected>,
    ) -> Option<Question> {
        let system = self.rules.system;
        let chord = system.chord(held, key);
        let ask = say!("ask.press", keys = &chord, app = &focus.app);
        let asks = |why: Wording| Some(Question::of(ask.clone().then(why)));
        let in_files = is(&self.rules.apps().files, focus);
        // While a file is renamed, or looked for, they delete a part of a text.
        let writes = is_text(focus.role) || focus.role == Some(ElementRole::SearchField);
        let deletes = |unnamed: &str, named: &str| {
            let deletes = selected();
            let why = |key: &str| Wording::new(key, []);
            let text = match &deletes {
                Some(what) => ask
                    .clone()
                    .then(Wording::new(named, [("what", what.listed())])),
                None => ask.clone().then(why(unnamed)),
            };
            Some(Question {
                unquoted: (deletes.as_ref()).map(|_| ask.clone().then(why(unnamed)).into()),
                deletes,
                ..Question::of(text)
            })
        };
        match self.may_ask(key, held)? {
            KeyDoes::Enter => {}
            // It presses the control that has the keyboard, but for a link: there a page scrolls.
            // With Ctrl and the like it is a shortcut.
            KeyDoes::Space => {
                let alone = !held.ctrl && !held.alt && !held.win;
                let by = Pressed {
                    keys: Some(&chord),
                    selected: &|| None,
                };
                let presses = alone && focus.role != Some(ElementRole::Link);
                return presses
                    .then(|| self.click(focus, by, window, || None))
                    .flatten();
            }
            KeyDoes::SendsMail => {
                return is(&self.rules.apps().mail, focus)
                    .then(|| asks(say!("does.sends")))
                    .flatten();
            }
            KeyDoes::Quits { surely: true } => return asks(say!("does.quits")),
            KeyDoes::Quits { surely: false } => return asks(say!("does.may_quit")),
            KeyDoes::ClosesApp => return asks(say!("does.closes_app")),
            KeyDoes::Closes { whole } => return closing(window(), whole, ask, None),
            KeyDoes::Pastes => {
                return self
                    .is_terminal(focus)
                    .then(|| asks(say!("does.paste_runs")))
                    .flatten();
            }
            KeyDoes::Trashes | KeyDoes::Deletes | KeyDoes::EmptiesTrash if !in_files || writes => {
                return None;
            }
            KeyDoes::EmptiesTrash => return asks(say!("does.empties_trash")),
            KeyDoes::Deletes => return deletes("does.deletes", "does.deletes_named"),
            // What is selected is read on a Mac alone.
            KeyDoes::Trashes => {
                return deletes(&system.says("does.to_trash"), "does.to_trash_named");
            }
        }
        // A page's own shortcut works wherever the keyboard is in a draft; on a link it opens a tab.
        let in_page =
            is(&self.rules.apps().browser, focus) && focus.role != Some(ElementRole::Link);
        if system.is_shortcut(held) && (in_page || self.sends_messages(focus)) {
            return asks(say!("does.may_send"));
        }
        // In a search field Return searches: a chat app's, and a terminal's Find bar.
        let searches = focus.role == Some(ElementRole::SearchField);
        // What has the keyboard in a chat app may be its text field even when it cannot be read.
        let in_chat = || {
            let may_be_text = focus.role.is_none() && !focus.is_other && !focus.is_menu;
            is(&self.rules.apps().chat, focus) && (may_be_text || is_text(focus.role))
        };
        let in_message = || {
            let words = &self.rules.ask_first.words;
            is(&self.rules.apps().browser, focus) && is_field(focus, self.table, words)
        };
        if !held.shift && !held.alt && (in_chat() || in_message()) {
            let sends = (self.message)();
            let text = |sends| ask.clone().then(it_may_send(sends));
            return Some(Question {
                unquoted: sends.as_ref().map(|_| text(None).into()),
                sends: sends.clone(),
                ..Question::of(text(sends.as_deref()))
            });
        }
        if self.rules.terminal
            && !system.is_for_the_window(held)
            && !searches
            && self.is_terminal(focus)
        {
            return asks(say!("does.runs"));
        }
        let word = control_word(focus.role?)?;
        let ask = say!(
            "ask.press_on",
            keys = chord,
            control = word,
            name = &focus.name,
            app = &focus.app,
        );
        Some(Question {
            names: Some(focus.name.clone()),
            ..Question::of(self.says(&ask, &ControlName::new(&focus.name), focus)?)
        })
    }
}

fn closing(
    window: WindowState,
    whole: bool,
    ask: Wording,
    names: Option<&str>,
) -> Option<Question> {
    let why = if window.unsaved {
        say!("does.unsaved")
    } else if whole && window.tabs > 1 {
        say!("does.closes_tabs", tabs = window.tabs)
    } else {
        return None;
    };
    Some(Question {
        names: names.map(String::from),
        ..Question::of(ask.then(why))
    })
}

/// All that a question before clicks and keys goes by, but for them.
pub struct Ask<'a, 't> {
    pub rules: &'a Rules,
    pub under: &'a dyn Under,
    pub table: Listed<'a, 't>,
    pub landing: &'a Landing,
    /// What was typed before. Without it nothing is quoted, and no app asked whether it is still there.
    pub draft: Option<&'a Draft>,
    /// A password field was clicked a moment ago, and may have the keyboard before the system says
    /// so.
    pub into_password: bool,
}

impl Ask<'_, '_> {
    /// The question these need the user's word on first, if any, and the same as facts, where it may be
    /// told ([`About`]): nothing is of an app the user keeps out of the picture. What the system is asked
    /// for is only what can matter: moves, scrolls and other keys ask it for nothing, a click for one point.
    pub fn question(&self, acts: &[Act]) -> Option<(Question, Option<About>)> {
        let (rules, under) = (self.rules, self.under);
        let message = || self.draft?.sent_for_certain(acts, under);
        let judge = Judge {
            rules,
            table: self.table,
            message: &message,
        };
        let mut focus: Option<Option<Control>> = None;
        let mut focused = || focus.get_or_insert_with(|| under.focus()).clone();
        let mut by_enter: Option<Option<Control>> = None;
        let is_kept_out = |control: &Control| self.landing.is_excluded(control.app_id.as_deref());
        let window = |at: Option<Point>| {
            let table = (self.table)();
            // The tabs listed are the front window's: they say nothing of a window behind it.
            let other = at
                .and_then(|at| under.window(at))
                .is_some_and(|window| Some(window) != table.map(|table| table.window));
            let tab = |item: &&ra_protocol::Element| item.role == ElementRole::Tab;
            WindowState {
                unsaved: under.is_unsaved(at, &rules.ask_first.unsaved_marks),
                tabs: match table {
                    Some(table) if !other => table.items.iter().filter(tab).count(),
                    _ => 0,
                },
            }
        };
        let mut read: Vec<Point> = Vec::new();
        // Only a text has keys and then more text, and its keys are Tab and Enter.
        let mut keys = false;
        for act in acts {
            match act {
                // Where the button goes down and where it is let go: one that is stopped in between is
                // let go where it is, which on most controls is a click.
                Act::Button { at, left: true, .. } => {
                    if read.contains(at) {
                        continue;
                    }
                    read.push(*at);
                    let Some(control) = self.control(*at) else {
                        continue;
                    };
                    // A menu is a window of its own: its Close item closes the window with the keyboard.
                    let of = (control.role != Some(ElementRole::MenuItem)).then_some(*at);
                    let by = Pressed {
                        keys: None,
                        selected: &|| match is_kept_out(&control) {
                            true => None,
                            false => under.selection(Some(*at)),
                        },
                    };
                    if let Some(asked) = judge.click(&control, by, || window(of), &mut focused) {
                        let about = judge.about_click(&control, &asked, &|| window(of));
                        return Some((asked, about));
                    }
                }
                Act::Button { left: false, .. } => {}
                Act::Key { name, held } => {
                    keys = true;
                    if judge.may_ask(name, *held).is_none() {
                        continue;
                    }
                    let Some(focus) = focused() else {
                        continue;
                    };
                    let selected = || match is_kept_out(&focus) {
                        true => None,
                        false => under.selection(None),
                    };
                    let chord = || rules.system.chord(*held, name);
                    let mut on = focus.clone();
                    let mut asked = judge.press(name, *held, &focus, || window(None), selected);
                    // Enter is a click on the window's default button, where nothing else takes it.
                    if asked.is_none()
                        && name == "enter"
                        && !keeps_enter(&focus)
                        && let Some(button) = by_enter.get_or_insert_with(|| under.default_button())
                    {
                        on = button.clone();
                        let by = Pressed {
                            keys: Some(&chord()),
                            selected: &|| None,
                        };
                        asked = judge.click(&on, by, || window(None), &mut focused);
                    }
                    if let Some(asked) = asked {
                        if is_kept_out(&focus) {
                            let text = say!("ask.press_withheld", keys = chord());
                            return Some((Question::of(text), None));
                        }
                        let about = judge.about_press(name, *held, &on, &asked, &|| window(None));
                        return Some((asked, Some(about)));
                    }
                }
                Act::Text(text) => {
                    let Some(focus) = focused() else {
                        continue;
                    };
                    let withheld = || (Question::of(say!("ask.type_withheld")), None);
                    let password = |key: &str| {
                        let asked = Question::of(Wording::new(key, [("app", focus.app.clone())]));
                        let about = judge.about_password(&focus, &asked);
                        Some(match is_kept_out(&focus) {
                            true => withheld(),
                            false => (asked, Some(about)),
                        })
                    };
                    if self.into_password || focus.role == Some(ElementRole::PasswordField) {
                        return password("ask.type_password");
                    }
                    if keys && passwords::listed((self.table)()) {
                        return password(&rules.system.says("ask.type_past_a_key"));
                    }
                    // A space in it presses a button as the key does. After a key it may be another's by then:
                    // that is judged when it comes to it ([`crate::later`]).
                    let alone = Mods::default();
                    if !keys
                        && text.contains(' ')
                        && let Some(asked) =
                            judge.press("space", alone, &focus, || window(None), || None)
                    {
                        let about =
                            judge.about_press("space", alone, &focus, &asked, &|| window(None));
                        return Some(match is_kept_out(&focus) {
                            true => withheld(),
                            false => (asked, Some(about)),
                        });
                    }
                }
            }
        }
        None
    }

    /// The control a click at `at` lands on. Where none can be read (the app did not answer in time, or
    /// the point is on a text deep inside its button), it is the one the list has there, unless another
    /// app's window is over it: a control that cannot be read again is no safer.
    fn control(&self, at: Point) -> Option<Control> {
        let read = self.under.control(at);
        let is_control =
            |control: &Control| control.role.is_some() || control.closes_window || control.is_menu;
        if read.as_ref().is_some_and(is_control) {
            return read;
        }
        let Some(table) = (self.table)() else {
            return read;
        };
        let listed = table
            .at(at)
            .filter(|listed| control_word(listed.role).is_some());
        let Some(listed) = listed else {
            return read;
        };
        let windows = self.under.windows(at);
        let top = (windows.iter()).find(|window| window.takes_clicks(Some(table.pid)));
        if top.is_some_and(|window| window.pid != table.pid) {
            return read;
        }
        let known = read.unwrap_or_else(|| Control {
            app: say!("ask.front_window"),
            ..Control::default()
        });
        Some(Control {
            role: Some(listed.role),
            name: listed.name.clone().unwrap_or_default(),
            ..known
        })
    }

    /// The same with the letter that goes out, where the question does not have it; `read` asks the app
    /// for a field's whole text.
    pub fn with_letter(
        &self,
        about: About,
        read: impl FnOnce(&ra_protocol::Element) -> Option<String>,
    ) -> About {
        if about.does != ra_protocol::Does::Send || about.sends.is_some() {
            return about;
        }
        let words = &self.rules.ask_first.words;
        let sends = (self.table)().and_then(|table| letter(table, words, read));
        About { sends, ..about }
    }
}
