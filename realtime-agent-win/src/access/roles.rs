//! What UI Automation says of an object, and which of the core's roles that is.

use ra_protocol::{ElementRole, Rect, Surface};
use ra_shell::elements::{Kind, name, value};
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_LeafNode, HeadingLevel_None, IUIAutomationElement, ToggleState_Off,
    ToggleState_On, UIA_AriaPropertiesPropertyId, UIA_AriaRolePropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_CheckBoxControlTypeId, UIA_ClassNamePropertyId, UIA_ComboBoxControlTypeId,
    UIA_ControlTypePropertyId, UIA_CustomControlTypeId, UIA_DataGridControlTypeId,
    UIA_DataItemControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_GroupControlTypeId,
    UIA_HeaderItemControlTypeId, UIA_HeadingLevelPropertyId, UIA_HelpTextPropertyId,
    UIA_HyperlinkControlTypeId, UIA_ImageControlTypeId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsPasswordPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_ListControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
    UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID, UIA_PaneControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_RangeValueValuePropertyId, UIA_ScrollBarControlTypeId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SliderControlTypeId, UIA_SpinnerControlTypeId,
    UIA_SplitButtonControlTypeId, UIA_TabItemControlTypeId, UIA_TableControlTypeId,
    UIA_TextControlTypeId, UIA_TitleBarControlTypeId, UIA_ToggleToggleStatePropertyId,
    UIA_TreeControlTypeId, UIA_TreeItemControlTypeId, UIA_ValueIsReadOnlyPropertyId,
    UIA_ValueValuePropertyId, UIA_WindowControlTypeId,
};
use windows::core::BSTR;

use crate::displays;

/// What is read of an object, in one request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub kind: UIA_CONTROLTYPE_ID,
    /// The window it is, for one that has its own.
    pub window: u32,
    pub name: String,
    pub help: String,
    pub class: String,
    /// What a web page calls it, beside its kind.
    pub aria_role: String,
    pub aria: String,
    pub rect: Option<Rect>,
    pub enabled: bool,
    pub password: bool,
    pub is_heading: bool,
    pub can_toggle: bool,
    pub can_select: bool,
    pub can_expand: bool,
    pub has_text: bool,
    /// Whether its value can be changed; `None` for one without a value.
    pub writes: Option<bool>,
    pub toggled: i32,
    pub selected: bool,
    pub value: String,
    pub number: Option<f64>,
}

impl Facts {
    pub const PROPERTIES: [UIA_PROPERTY_ID; 22] = [
        UIA_ControlTypePropertyId,
        UIA_NativeWindowHandlePropertyId,
        UIA_NamePropertyId,
        UIA_HelpTextPropertyId,
        UIA_ClassNamePropertyId,
        UIA_AriaRolePropertyId,
        UIA_AriaPropertiesPropertyId,
        UIA_BoundingRectanglePropertyId,
        UIA_IsEnabledPropertyId,
        UIA_IsPasswordPropertyId,
        UIA_HeadingLevelPropertyId,
        UIA_IsTogglePatternAvailablePropertyId,
        UIA_IsSelectionItemPatternAvailablePropertyId,
        UIA_IsExpandCollapsePatternAvailablePropertyId,
        UIA_IsTextPatternAvailablePropertyId,
        UIA_IsValuePatternAvailablePropertyId,
        UIA_ValueIsReadOnlyPropertyId,
        UIA_ToggleToggleStatePropertyId,
        UIA_SelectionItemIsSelectedPropertyId,
        UIA_ExpandCollapseExpandCollapseStatePropertyId,
        UIA_ValueValuePropertyId,
        UIA_RangeValueValuePropertyId,
    ];

    /// Of an object that was asked for with [`Self::PROPERTIES`]; what it does not say stays as
    /// it is by default.
    pub fn of(one: &IUIAutomationElement) -> Self {
        // SAFETY: what is read here was fetched with the object: no program is asked again.
        let get = |id| unsafe { one.GetCachedPropertyValue(id) }.unwrap_or_default();
        let text = |id| {
            let text = BSTR::try_from(&get(id)).unwrap_or_default();
            String::from_utf16_lossy(&text)
        };
        let is = |id| bool::try_from(&get(id)).unwrap_or(false);
        let number = |id| i32::try_from(&get(id)).unwrap_or(0);
        let (rect, kind) = unsafe { (one.CachedBoundingRectangle(), one.CachedControlType()) };
        let rect = rect.ok().filter(|r| r.right > r.left && r.bottom > r.top);
        let kind = kind.unwrap_or_default();
        let has_value = is(UIA_IsValuePatternAvailablePropertyId);
        let expands = number(UIA_ExpandCollapseExpandCollapseStatePropertyId);
        Self {
            kind,
            window: number(UIA_NativeWindowHandlePropertyId) as u32,
            name: text(UIA_NamePropertyId),
            help: text(UIA_HelpTextPropertyId),
            class: text(UIA_ClassNamePropertyId),
            aria_role: text(UIA_AriaRolePropertyId),
            aria: text(UIA_AriaPropertiesPropertyId),
            rect: rect.map(|rect| displays::rect(&rect)),
            enabled: is(UIA_IsEnabledPropertyId),
            password: is(UIA_IsPasswordPropertyId),
            is_heading: number(UIA_HeadingLevelPropertyId) > HeadingLevel_None.0,
            can_toggle: is(UIA_IsTogglePatternAvailablePropertyId),
            can_select: is(UIA_IsSelectionItemPatternAvailablePropertyId),
            can_expand: is(UIA_IsExpandCollapsePatternAvailablePropertyId)
                && expands != ExpandCollapseState_LeafNode.0,
            has_text: is(UIA_IsTextPatternAvailablePropertyId),
            writes: has_value.then(|| !is(UIA_ValueIsReadOnlyPropertyId)),
            toggled: number(UIA_ToggleToggleStatePropertyId),
            selected: is(UIA_SelectionItemIsSelectedPropertyId),
            value: text(UIA_ValueValuePropertyId),
            number: f64::try_from(&get(UIA_RangeValueValuePropertyId)).ok(),
        }
    }

    pub fn is(&self, kinds: &[UIA_CONTROLTYPE_ID]) -> bool {
        kinds.contains(&self.kind)
    }

    /// What it is called: its name, else what it says of its use, where a field without a label
    /// has the words it shows while it is empty.
    pub fn called(&self) -> Option<String> {
        name(&self.name).or_else(|| name(&self.help))
    }

    pub fn telling(&self) -> Kind {
        match self.kind {
            _ if self.is_heading => Kind::Heading,
            UIA_TextControlTypeId => Kind::Text,
            _ => Kind::Other,
        }
    }

    /// The value the model reads. A password's is not even asked for by role.
    pub fn value(&self, role: ElementRole) -> Option<String> {
        use ElementRole as R;
        let on = |is: bool| Some(if is { "on" } else { "off" }.to_string());
        match role {
            R::Checkbox | R::Switch => match self.toggled {
                state if state == ToggleState_On.0 => on(true),
                state if state == ToggleState_Off.0 => on(false),
                _ => Some("mixed".into()),
            },
            R::RadioButton | R::Tab => on(self.selected),
            R::Slider => self.number.map(|number| number.to_string()),
            // By its value the core knows that text can be typed there: not into two arrows alone.
            R::Stepper => self
                .has_text
                .then(|| value(&self.value).unwrap_or_default()),
            R::TextField | R::SearchField | R::TextArea | R::ComboBox | R::PopUpButton => {
                value(&self.value)
            }
            _ => None,
        }
    }

    /// Its parts outside of it are not seen: it scrolls, or shows a page.
    pub fn cuts(&self) -> bool {
        self.is(&[
            UIA_DocumentControlTypeId,
            UIA_ListControlTypeId,
            UIA_TreeControlTypeId,
            UIA_DataGridControlTypeId,
            UIA_TableControlTypeId,
        ])
    }

    /// Nothing in it is worth a look: a text's own parts, the arrows of a scroll bar.
    pub fn is_leaf(&self, role: Option<ElementRole>) -> bool {
        use ElementRole as R;
        self.is(&[UIA_ScrollBarControlTypeId, UIA_SliderControlTypeId])
            || matches!(
                role,
                Some(R::TextField | R::SearchField | R::PasswordField | R::TextArea)
            )
    }
}

pub type Role = Option<ElementRole>;

/// The core's role of an object, if it is a control.
pub fn role(facts: &Facts) -> Role {
    use ElementRole as R;
    let writes = facts.writes != Some(false);
    let asked = |word: &str| facts.aria_role.split(' ').any(|role| role == word);
    if facts.password {
        return Some(R::PasswordField);
    }
    Some(match facts.kind {
        // A Windows app's own switch calls itself a button.
        _ if facts.can_toggle && (asked("switch") || facts.class == "ToggleSwitch") => R::Switch,
        UIA_ButtonControlTypeId if facts.can_expand => R::MenuButton,
        UIA_SplitButtonControlTypeId => R::MenuButton,
        UIA_ButtonControlTypeId | UIA_HeaderItemControlTypeId => R::Button,
        UIA_HyperlinkControlTypeId => R::Link,
        UIA_CheckBoxControlTypeId => R::Checkbox,
        UIA_RadioButtonControlTypeId => R::RadioButton,
        UIA_ComboBoxControlTypeId if facts.writes == Some(true) => R::ComboBox,
        UIA_ComboBoxControlTypeId => R::PopUpButton,
        UIA_EditControlTypeId if asked("searchbox") => R::SearchField,
        UIA_EditControlTypeId if facts.aria.contains("multiline=true") => R::TextArea,
        UIA_EditControlTypeId => R::TextField,
        // A page that is only read is a document too, and says that its value cannot be changed.
        UIA_DocumentControlTypeId if facts.has_text && writes => R::TextArea,
        UIA_TabItemControlTypeId => R::Tab,
        UIA_MenuItemControlTypeId => R::MenuItem,
        UIA_SliderControlTypeId => R::Slider,
        UIA_SpinnerControlTypeId => R::Stepper,
        // An item of a plain list in a page is a piece of text, which nothing chooses.
        UIA_ListItemControlTypeId | UIA_TreeItemControlTypeId | UIA_DataItemControlTypeId
            if facts.can_select || facts.can_expand =>
        {
            R::Row
        }
        _ => return None,
    })
}

/// A picture smaller than this on a side is an icon, not something to point into.
const SURFACE_SIDE: f64 = 100.0;

/// What a point with no control lies on, from the deepest object there, its window's place and
/// whether it is `bare`: it holds nothing the system knows of.
pub fn surface(facts: &Facts, window: Option<&Rect>, bare: bool) -> Option<Surface> {
    let size = facts.rect?;
    let fills = window.is_some_and(|window| size.w * size.h * 2.0 >= window.w * window.h);
    let is_picture = match facts.kind {
        UIA_ImageControlTypeId | UIA_DocumentControlTypeId => size.w.min(size.h) >= SURFACE_SIDE,
        UIA_DataItemControlTypeId => true,
        UIA_WindowControlTypeId => true,
        UIA_PaneControlTypeId | UIA_GroupControlTypeId | UIA_CustomControlTypeId => fills,
        _ => false,
    };
    Some(match bare && is_picture {
        true => Surface::Canvas,
        false => Surface::Content,
    })
}

/// Whether a window's child is a part of its frame, which says nothing of what it shows.
pub(super) fn is_frame(facts: &Facts) -> bool {
    facts.is(&[UIA_TitleBarControlTypeId, UIA_ScrollBarControlTypeId])
}
