//! What AT-SPI says of an object, and which of the core's roles that is.

use atspi::{Role as Kind_, State, StateSet};
use ra_protocol::{ElementRole, Rect, Surface};
use ra_shell::elements::{Kind, name, value};

/// What is read of an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    /// None for a kind that the library does not know yet.
    pub kind: Option<Kind_>,
    pub states: StateSet,
    pub name: String,
    pub help: String,
    /// The words an empty field shows, or those of the label beside it.
    pub hint: String,
    /// On the screen.
    pub rect: Option<Rect>,
    /// The text or the chosen item in it, where it is a field or a list that drops down.
    pub text: String,
    pub number: Option<f64>,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            kind: None,
            states: StateSet::empty(),
            name: String::new(),
            help: String::new(),
            hint: String::new(),
            rect: None,
            text: String::new(),
            number: None,
        }
    }
}

impl Facts {
    pub fn is(&self, kinds: &[Kind_]) -> bool {
        self.kind.is_some_and(|kind| kinds.contains(&kind))
    }

    pub fn has(&self, state: State) -> bool {
        self.states.contains(state)
    }

    pub fn password(&self) -> bool {
        self.is(&[Kind_::PasswordText])
    }

    pub fn called(&self) -> Option<String> {
        name(&self.name)
            .or_else(|| name(&self.hint))
            .or_else(|| name(&self.help))
    }

    pub fn telling(&self) -> Kind {
        match self.kind {
            Some(Kind_::Heading) => Kind::Heading,
            Some(Kind_::Label | Kind_::Static | Kind_::Paragraph | Kind_::Text)
                if role(self).is_none() =>
            {
                Kind::Text
            }
            _ => Kind::Other,
        }
    }

    /// The value the model reads. A password's is never asked for.
    pub fn value(&self, role: ElementRole) -> Option<String> {
        use ElementRole as R;
        let on = |is: bool| Some(if is { "on" } else { "off" }.to_string());
        match role {
            R::Checkbox | R::Switch if self.has(State::Indeterminate) => Some("mixed".into()),
            R::Checkbox | R::Switch => on(self.has(State::Checked) || self.has(State::Pressed)),
            R::RadioButton | R::Tab => on(self.has(State::Checked) || self.has(State::Selected)),
            R::Slider => self.number.map(|number| number.to_string()),
            R::Stepper => Some(value(&self.text).unwrap_or_default()),
            R::TextField | R::SearchField | R::TextArea | R::ComboBox | R::PopUpButton => {
                value(&self.text)
            }
            _ => None,
        }
    }

    /// Its parts outside of it are not seen: it scrolls, or shows a page.
    pub fn cuts(&self) -> bool {
        self.is(&[
            Kind_::ScrollPane,
            Kind_::Viewport,
            Kind_::DocumentWeb,
            Kind_::DocumentFrame,
            Kind_::List,
            Kind_::ListBox,
            Kind_::Tree,
            Kind_::Table,
            Kind_::TreeTable,
        ])
    }

    /// Nothing in it is worth a look: a text's own parts, the arrows of a scroll bar.
    pub fn is_leaf(&self, role: Role) -> bool {
        use ElementRole as R;
        self.is(&[Kind_::ScrollBar, Kind_::Slider, Kind_::Separator])
            || matches!(
                role,
                Some(R::TextField | R::SearchField | R::PasswordField | R::TextArea | R::Stepper)
            )
    }
}

pub type Role = Option<ElementRole>;

/// The core's role of an object, if it is a control.
pub fn role(facts: &Facts) -> Role {
    use ElementRole as R;
    let chosen = || facts.has(State::Selectable) || facts.has(State::Selected);
    let written = || facts.has(State::Editable) || facts.has(State::Focusable);
    Some(match facts.kind? {
        Kind_::PasswordText => R::PasswordField,
        Kind_::Button | Kind_::ToggleButton
            if facts.has(State::HasPopup) || facts.has(State::Expandable) =>
        {
            R::MenuButton
        }
        Kind_::PushButtonMenu => R::MenuButton,
        Kind_::Button | Kind_::ToggleButton | Kind_::ColumnHeader | Kind_::TableColumnHeader => {
            R::Button
        }
        Kind_::Link => R::Link,
        Kind_::CheckBox => R::Checkbox,
        Kind_::RadioButton => R::RadioButton,
        Kind_::ComboBox if facts.has(State::Editable) => R::ComboBox,
        Kind_::ComboBox => R::PopUpButton,
        Kind_::Entry | Kind_::Text | Kind_::DocumentText
            if facts.has(State::MultiLine) && written() =>
        {
            R::TextArea
        }
        Kind_::Entry | Kind_::Autocomplete | Kind_::Editbar => R::TextField,
        Kind_::Text if facts.has(State::Editable) => R::TextField,
        Kind_::Terminal => R::TextArea,
        Kind_::PageTab => R::Tab,
        Kind_::Menu
        | Kind_::MenuItem
        | Kind_::CheckMenuItem
        | Kind_::RadioMenuItem
        | Kind_::TearoffMenuItem => R::MenuItem,
        Kind_::Slider => R::Slider,
        Kind_::SpinButton => R::Stepper,
        // An item of a plain list in a page is a piece of text, which nothing chooses.
        Kind_::ListItem | Kind_::TreeItem | Kind_::TableRow | Kind_::TableCell | Kind_::Icon
            if chosen() =>
        {
            R::Row
        }
        _ => return None,
    })
}

/// A picture smaller than this on a side is an icon, not something to point into.
const SURFACE_SIDE: f64 = 100.0;

/// What a point with no control lies on, from the deepest object there, its window's place and
/// whether it is `bare`: it holds nothing the program tells of.
pub fn surface(facts: &Facts, window: Option<&Rect>, bare: bool) -> Option<Surface> {
    let size = facts.rect?;
    let fills = window.is_some_and(|window| size.w * size.h * 2.0 >= window.w * window.h);
    let is_picture = match facts.kind? {
        Kind_::Image | Kind_::Canvas | Kind_::DocumentWeb | Kind_::DocumentFrame => {
            size.w.min(size.h) >= SURFACE_SIDE
        }
        Kind_::Frame | Kind_::Window | Kind_::Dialog => true,
        Kind_::DrawingArea | Kind_::Panel | Kind_::Filler | Kind_::Section | Kind_::Unknown => {
            fills
        }
        _ => false,
    };
    Some(match bare && is_picture {
        true => Surface::Canvas,
        false => Surface::Content,
    })
}
