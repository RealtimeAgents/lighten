//! The figure on the screen, the user's way in: what its page asks for and is told
//! (docs/code/bridge.md, "The avatar"). When it is there and where is the overlay's
//! ([`ra_shell::overlay`]).

use std::time::Duration;

use ra_protocol::app_files::AppFile;
use ra_protocol::{HotkeyName, KeyPhase, Rect};
use ra_shell::avatar;
use ra_shell::bridge::{self, Request};
use ra_shell::live::mark::{Mark, Note};
use ra_shell::overlay::{Happens, Room, Shown};
use ra_shell::talk::By;
use ra_words::Wording;
use serde_json::{Value, json};
use tao::dpi::PhysicalPosition;

use super::system::{self, PageWindow, System};
use super::web::Page;
use super::{App, Events};

impl<S: System> App<S> {
    /// The setup is done: the figure comes in beside its window, and stays there until that is closed
    /// and a session begins with its own. One that the user does not always want on the screen stays away.
    pub(super) fn greets(&mut self, events: &Events) -> Result<(), Wording> {
        let setup = self.windows.get(&Page::Setup);
        let Some(setup) = setup.filter(|_| S::HAS_FIGURE && self.overlay.is_none()) else {
            return Ok(());
        };
        let frame = setup.frame();
        let size = frame.outer_size();
        let Ok(corner) = frame.outer_position() else {
            return Ok(());
        };
        let window = Rect {
            x: corner.x.into(),
            y: corner.y.into(),
            w: size.width.into(),
            h: size.height.into(),
        };
        let middle = [window.x + window.w / 2.0, window.y + window.h / 2.0];
        let mut displays = S::displays().into_iter().map(|one| one.id);
        let there = displays.find_map(|id| {
            let place = S::place(id)?;
            place.whole.holds(middle).then_some((id, place))
        });
        let config = self.services.pages.folder.read_if_there();
        let mut overlay = self.new_overlay(&config, Some(window));
        let stands = overlay.tell(
            Happens::Display(there.map(|(_, place)| place)),
            self.now_us(),
        );
        let Some(goes) = stands.beside else {
            return Ok(());
        };
        frame.set_outer_position(PhysicalPosition::new(goes.x, goes.y));
        (self.display, self.place) = there.unzip();
        self.bubbles = avatar::bubbles(&config);
        self.overlay = Some(overlay);
        self.open(events, Page::Avatar, "")?;
        self.arrange(stands);
        self.send(Page::Avatar, "avatar.hello", json!({}));
        Ok(())
    }

    /// The figure is the bolt on every desktop but the Mac's.
    pub(super) fn tells_card_of_figure(&mut self) {
        if let Some(hidden) = self.figure_is_hidden() {
            let told = json!({"hidden": hidden, "bolt": true});
            self.send(Page::Card, "card.avatar", told);
        }
    }

    /// None without a session, and on a system without it.
    pub(super) fn figure_is_hidden(&self) -> Option<bool> {
        let stands = self.stands.as_ref().filter(|_| S::HAS_FIGURE);
        stands.map(|stands| stands.figure.shown == Shown::Never)
    }

    /// Whether Live's words and its state are the card's to show, and not the figure's.
    pub(super) fn card_shows_live(&self) -> bool {
        let stands = self.stands.as_ref();
        stands.is_none_or(|stands| stands.card.shows_live)
    }

    /// Hides it, or brings it back; kept in the configuration.
    pub(super) fn hides_figure(&mut self, hidden: bool) {
        self.tells(Happens::Hidden(hidden));
        let Some(stands) = &self.stands else { return };
        let shown = json!(stands.figure.shown);
        self.keep("avatar_shown", shown);
        self.tells_card_of_figure();
        // Live's state is on whichever of the two is there.
        self.shows_live_state();
        self.talk_sign();
        self.menu_stands();
    }

    /// Takes clicks where the pointer is or lets them through, tells the page of the pointer, and moves it
    /// while the user does. How soon it must look again.
    pub(super) fn figure_looks(&mut self) -> Option<Duration> {
        self.stands.as_ref()?.figure.looks_every_ms?;
        let system::Mouse { at, is_pressed, .. } = S::mouse();
        let now = self.now_us();
        let overlay = self.overlay.as_mut()?;
        let pointed = overlay.pointer(at, is_pressed);
        if pointed.moved || pointed.dropped {
            let stands = overlay.stands(now);
            if pointed.dropped {
                let put = serde_json::to_string(&stands.figure.put);
                let put = put.expect("it is two numbers");
                // One that is not kept is the corner at the next start.
                let _ = self.home.folder.write(AppFile::AvatarPlace, &put);
            }
            self.arrange(stands);
        }
        let passes = !pointed.takes_clicks;
        if self.figure_passes.replace(passes) != Some(passes)
            && let Some(web) = self.windows.get(&Page::Avatar)
        {
            web.pass_clicks(passes);
        }
        if let Some(([x, y], over)) = pointed.told {
            let told = json!({"x": x, "y": y, "over": over});
            self.send(Page::Avatar, "avatar.pointer", told);
        }
        let every = self.stands.as_ref()?.figure.looks_every_ms?;
        Some(Duration::from_millis(every.into()))
    }

    pub(super) fn figure_live(&mut self, mark: &Mark) {
        let told = json!({
            "state": mark.state,
            "reason": mark.reason.as_ref().map(Wording::shown),
            "hearing": mark.hearing,
            "muted": mark.muted,
            "cost_usd": mark.cost_usd,
        });
        self.send(Page::Avatar, "avatar.live", told);
    }

    /// What became of a command of Live's: the figure moves with it, and the card has its steps.
    pub(super) fn live_action(&mut self, note: &Note) {
        let told = json!({
            "line": note.line,
            "status": note.status,
            "reason": note.reason,
            "detail": note.detail.as_ref().map(Wording::shown),
        });
        self.send(Page::Avatar, "avatar.live.action", told);
    }

    // What its page asks for.

    pub(super) fn figure_asked(&mut self, events: &Events, request: &Request) -> bridge::Answer {
        // Beside the setup, where nothing runs yet: whoever presses on it wants to begin.
        let presses = ["avatar.open", "avatar.menu", "avatar.item", "avatar.talk"];
        if self.session.is_none() && presses.contains(&request.method.as_str()) {
            if request.params.get("down") != Some(&json!(false)) {
                self.send(Page::Setup, "setup.begin", json!({}));
            }
            return Ok(json!({}));
        }
        match request.method.as_str() {
            "avatar.ready" => {
                let key = |name| {
                    let one = self.bindings.iter().find(|one| one.name == name);
                    one.map(|one| one.combo.shown())
                };
                let keys = json!({
                    "start": key(HotkeyName::Start),
                    "talk": key(HotkeyName::Talk),
                    "stop": key(HotkeyName::Stop),
                });
                let stands = self.stands.as_ref();
                let stands = stands.ok_or_else(|| bridge::Refused::unknown(&request.method))?;
                return Ok(avatar::ready(&stands.figure.page, &self.bubbles, keys));
            }
            "avatar.open" => self.pressed(HotkeyName::Start, KeyPhase::Down),
            "avatar.menu" => self.pops_menu_up(),
            "avatar.talk" => {
                let by = match request.text("on") {
                    Some("her") => By::Figure,
                    _ => By::Bubble,
                };
                let phase = match request.params.get("down") == Some(&Value::Bool(true)) {
                    true => KeyPhase::Down,
                    false => KeyPhase::Up,
                };
                self.talk(by, phase);
            }
            "avatar.drag" => self.tells(Happens::Dragged(S::mouse().at)),
            "avatar.balloon" => {
                let room = serde_json::from_value::<Room>(json!(request.params));
                let room = room.map_err(|why| bridge::Refused::invalid(why.to_string()))?;
                self.tells(Happens::Room(room));
                let side = self.stands.as_ref().map(|stands| stands.figure.side);
                return Ok(json!({"side": side}));
            }
            "avatar.item" => self.figure_item(events, request),
            other => return Err(bridge::Refused::unknown(other)),
        }
        Ok(json!({}))
    }

    /// A click on a bubble of its menu.
    fn figure_item(&mut self, events: &Events, request: &Request) {
        match request.text("name").unwrap_or_default() {
            "type" => self.pressed(HotkeyName::Start, KeyPhase::Down),
            "menu" => self.pops_menu_up(),
            "stop" => self.stop(),
            "settings" => self.settings(events, "general"),
            "history" => self.settings(events, "history"),
            "card" => {
                self.tells(Happens::Reopened);
                // On its idle line the page put the result away itself.
                self.send(Page::Card, "card.reopen", json!({}));
            }
            "live" => {
                if let Some(running) = &mut self.session {
                    running.live.toggle();
                }
            }
            "persistent" => self.switch_persistent(),
            "task" => {
                let mut items = self.bubbles.iter();
                // As if the user had typed it: only what the configuration has as a bubble.
                if let (Some(text), Some(running)) = (request.text("task"), &self.session)
                    && items.any(|item| item["task"] == text)
                {
                    running.session.says(text);
                }
            }
            _ => {}
        }
    }

    /// The menu of the icon beside the clock, at the pointer.
    fn pops_menu_up(&mut self) {
        self.look();
        self.menu_stands();
        if let Some(tray) = &self.tray {
            tray.pops_up::<S>();
        }
    }
}
