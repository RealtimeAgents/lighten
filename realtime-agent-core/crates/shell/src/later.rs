//! The keys of an action that come after something that may have moved the keyboard. The question
//! before the action was asked of what had it then: what such a key presses is judged when it comes to
//! it, and one that needs the user's yes is not pressed. A model that then writes it as a line of its
//! own has it asked about.

use std::time::{Duration, Instant};

use ra_protocol::ElementRole;

use crate::controls::read_back;
use crate::passwords::MOVES_WITHIN;
use crate::plan::{Key, Plan, Step};
use crate::poster::Ending;
use crate::risk::{Control, Under};

pub struct Later<'a> {
    under: &'a dyn Under,
    /// Whether the user has to say yes before this is pressed.
    asks: &'a dyn Fn(&Plan) -> bool,
    /// The action just before may have moved the keyboard, and the question may have been asked too early.
    is_fresh: bool,
    /// Something in the action is to be judged: without it nothing is read.
    can: bool,
    /// One round of a Return or a Space pressed several times, and which it is. It is judged before its
    /// first key goes down, so that it does not end with its Shift held. A Space is looked at only
    /// where it pressed a control as it began: elsewhere it is a game's or a text's, and stays as it is.
    round: Option<(&'static str, Plan)>,
    /// Something of the action was posted.
    has_begun: bool,
    /// What had the keyboard when it was looked at last.
    place: Option<Place>,
    /// The keys that `place` needs no yes for, or has it.
    judged: Vec<String>,
    /// The keys that did not move the keyboard from `place`, as a Tab that is written there.
    stay: Vec<String>,
    since: Since,
}

/// What has the keyboard, as its app describes it, and by its number where it has one.
struct Place {
    control: Option<Control>,
    number: Option<u64>,
}

impl Place {
    fn now(under: &dyn Under) -> Self {
        Self {
            control: under.focus(),
            number: under.keyboard(),
        }
    }

    fn has_it(&self, under: &dyn Under) -> bool {
        let keeps = self.number.and_then(|number| under.keeps_keyboard(number));
        keeps.unwrap_or_else(|| under.focus() == self.control)
    }

    fn role(&self) -> Option<ElementRole> {
        self.control.as_ref()?.role
    }
}

/// What came since the keyboard was looked at, here or for the question before the action.
#[derive(Clone, PartialEq)]
enum Since {
    Start,
    Nothing,
    /// Text, after which some fields hand the keyboard on: one for a code that is full.
    Text,
    /// A Tab, a Return or a round, by its key's name. An app says somewhat later that one moved the
    /// keyboard.
    Key(String, Instant),
}

/// The key that this step presses the control with the keyboard by: a space in a text is one.
pub fn pressing(step: &Step) -> Option<Key> {
    match step {
        Step::KeyDown(key) => matches!(key.name.as_str(), "enter" | "space").then(|| key.clone()),
        Step::Text(text) => text.contains(' ').then(|| Key {
            name: "space".into(),
            code: 0,
        }),
        _ => None,
    }
}

/// Whether the key may take the keyboard to another control.
pub fn may_move(step: &Step) -> bool {
    matches!(step, Step::KeyDown(key) if key.name == "tab" || key.name == "enter")
}

fn is_text(step: &Step) -> bool {
    matches!(step, Step::Text(_))
}

/// Whether a Space presses it. A picture or a page, as a game has it, is none, and in a field it is a
/// sign.
fn is_pressed(focus: Option<&Control>) -> bool {
    use ElementRole::{ComboBox, PasswordField, SearchField, TextArea, TextField};
    let role = focus.and_then(|focus| focus.role);
    role.is_some_and(|role| {
        !matches!(
            role,
            ComboBox | PasswordField | SearchField | TextArea | TextField
        )
    })
}

impl<'a> Later<'a> {
    /// Of a text that is typed while it is written: what comes of it is not known.
    pub fn written(under: &'a dyn Under, asks: &'a dyn Fn(&Plan) -> bool, is_fresh: bool) -> Self {
        let judged = match is_fresh {
            true => Vec::new(),
            false => vec!["enter".into()],
        };
        Self {
            under,
            asks,
            is_fresh,
            can: true,
            round: None,
            has_begun: false,
            place: None,
            judged,
            stay: Vec::new(),
            since: Since::Start,
        }
    }

    pub fn of(
        plan: &Plan,
        under: &'a dyn Under,
        asks: &'a dyn Fn(&Plan) -> bool,
        is_fresh: bool,
    ) -> Self {
        let presses = |name: &str| {
            let is = |step: &Step| matches!(step, Step::KeyDown(key) if key.name == name);
            plan.steps.iter().any(is)
        };
        let again = ["enter", "space"].into_iter().find(|name| presses(name));
        let round =
            (again.filter(|_| plan.rounds > 1)).map(|name| (name, Plan::from(plan.steps.clone())));
        let (mut has_key, mut has_text) = (false, false);
        let is_later = plan.steps.iter().any(|step| {
            let key = pressing(step);
            let enter = !is_text(step) && key.as_ref().is_some_and(|key| key.name == "enter");
            let judged = enter && has_text || has_key && key.is_some();
            has_key |= may_move(step);
            has_text |= is_text(step);
            judged
        });
        let is_round = match &round {
            Some(("space", _)) => is_pressed(under.focus().as_ref()),
            round => round.is_some(),
        };
        let mut later = Self::written(under, asks, is_fresh);
        later.can = is_round || round.is_none() && is_later;
        if let Some((name, _)) = round.as_ref().filter(|_| !is_fresh) {
            later.judged.push((*name).into());
        }
        later.round = round;
        later
    }

    /// Asked before each step: what ends the plan there, if anything.
    pub fn before(&mut self, step: &Step) -> Option<Ending> {
        if !self.can {
            return None;
        }
        let round = match &self.round {
            Some((_, round)) if Some(step) != round.steps.first() => return None,
            Some((name, round)) => Some(((*name).to_string(), round.clone())),
            None => None,
        };
        let begins_round = round.is_some();
        let key = |key: Key| (key.name.clone(), Plan::from(vec![Step::KeyDown(key)]));
        if let Some((name, press)) = round.or_else(|| pressing(step).map(key))
            && self.is_to_judge(&name)
        {
            self.looks();
            if !self.judged.contains(&name) {
                if (self.asks)(&press) {
                    let why = "stopped before a key that would press what needs the user's yes, for \
                               that has the keyboard now; all before it is done. Write that key as a \
                               line of its own, and the user is asked";
                    return Some(Ending::Failed(why.into()));
                }
                self.judged.push(name);
            }
        }
        if is_text(step) {
            if self.since == Since::Start && !self.is_fresh {
                self.place = Some(Place::now(self.under));
                self.since = Since::Text;
            }
            self.has_begun = true;
        } else if begins_round || may_move(step) {
            self.has_begun = true;
            if self.since != Since::Nothing {
                self.looks();
            }
            let name = match (&self.round, step) {
                (Some((name, _)), _) => (*name).to_string(),
                (None, Step::KeyDown(key)) => key.name.clone(),
                (None, _) => unreachable!("only a key moves the keyboard"),
            };
            self.since = Since::Key(name, Instant::now());
        }
        None
    }

    fn is_to_judge(&self, name: &str) -> bool {
        match self.since {
            Since::Start => self.is_fresh && self.has_begun && name == "enter",
            Since::Text => name == "enter",
            Since::Nothing => !self.judged.iter().any(|one| one == name),
            Since::Key(..) => true,
        }
    }

    /// Finds out what has the keyboard now, as far as its app says.
    fn looks(&mut self) {
        let since = std::mem::replace(&mut self.since, Since::Nothing);
        let Some(known) = &self.place else {
            self.place = Some(Place::now(self.under));
            return;
        };
        let under = self.under;
        let moved = match &since {
            Since::Start | Since::Nothing => {
                self.place = Some(Place::now(under));
                return;
            }
            Since::Text => !known.has_it(under),
            Since::Key(key, at) => {
                let is_area = known.role() == Some(ElementRole::TextArea);
                // A Return in a text of several lines mostly makes a line: that is not waited for. Nor is a
                // key pressed again where no control has the keyboard, as in a game.
                let waits = match (self.round.is_some(), key.as_str()) {
                    (true, _) => known.role().is_some(),
                    (false, "enter") => !is_area,
                    (false, _) => known.control.is_some(),
                };
                let left = match waits && !self.stay.contains(key) {
                    true => MOVES_WITHIN.saturating_sub(at.elapsed()),
                    false => Duration::ZERO,
                };
                let moved = read_back(left, || !known.has_it(under));
                // The next one may look the same; a text of several lines writes the Tab.
                let may_be_next = key == "tab" && known.number.is_none() && !is_area;
                if !moved {
                    self.stay.push(key.clone());
                }
                moved || may_be_next
            }
        };
        if moved {
            self.place = Some(Place::now(under));
            self.judged.clear();
            self.stay.clear();
        }
    }
}
