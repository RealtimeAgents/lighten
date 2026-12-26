//! An app's own window that asks whether the user is sure, right after they said yes to the shell's
//! question about the very thing: that yes answers it, and they are not asked again.
//!
//! A yes is to what the user saw, so it reaches no further than this: the app's window came to the front
//! after the action they said yes to, the button does what they were asked about, and nothing else was
//! done meanwhile, by the agent or by them. It is over with the window, with a stop and with the task.
//! A window that tells of something else, or lets one choose between several things, is asked about as
//! any other is.

use ra_protocol::words::quoted;
use ra_protocol::{About, Confirm, Does, ElementRole, Frontmost};

use crate::Gate;
use crate::unagreed::{changes, is_return};

/// The user's yes to the shell's question before something is deleted or thrown away.
#[derive(Debug)]
pub(crate) struct Sure {
    /// The action they said yes to.
    action_id: String,
    about: Box<About>,
    /// The app and its window in front as they were asked.
    front: Frontmost,
    done: bool,
    /// The app's own window for it, once something was pressed there.
    window: Option<u32>,
    /// The last action that was done there with this yes.
    answers: Option<String>,
}

impl Sure {
    /// None when an app's question may be about something else: where the names of what is deleted are
    /// not known, and where the button itself was an app's question already, as "Don't Save" is. The next
    /// window may then ask the same of another document.
    pub(crate) fn of(action_id: &str, question: &Confirm, front: Frontmost) -> Option<Self> {
        let about = question.about.clone()?;
        let known = match about.does {
            Does::Delete | Does::Trash => !about.what.is_empty(),
            Does::Empty => true,
            Does::Discard => about.role == Some(ElementRole::MenuItem),
            _ => false,
        };
        known.then(|| Self {
            action_id: action_id.to_owned(),
            about,
            front,
            done: false,
            window: None,
            answers: None,
        })
    }

    /// Whether the text names something that the user was not told of. An app may leave the ending of a
    /// file's name out.
    fn names_another(&self, text: &str) -> bool {
        let is = |told: &String, name: &str| {
            (told.strip_prefix(name)).is_some_and(|end| end.is_empty() || end.starts_with('.'))
        };
        let what = &self.about.what;
        !what.is_empty() && quoted(text).any(|name| !what.iter().any(|told| is(told, name)))
    }
}

impl Gate {
    /// The app's window that came to the front after what the user said yes to, while it is there.
    fn its_window(&self) -> Option<u32> {
        let sure = self.sure.as_ref().filter(|sure| sure.done)?;
        let front = self.frames.back()?.frontmost.as_ref()?;
        let id = front.window.as_ref()?.id;
        let was = sure.front.window.as_ref().map(|window| window.id);
        let is_it = front.pid == sure.front.pid
            && was != Some(id)
            && sure.window.is_none_or(|window| window == id);
        is_it.then_some(id)
    }

    /// Whether the user's yes answers the shell's question before this action.
    pub(crate) fn is_sure(&self, action_id: &str) -> bool {
        let asks = (self.shell_asks.as_ref()).filter(|(held, _)| held == action_id);
        let about = asks.and_then(|(_, confirm)| confirm.about.as_ref());
        let (Some(sure), Some(about), Some(_)) = (&self.sure, about, self.its_window()) else {
            return false;
        };
        let is_button = |role: Option<ElementRole>| role == Some(ElementRole::Button);
        let frame = self.frames.back();
        let table = frame.and_then(|frame| frame.elements.as_ref());
        let others = (table.iter().flat_map(|table| &table.items))
            .filter(|item| is_button(Some(item.role)) && item.name.is_some())
            .filter(|item| item.name != about.control);
        let title =
            frame.and_then(|frame| frame.frontmost.as_ref()?.window.as_ref()?.title.as_ref());
        let texts = (table.iter().flat_map(|table| &table.items))
            .flat_map(|item| [&item.name, &item.within])
            .flatten();
        about.does == sure.about.does
            && is_button(about.role)
            && others.count() <= 1
            && !title
                .into_iter()
                .chain(texts)
                .any(|text| sure.names_another(text))
    }

    /// The action goes with that yes.
    pub(crate) fn answers_with_it(&mut self, action_id: &str) {
        let window = self.its_window();
        if let Some(sure) = &mut self.sure {
            (sure.window, sure.answers) = (window, Some(action_id.to_owned()));
        }
    }

    /// The executor is through with the action. The yes stands past what changes nothing, what it
    /// answered, and a Return in that window, which may press no button there.
    pub(crate) fn was_done(&mut self, action_id: &str, done: bool) {
        let window = self.its_window();
        let act = &self.known[action_id].act.action;
        let Some(sure) = &mut self.sure else {
            return;
        };
        if sure.action_id == action_id {
            // Held back again, or not carried out, it is asked about anew.
            sure.done = done;
        } else if changes(act) && sure.answers.as_deref() != Some(action_id) {
            match window.filter(|_| is_return(act)) {
                Some(window) => sure.window = Some(window),
                None => self.sure = None,
            }
        }
    }
}
