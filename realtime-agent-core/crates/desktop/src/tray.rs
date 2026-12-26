//! The icon beside the clock and its menu.

use std::sync::Arc;

use ra_core::SwitchStands;
use ra_protocol::HotkeyName;
use ra_shell::combo::Binding;
use ra_shell::live::controller::Lack;
use ra_words::{Wording, say};
use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::system::System;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// What the user can do so that it works (`Repair`).
    Repair,
    Start,
    Stop,
    Live,
    /// Why Live cannot be turned on: the page of Settings that has to do with it.
    WhyNot,
    Persistent,
    /// The figure on the screen, hidden or brought back.
    Figure,
    History,
    Settings,
    /// Settings where the newer version is, that there is.
    Update,
    Quit,
}

/// In the menu's order, each with its group: between two groups is a line.
const CHOICES: [(Choice, u8); 11] = [
    (Choice::Repair, 0),
    (Choice::Start, 1),
    (Choice::Stop, 1),
    (Choice::Live, 2),
    (Choice::WhyNot, 2),
    (Choice::Persistent, 2),
    (Choice::Figure, 3),
    (Choice::History, 3),
    (Choice::Settings, 3),
    (Choice::Update, 4),
    (Choice::Quit, 4),
];

/// What makes it work again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repair {
    SignIn,
    SaveKey,
    /// Whatever it is, Settings says it.
    Look,
}

impl Repair {
    fn words(self) -> Wording {
        match self {
            Self::SignIn => say!("menu.sign_in"),
            Self::SaveKey => say!("menu.save_key"),
            Self::Look => say!("menu.see_why"),
        }
    }

    /// The page of Settings where it is done.
    pub fn page(self) -> &'static str {
        match self {
            Self::SignIn | Self::SaveKey => "models",
            Self::Look => "general",
        }
    }
}

/// From now on every choice goes to `tell`, and `near` hears when the mouse comes to the icon,
/// which is before the menu opens.
pub fn listen(
    tell: impl Fn(Choice) + Send + Sync + 'static,
    near: impl Fn() + Send + Sync + 'static,
) {
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Enter { .. } = event {
            near();
        }
    }));
    let handler = move |event: MenuEvent| {
        let number: Option<usize> = event.id().as_ref().parse().ok();
        if let Some((choice, _)) = number.and_then(|number| CHOICES.get(number)) {
            tell(*choice);
        }
    };
    MenuEvent::set_event_handler(Some(Arc::new(handler)));
}

/// What the menu shows of the app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stands {
    pub repair: Option<Repair>,
    /// A task is under way.
    pub at_work: bool,
    /// None before the session has said how things stand.
    pub persistent: Option<SwitchStands>,
    /// None without a session.
    pub live: Option<LiveStands>,
    /// Whether the figure is on the screen; none without a session.
    pub figure: Option<bool>,
    /// The newer version there is.
    pub update: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveStands {
    pub on: bool,
    /// Why it cannot be turned on now.
    pub lack: Option<Lack>,
}

/// A line of the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub choice: Choice,
    pub title: String,
    pub enabled: bool,
    /// Whether a switch is on; none for what is no switch.
    pub on: Option<bool>,
}

/// The menu's lines as things stand, with the hot keys that do the same: only what does something
/// now, so nothing of a session's without one.
pub fn lines<S: System>(stands: &Stands, keys: &[Binding]) -> Vec<Line> {
    let with_key = |words: Wording, name| {
        let key = keys.iter().find(|one| one.name == name);
        let key = key.map(|key| format!("{}{}", S::BEFORE_KEY, key.combo.shown()));
        words.shown() + &key.unwrap_or_default()
    };
    let switch = |name, about| say!("menu.with_about", name = name, about = about).shown();
    let live = stands.live.as_ref();
    let lack = live.filter(|live| !live.on);
    let lack = lack.and_then(|live| live.lack.as_ref());
    let line = |(choice, _): &(Choice, u8)| {
        // A switch that is on can always be turned off.
        let (title, enabled, on) = match choice {
            Choice::Repair => (stands.repair?.words().shown(), true, None),
            Choice::Start => {
                live?;
                (with_key(say!("menu.start"), HotkeyName::Start), true, None)
            }
            Choice::Stop => {
                let title = with_key(say!("menu.stop"), HotkeyName::Stop);
                (stands.at_work.then_some(title)?, true, None)
            }
            Choice::Live => {
                let title = switch(say!("switch.live"), say!("menu.live_about"));
                (title, lack.is_none(), Some(live?.on))
            }
            Choice::WhyNot => {
                // One "&" underlines the letter after it.
                let words = lack?.words.shown().replace('&', "&&");
                (format!("    {words}"), true, None)
            }
            Choice::Persistent => {
                live?;
                let stands = stands.persistent.as_ref();
                let on = stands.is_some_and(|stands| stands.on);
                let may = stands.is_some_and(|stands| on || stands.why_not.is_none());
                let title = switch(say!("switch.persistent"), say!("menu.persistent_about"));
                (title, may, Some(on))
            }
            Choice::Figure => {
                let title = say!("menu.show_avatar").shown();
                (title, true, Some(stands.figure?))
            }
            Choice::History => (say!("menu.history").shown(), true, None),
            Choice::Settings => (say!("menu.settings").shown(), true, None),
            Choice::Update => {
                let title = say!("menu.update", version = stands.update.as_ref()?);
                (title.shown(), true, None)
            }
            Choice::Quit => (say!("menu.quit_app").shown(), true, None),
        };
        Some(Line {
            choice: *choice,
            title,
            enabled,
            on,
        })
    };
    let of_live = |choice| matches!(choice, Choice::Live | Choice::WhyNot);
    let here = |(choice, _): &&(Choice, u8)| S::HAS_LIVE || !of_live(*choice);
    CHOICES.iter().filter(here).filter_map(line).collect()
}

fn menu(lines: &[Line]) -> Result<Menu, tray_icon::menu::Error> {
    let menu = Menu::new();
    let mut last = None;
    for line in lines {
        let number = CHOICES.iter().position(|(one, _)| *one == line.choice);
        let number = number.expect("every line is one of them");
        let group = CHOICES[number].1;
        if last.replace(group).is_some_and(|last| last != group) {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        let id = number.to_string();
        let (title, enabled) = (&line.title, line.enabled);
        let item: Box<dyn IsMenuItem> = match line.on {
            Some(on) => Box::new(CheckMenuItem::with_id(id, title, enabled, on, None)),
            None => Box::new(MenuItem::with_id(id, title, enabled, None)),
        };
        menu.append(&*item)?;
    }
    Ok(menu)
}

pub struct Tray {
    icon: TrayIcon,
    /// What its menu shows now: one that is open must not change without need.
    shown: Vec<Line>,
    /// For what opens it elsewhere than at the icon: the figure.
    menu: Menu,
}

const NAME: &str = "Lighten";

impl Tray {
    pub fn new<S: System>() -> Result<Self, Wording> {
        let said = |error: String| say!("start.no_icon", why = error);
        let icon = S::icon().map_err(said)?;
        let shown = lines::<S>(&Stands::default(), &[]);
        let menu = menu(&shown).map_err(|error| said(error.to_string()))?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(NAME)
            .with_menu(Box::new(menu.clone()))
            .build();
        let icon = icon.map_err(|error| said(error.to_string()))?;
        Ok(Self { icon, shown, menu })
    }

    pub fn session<S: System>(&mut self, stands: &Stands, keys: &[Binding]) {
        let lines = lines::<S>(stands, keys);
        if lines != self.shown
            && let Ok(menu) = menu(&lines)
        {
            self.icon.set_menu(Some(Box::new(menu.clone())));
            self.shown = lines;
            self.menu = menu;
        }
    }

    /// Opens the menu at the pointer.
    pub fn pops_up<S: System>(&self) {
        S::pops_up(&self.icon, &self.menu);
    }

    /// Live's state in words, under the pointer.
    pub fn live(&self, words: Option<&str>) {
        let live = words.map(|words| format!("\nLive: {words}"));
        // It fails only where the icon is gone.
        let _ = self
            .icon
            .set_tooltip(Some(format!("{NAME}{}", live.unwrap_or_default())));
    }
}
