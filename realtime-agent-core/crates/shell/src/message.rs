//! What a Return is about to send: whether what has the keyboard is a page's field for writing a
//! message, and the text that was written into it.

use icu_properties::CodePointSetData;
use icu_properties::props::DefaultIgnorableCodePoint;
use ra_protocol::{Element, ElementRole};
use ra_words::{Wording, say};
use unicode_segmentation::UnicodeSegmentation;

use crate::ask_first::{ControlName, Words};
use crate::controls::{READ_BACK, read_back};
use crate::elements::Table;
use crate::plan::Act;
use crate::risk::{Control, Under};

/// A question quotes this much of a message.
const QUOTED: usize = 120;

/// Whether `focus` is a page's field for writing a message, where Return sends it. That is told by
/// what it is called: a browser says nothing else of what Return does in a field. One without a
/// name is not known, nor is one called "Message" and no more in a window whose controls are not.
pub fn is_field<'a>(
    focus: &Control,
    table: impl FnOnce() -> Option<&'a Table>,
    words: &Words,
) -> bool {
    use ElementRole::{ComboBox, PasswordField, TextArea, TextField};
    if !matches!(focus.role, Some(TextArea | TextField | ComboBox)) {
        return false;
    }
    let called = match (focus.name.as_str(), &focus.placeholder) {
        ("", Some(shown)) => shown,
        (name, _) => name,
    };
    let name = ControlName::new(called);
    if words.not_message.iter().any(|other| name.starts(other)) {
        return false;
    }
    if words.message.iter().any(|message| name.starts(message)) {
        return true;
    }
    if !words.message_alone.iter().any(|alone| name.is_only(alone)) {
        return false;
    }
    let to_fill_in = |item: &&Element| {
        let name = item.name.as_deref().unwrap_or_default();
        let read = ControlName::new(name);
        matches!(item.role, TextArea | TextField | ComboBox | PasswordField)
            && name != called
            && !words.search.iter().any(|search| read.mentions(search))
    };
    table().is_some_and(|table| !table.items.iter().any(|item| to_fill_in(&item)))
}

/// What was typed since the keyboard came to the field it is in, as far as actions typed it: the
/// user, or a key that changes what is there, may have made something else of it ([`Draft::is_all`]).
#[derive(Debug, Clone, Default)]
pub struct Draft(String);

impl Draft {
    /// These were carried out.
    pub fn did(&mut self, acts: &[Act]) {
        for act in acts {
            match act {
                Act::Text(text) => self.0 += text,
                Act::Key { name, .. } if name == "shift" => {}
                Act::Key { name, held } if name == "enter" && held.shift => self.0.push('\n'),
                // It sends the text, takes the keyboard elsewhere or changes what is there.
                Act::Key { .. } | Act::Button { down: true, .. } => self.0.clear(),
                Act::Button { down: false, .. } => {}
            }
        }
    }

    /// What these send, up to their last Return, or what is there when they have none of their own;
    /// `None` when nothing was typed.
    pub fn sent_by(&self, acts: &[Act]) -> Option<String> {
        let mut all = self.0.clone();
        let mut sent = None;
        for act in acts {
            match act {
                Act::Text(text) => all += text,
                Act::Key { name, .. } if name == "enter" => {
                    sent = Some(all.clone());
                    all.push('\n');
                }
                Act::Key { .. } | Act::Button { .. } => {}
            }
        }
        Some(sent.unwrap_or(all).trim().to_string()).filter(|text| !text.is_empty())
    }

    /// Whether what a field holds is what was typed and nothing else, but for blanks and signs that
    /// nobody sees, of which a page's editor puts in its own.
    fn is_all(&self, field: &str) -> bool {
        let unseen = CodePointSetData::new::<DefaultIgnorableCodePoint>();
        let seen = |c: &char| !c.is_whitespace() && !unseen.contains(*c);
        field.chars().filter(seen).eq(self.0.chars().filter(seen))
    }

    /// The message that these send, for a question before them, which must not quote what is not sent:
    /// `None` unless the field with the keyboard holds what was typed and nothing else. The user may
    /// have written in it, a key may have changed it, or it may be another field by now. An app says
    /// somewhat late what was typed.
    pub fn sent_for_certain(&self, acts: &[Act], under: &dyn Under) -> Option<String> {
        let sent = self.sent_by(acts)?;
        let mut is_all = false;
        read_back(READ_BACK, || {
            // An app that does not say what the field holds is not asked again.
            let written = under.written();
            is_all = written.as_ref().is_some_and(|text| self.is_all(text));
            is_all || written.is_none()
        });
        is_all.then_some(sent)
    }
}

/// The end of a question before a message goes out.
pub fn it_may_send(text: Option<&str>) -> Wording {
    let Some(text) = text else {
        return say!("does.may_send");
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ");
    let shown: String = line.graphemes(true).take(QUOTED).collect();
    let cut = if shown.len() < line.len() { "…" } else { "" };
    say!("does.may_send_text", text = format!("{shown}{cut}"))
}

/// What is sent, where it is not known from what was typed here: the text of the window's one field for
/// a mail, which may have been written before the task. The list has a short text only: `read` asks the
/// app for the whole of a longer one.
pub fn letter(
    table: &Table,
    words: &Words,
    read: impl FnOnce(&Element) -> Option<String>,
) -> Option<String> {
    let is_letter = |item: &&Element| {
        let name = ControlName::new(item.name.as_deref().unwrap_or_default());
        matches!(item.role, ElementRole::TextArea | ElementRole::TextField)
            && words.letter.iter().any(|word| name.starts(word))
    };
    let mut fields = table.items.iter().filter(is_letter);
    let (field, None) = (fields.next()?, fields.next()) else {
        return None;
    };
    let text = field.value.clone().or_else(|| read(field))?;
    Some(text.trim().to_string()).filter(|text| !text.is_empty())
}
