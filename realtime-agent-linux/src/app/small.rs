//! The small windows on the card that are the toolkit's own: its two buttons, which take clicks while
//! the card lets them through, and the task's text field, where every input method works as it does
//! in other programs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk;
use gtk::glib::{self, Propagation};
use gtk::prelude::*;
use ra_desktop::system::{Did, SmallWindows};
use ra_protocol::Rect;
use ra_shell::overlay::Buttons;
use ra_words::say;

use super::system;
use crate::open;
use crate::x11::desktop::Window;

/// The server hands the key that ends the text to this window and to what watches the user's input
/// ([`crate::x11::person`]) at once. The task begins when both have it: a key that came to the second
/// after that would be the user taking over.
const AFTER_ENTER: Duration = Duration::from_millis(80);

const STYLE: &str = "
    window { background: transparent; }
    button { background: #d43a2f; color: #fff; border: none; border-radius: 8px; padding: 0;
             min-height: 0; font-weight: 500; text-shadow: none; box-shadow: none; }
    button.arrow { background: #48484a; }
    button.clear { background: transparent; }
    entry { background: #fff; color: #1c1c1e; caret-color: #1c1c1e; border: 1px solid #c8c8cc;
            border-radius: 12px; padding: 0 12px; font-size: 14px; box-shadow: none; }
    label { color: #8a8a8e; font-size: 14px; }
";

/// Where the text begins in the field, with its border and the caret.
const HINT_AT: i32 = 15;

pub struct Small {
    stop: gtk::Window,
    button: gtk::Button,
    /// Over the arrow that the page draws, and clear: it is there for the clicks.
    arrow: gtk::Window,
    field: gtk::Window,
    edit: gtk::Entry,
    /// What goes in the field, while it is empty: the toolkit's own such words are gone as soon as an entry
    /// has the keyboard, which this one always has.
    hint: gtk::Label,
    open: Rc<Cell<bool>>,
}

/// A window without a frame that no taskbar lists.
fn window(kind: gtk::WindowType) -> gtk::Window {
    let window = gtk::Window::new(kind);
    window.set_title("Lighten");
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_skip_taskbar_hint(true);
    window.set_skip_pager_hint(true);
    window.set_keep_above(true);
    window.set_app_paintable(true);
    // Its corners are round where something draws the windows together.
    let screen = GtkWindowExt::screen(&window);
    if let Some(visual) = screen.and_then(|screen| screen.rgba_visual()) {
        window.set_visual(Some(&visual));
    }
    window
}

fn styled(widget: &impl IsA<gtk::Widget>) {
    let style = gtk::CssProvider::new();
    if style.load_from_data(STYLE.as_bytes()).is_ok() {
        let above = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        widget.style_context().add_provider(&style, above);
    }
}

/// In the toolkit's own lengths, which the display's scale makes larger.
fn place(window: &gtk::Window, rect: &Rect) {
    let scale = f64::from(window.scale_factor());
    let [x, y, w, h] = [rect.x, rect.y, rect.w, rect.h].map(|side| (side / scale).round() as i32);
    window.set_size_request(w, h);
    window.resize(w, h);
    window.move_(x, y);
}

impl SmallWindows for Small {
    fn new(told: impl Fn(Did) + 'static) -> Option<Self> {
        let told = Rc::new(told);
        // A menu's kind of window: no window manager moves it or gives it the keyboard.
        let stop = window(gtk::WindowType::Popup);
        let button = gtk::Button::new();
        stop.add(&button);
        let arrow = window(gtk::WindowType::Popup);
        let steps = gtk::Button::new();
        steps.style_context().add_class("arrow");
        // Where nothing draws the windows together none is clear: it hides the page's arrow, and has its own.
        match GtkWindowExt::screen(&arrow).is_some_and(|screen| screen.is_composited()) {
            true => steps.style_context().add_class("clear"),
            false => steps.set_label("↕"),
        }
        arrow.add(&steps);
        let field = window(gtk::WindowType::Toplevel);
        let edit = gtk::Entry::new();
        let hint = gtk::Label::new(None);
        hint.set_halign(gtk::Align::Start);
        hint.set_margin_start(HINT_AT);
        hint.set_margin_end(HINT_AT);
        hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let both = gtk::Overlay::new();
        both.add(&edit);
        both.add_overlay(&hint);
        both.set_overlay_pass_through(&hint, true);
        field.add(&both);
        for widget in [
            stop.upcast_ref::<gtk::Widget>(),
            button.upcast_ref(),
            arrow.upcast_ref(),
            steps.upcast_ref(),
            field.upcast_ref(),
        ] {
            styled(widget);
        }
        styled(&edit);
        styled(&hint);
        let words = hint.clone();
        edit.connect_changed(move |edit| words.set_visible(edit.text_length() == 0));
        // A word that an input method is still at is not in the text yet.
        let words = hint.clone();
        edit.connect_preedit_changed(move |edit, word| {
            words.set_visible(edit.text_length() == 0 && word.is_empty());
        });
        let tells = told.clone();
        button.connect_clicked(move |_| tells(Did::Stop));
        let tells = told.clone();
        steps.connect_clicked(move |_| tells(Did::Arrow));
        let tells = told.clone();
        edit.connect_activate(move |edit| {
            let text = edit.text();
            let text = text.trim();
            let did = Did::Typed((!text.is_empty()).then(|| text.to_string()));
            let tells = tells.clone();
            glib::timeout_add_local_once(AFTER_ENTER, move || tells(did));
        });
        let tells = told.clone();
        field.connect_key_press_event(move |_, key| {
            if key.keyval() != gdk::keys::constants::Escape {
                return Propagation::Proceed;
            }
            tells(Did::Typed(None));
            Propagation::Stop
        });
        // A click elsewhere closes it. Hidden, it loses the keyboard too, which means nothing.
        let open = Rc::new(Cell::new(false));
        let is_open = open.clone();
        field.connect_focus_out_event(move |_, _| {
            if is_open.get() {
                told(Did::Typed(None));
            }
            Propagation::Proceed
        });
        let small = Self {
            stop,
            button,
            arrow,
            field,
            edit,
            hint,
            open,
        };
        small.speaks();
        Some(small)
    }

    fn speaks(&self) {
        self.button.set_label(&say!("menu.stop").shown());
        self.hint.set_text(&say!("field.empty").shown());
    }

    fn buttons(&mut self, at: &Buttons, _: f64) {
        for (window, rect) in [(&self.stop, &at.stop), (&self.arrow, &at.arrow)] {
            match rect {
                Some(rect) => {
                    place(window, rect);
                    window.show_all();
                }
                None => window.hide(),
            }
        }
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn open(&mut self, rect: &Rect, _: f64, answers: bool) {
        place(&self.field, rect);
        if self.open.replace(true) {
            return;
        }
        let words = match answers {
            true => say!("field.answer"),
            false => say!("field.empty"),
        };
        self.hint.set_text(&words.shown());
        self.edit.set_text("");
        self.field.show_all();
        place(&self.field, rect);
        self.edit.grab_focus();
        self.field.present();
        // The window manager may not give the keyboard to a window that only shows itself.
        if let Some(number) = system::number(&self.field) {
            std::thread::spawn(move || open::raise(Window(number)));
        }
    }

    fn close(&mut self) {
        // First: hidden, it loses the keyboard, which would close it once more.
        self.open.set(false);
        self.field.hide();
    }
}

impl Drop for Small {
    fn drop(&mut self) {
        self.open.set(false);
        for window in [&self.stop, &self.arrow, &self.field] {
            // SAFETY: nothing of any is used after this.
            unsafe { window.destroy() };
        }
    }
}
