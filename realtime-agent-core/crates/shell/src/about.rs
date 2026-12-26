//! A question before an action as facts ([`About`]), for the page that shows it in the user's
//! language and in the user's words: what would go out, and not which button is pressed.

use ra_protocol::{About, Does};

use crate::ask_first::{ControlName, Words};
use crate::elements::Table;
use crate::keyboard::KeyDoes;
use crate::plan::Mods;
use crate::risk::{Control, Judge, Question, Selected, WindowState};

/// What stands in the window that a close would take away.
type Window<'a> = &'a dyn Fn() -> WindowState;

/// What the names of controls say that they do, by what is lost if it was not wanted.
const GRAVEST_FIRST: [Does; 16] = [
    Does::Pay,
    Does::Buy,
    Does::Empty,
    Does::Delete,
    Does::Grant,
    Does::Send,
    Does::Publish,
    Does::Submit,
    Does::Share,
    Does::Discard,
    Does::Trash,
    Does::Press,
    Does::Change,
    Does::Quit,
    Does::Move,
    Does::Rename,
];

/// Whether the user was told of something else than would be done now: another recipient, other words,
/// other files, or a control of another name, which may have the price in it.
pub(crate) fn tells_of_another(told: &About, now: Option<&About>) -> bool {
    let differs =
        |of: fn(&About) -> &Option<String>| of(told).is_some() && now.map(of) != Some(of(told));
    let of_others = || now.map(|now| (&now.what, now.more)) != Some((&told.what, told.more));
    differs(|about| &about.to)
        || differs(|about| &about.sends)
        || differs(|about| &about.control)
        || !told.what.is_empty() && of_others()
}

impl Judge<'_, '_> {
    /// Of a question before a click on `on`; `None` when nothing is known of what it does.
    pub(crate) fn about_click(
        &self,
        on: &Control,
        asked: &Question,
        window: Window,
    ) -> Option<About> {
        let does = match &asked.names {
            Some(name) => self.does(name),
            None => on.closes_window.then_some(Does::CloseTabs)?,
        };
        Some(self.about(does, on, asked, window))
    }

    /// Of a question before `key` goes down with `held` while `focus` has the keyboard.
    pub(crate) fn about_press(
        &self,
        key: &str,
        held: Mods,
        focus: &Control,
        asked: &Question,
        window: Window,
    ) -> About {
        let does = match (self.may_ask(key, held), &asked.names) {
            (Some(KeyDoes::Enter | KeyDoes::Space), Some(name)) => self.does(name),
            (Some(KeyDoes::Enter), None)
                if self.is_terminal(focus) && !self.rules.system.is_shortcut(held) =>
            {
                Does::Run
            }
            (Some(KeyDoes::Enter | KeyDoes::Space | KeyDoes::SendsMail), _) => Does::Send,
            (Some(KeyDoes::Quits { .. } | KeyDoes::ClosesApp), _) => Does::Quit,
            (Some(KeyDoes::Closes { .. }), _) => Does::CloseTabs,
            (Some(KeyDoes::Pastes), _) => Does::Paste,
            (Some(KeyDoes::Trashes), _) => Does::Trash,
            (Some(KeyDoes::Deletes), _) => Does::Delete,
            (Some(KeyDoes::EmptiesTrash), _) => Does::Empty,
            (None, _) => Does::Press,
        };
        About {
            keys: Some(self.rules.system.chord(held, key)),
            ..self.about(does, focus, asked, window)
        }
    }

    /// Of a question before text goes into a password field, or may go into one.
    pub(crate) fn about_password(&self, focus: &Control, asked: &Question) -> About {
        self.about(Does::Password, focus, asked, &WindowState::default)
    }

    /// What a control of this name does, which the user is asked about: the gravest of what its words
    /// say, as "Move and Pay" is no move. A yes to all moves of a task is one to nothing more.
    fn does(&self, name: &str) -> Does {
        let words = &self.rules.ask_first.words;
        let read = ControlName::new(name);
        let says = |list: &[ControlName]| read.says(list, words).is_some();
        // The words of a list of which no kind is known.
        let of_no_kind = |list: &[ControlName]| -> Vec<ControlName> {
            let kinds = words.does.values().chain([&words.send]);
            let known: Vec<_> = kinds.flatten().collect();
            let unknown = list.iter().filter(|word| !known.contains(word));
            unknown.cloned().collect()
        };
        let (ask, change) = (of_no_kind(&words.ask), of_no_kind(&words.change));
        let kinds = words.does.iter().map(|(does, list)| (*does, says(list)));
        let others = [
            (Does::Send, says(&words.send)),
            (Does::Press, says(&ask)),
            (Does::Change, says(&change)),
            (Does::Quit, says(&words.quit)),
        ];
        let all = kinds.chain(others).filter(|(_, said)| *said);
        let gravest = all
            .map(|(does, _)| does)
            .min_by_key(|does| GRAVEST_FIRST.iter().position(|one| one == does));
        // What is left are a menu's items: Paste, and Close.
        let does = gravest.unwrap_or_else(|| match self.pastes(&read) {
            true => Does::Paste,
            false => Does::CloseTabs,
        });
        // In writing without spaces a word counts at the beginning alone: what follows may be another.
        let mut more = words.ask.iter().chain(&change);
        match does.harmless() && more.any(|word| read.holds(word)) {
            true => Does::Press,
            false => does,
        }
    }

    /// Whether a control of this name deletes what is selected.
    pub(crate) fn deletes(&self, name: &str) -> bool {
        matches!(self.does(name), Does::Delete | Does::Trash)
    }

    fn about(&self, does: Does, on: &Control, asked: &Question, window: Window) -> About {
        let words = &self.rules.ask_first.words;
        let name = Some(on.name.trim()).filter(|name| !name.is_empty());
        let deletes = asked.deletes.as_ref();
        let mut about = About {
            does,
            sends: asked.sends.clone(),
            to: match does {
                Does::Send => (self.table)().and_then(|table| recipient(table, words)),
                _ => None,
            },
            sent_before_s: None,
            control: name.map(String::from),
            role: name.and(on.role),
            keys: None,
            app: on.app.shown(),
            what: deletes.map_or(Vec::new(), |what| what.names.clone()),
            more: deletes.map(Selected::more).filter(|more| *more > 0),
            tabs: None,
            whole_task: false,
        };
        if does == Does::CloseTabs {
            let window = window();
            match window.unsaved {
                true => about.does = Does::CloseUnsaved,
                false => about.tabs = Some(window.tabs),
            }
        }
        about
    }
}

/// What the field for the recipient holds in the window in front, when there is one such field.
fn recipient(table: &Table, words: &Words) -> Option<String> {
    let is_for = |name: &str| {
        let name = ControlName::new(name);
        words.recipient.iter().any(|word| name.is_only(word))
    };
    let mut fields = (table.items.iter()).filter(|item| item.name.as_deref().is_some_and(is_for));
    let one = fields.next()?;
    let to = one.value.clone().filter(|to| !to.trim().is_empty())?;
    fields.next().is_none().then_some(to)
}
