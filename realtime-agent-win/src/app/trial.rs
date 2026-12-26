//! The self-tests of the app's own parts (`ra-desktop --self-test …`): its windows, its hot
//! keys and the microphone. They need no configuration and call no model.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ra_desktop::keys::{self, HotKeys};
use ra_desktop::microphone;
use ra_desktop::system::{Did, PageWindow, SmallWindows};
use ra_desktop::web::{self, Page};
use ra_protocol::{Display, HotkeyName, KeyPhase, Rect};
use ra_shell::bridge::{self, Request};
use ra_shell::change::Picture;
use ra_shell::combo::{Binding, hotkeys};
use ra_shell::cursor;
use ra_shell::overlay::{Happens, Overlay, Setup};
use serde_json::{Value, json};
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};
use wry::WebContext;

use super::glow::Glow;
use super::small::Small;
use super::web::Web;
use crate::desktop::{self, Window};
use crate::here::Windows;
use crate::{capture, displays, settings};

/// How long the windows stand on each display.
const STAND: Duration = Duration::from_secs(4);
/// How long the pages have to be there.
const LOAD: Duration = Duration::from_secs(20);

fn steps(at: [f64; 2]) -> [Value; 2] {
    let step = |more: Value| {
        let mut step = json!({"task": 1, "core_ms": 0, "phase": "running"});
        let fields = step.as_object_mut().expect("it is one");
        fields.extend(more.as_object().cloned().unwrap_or_default());
        step
    };
    [
        step(json!({"step": "start", "text": "Self-test: nothing is done"})),
        step(json!({
            "step": "action", "action_id": "a1", "reply_id": "r1", "agent": "main", "line": "click",
            "description": "the blue cursor beside the real one", "kind": "click", "points": [at],
        })),
    ]
}

/// The part of a display's picture under `rect`.
fn part(display: &Display, rect: &Rect) -> Result<Vec<u8>, String> {
    let mut screen = capture::open(display.id)?;
    let end = Instant::now() + Duration::from_secs(2);
    let shot = loop {
        if let Some(shot) = screen.next(Duration::from_millis(100))? {
            break shot;
        }
        if Instant::now() > end {
            return Err("no picture of the display came".into());
        }
    };
    let Picture { size, bgrx } = &shot.picture;
    let left = (rect.x - display.origin[0]) as usize * 4;
    let top = (rect.y - display.origin[1]) as usize;
    let rows = bgrx.chunks_exact(size[0] as usize * 4).skip(top);
    let rows = rows.take(rect.h as usize);
    Ok(rows
        .flat_map(|row| row[left..left + rect.w as usize * 4].iter().copied())
        .collect())
}

/// How much of two pictures of the same place is not the same.
fn differs(before: &[u8], after: &[u8]) -> f64 {
    let pixels = before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0);
    let other = pixels.filter(|(a, b)| a[..3] != b[..3]).count();
    other as f64 / (before.len() / 4) as f64
}

enum Told {
    Page(Page, String),
}

/// `windows`: the card with its Stop button, the blue cursor over the whole display and the small
/// light, one display after the other, then the text field.
pub fn windows() -> Result<String, String> {
    let pages = web::folder()?;
    let mut events = EventLoopBuilder::<Told>::with_user_event().build();
    let mut context = WebContext::new(Some(settings::local_folder()?.join("WebView2")));
    let mut open = |page: Page| {
        let send = events.create_proxy();
        let hear = move |text| {
            let _ = send.send_event(Told::Page(page, text));
        };
        Web::open(page, "", &events, &mut context, &pages, hear)
    };
    let front = Window::front();
    let begun = Instant::now();
    let webs = [open(Page::Card)?, open(Page::Cursor)?];
    let mut small = Small::new(|_: Did| {}).ok_or("the small windows on the card were not made")?;
    let glow = Glow::show();
    let (mut ready, mut loaded) = (0, None);
    let send = |web: &Web, name: &str, data: Value| {
        web.run(&bridge::receive(&bridge::event(name, data)));
    };
    let mut wait = |time: Duration, done: &mut dyn FnMut(Told) -> bool| {
        let end = Instant::now() + time;
        events.run_return(|event, _, flow| {
            *flow = ControlFlow::WaitUntil((Instant::now() + Duration::from_millis(20)).min(end));
            let over = match event {
                Event::UserEvent(told) => done(told),
                _ => false,
            };
            if over || Instant::now() >= end {
                *flow = ControlFlow::Exit;
            }
        });
    };
    wait(LOAD, &mut |Told::Page(page, text)| {
        let Some(request) = Request::read(&text) else {
            return false;
        };
        let answer = match request.method.as_str() {
            "card.ready" => json!({
                "view_key": null, "expanded": true, "idle": true, "start_key": null,
            }),
            _ => json!({}),
        };
        let web = &webs[usize::from(page == Page::Cursor)];
        web.run(&bridge::receive(&request.answered(Ok(answer))));
        ready += usize::from(request.method.ends_with(".ready"));
        loaded = (ready == 2).then(|| begun.elapsed());
        ready == 2
    });
    let loaded = loaded.ok_or("the pages did not load")?;

    let mut wrong = Vec::new();
    let all = displays::all();
    let mut overlay = Overlay::new(&Setup {
        appearance: json!({}),
        put: Value::Null,
        figure: None,
        column: false,
        double_click_us: 0,
        beside: None,
    });
    let started = json!({"task": 1, "phase": "running", "step": "start"});
    let started = serde_json::from_value(started).expect("it is a step");
    overlay.tell(Happens::Step(started), 0);
    for display in &all {
        let place = displays::place(display.id).ok_or("a display went away")?;
        let [stands, cursors] = &webs;
        overlay.tell(Happens::CardSize([0.0, 160.0]), 0);
        let there = overlay.tell(Happens::Display(Some(place)), 0);
        let rect = there.card.at.ok_or("the card has no place")?;
        let stop = there.buttons.stop.ok_or("the Stop button has no place")?;
        let arrow = there.buttons.arrow.ok_or("the arrow has no place")?;
        let home = there.cursor.home.ok_or("the blue cursor has no home")?;
        let before = part(display, &rect)?;
        stands.stands(Some(&rect));
        cursors.stands(Some(&place.whole));
        cursors.pass_clicks(true);
        small.buttons(&there.buttons, place.scale);
        let page = cursor::Page {
            origin: [place.whole.x, place.whole.y],
            scale: place.scale,
        };
        let middle = [0, 1].map(|axis| display.origin[axis] + display.size[axis] / 2.0);
        send(cursors, "cursor.place", page.place(home));
        send(cursors, "cursor.pointer", page.pointer(middle));
        for step in steps(page.point(middle)) {
            send(stands, "card.progress", step.clone());
            send(cursors, "cursor.progress", step);
        }
        wait(STAND, &mut |_| false);

        let id = display.id;
        let ours = |at: [f64; 2]| Window::under(at).pid() == desktop::own();
        if ours(middle) {
            wrong.push(format!(
                "display {id}: clicks do not go through the cursor's window"
            ));
        }
        if !ours([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]) {
            wrong.push(format!("display {id}: the card is not where it belongs"));
        }
        for (button, name) in [(stop, "the Stop button"), (arrow, "the arrow")] {
            if !ours([button.x + button.w / 2.0, button.y + button.h / 2.0]) {
                wrong.push(format!("display {id}: {name} is not on the card"));
            }
        }
        let shown = differs(&before, &part(display, &rect)?);
        if shown > 0.5 {
            wrong.push(format!(
                "display {id}: {:.0}% of the picture under the card changed: the agent sees the card",
                shown * 100.0
            ));
        }
    }
    if Window::front() != front {
        wrong.push("the window that was in front lost the keyboard".into());
    }
    if glow.is_none() {
        wrong.push("the small light by the pointer was not made".into());
    }
    // Last: this one takes the keyboard.
    if let Some(place) = all.first().and_then(|display| displays::place(display.id)) {
        overlay.tell(Happens::Display(Some(place)), 0);
        let field = overlay.tell(Happens::Field(true), 0).field;
        let field = field.ok_or("the text field has no place")?;
        small.open(&field.at, place.scale, field.answers);
        wait(STAND, &mut |_| false);
        let front = Window::front().map(Window::pid);
        if front != Some(desktop::own()) {
            wrong.push("the text field did not get the keyboard".into());
        }
        small.close();
    }
    drop(webs);
    match wrong.is_empty() {
        true => Ok(format!(
            "on {} displays; the pages were there after {} ms",
            all.len(),
            loaded.as_millis()
        )),
        false => Err(wrong.join("\n")),
    }
}

/// `keys`: the usual hot keys are asked for, and the talk key is waited for.
pub fn hot_keys() -> Result<String, String> {
    let (tell, told) = channel();
    let tell = Mutex::new(tell);
    keys::listen(move |pressed| {
        let _ = tell.lock().expect("no holder panics").send(pressed);
    });
    let bindings: Vec<Binding> = hotkeys(&json!({}))?;
    let keys = HotKeys::register(&bindings)?;
    let talk = bindings.iter().find(|one| one.name == HotkeyName::Talk);
    let talk = talk.expect("it has keys").combo.shown();
    eprintln!("Hold {talk} for a second and let go, within 10 seconds.");
    let end = Instant::now() + Duration::from_secs(10);
    let mut down = None;
    let mut held = None;
    while held.is_none() && Instant::now() < end {
        let mut message = MSG::default();
        // SAFETY: the messages are those of this thread's own windows.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        while let Ok((id, phase)) = told.try_recv() {
            match (keys.name(id), phase, down) {
                (Some(HotkeyName::Talk), KeyPhase::Down, _) => down = Some(Instant::now()),
                (Some(HotkeyName::Talk), KeyPhase::Up, Some(since)) => held = Some(since.elapsed()),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let others = &keys.held_by_others;
    match held {
        Some(held) => Ok(format!(
            "{talk} was held for {} ms; held by other programs: {others:?}",
            held.as_millis()
        )),
        None => Err(format!(
            "{talk} was not seen going down and up; held by other programs: {others:?}"
        )),
    }
}

/// `microphone`: three seconds of its sound, of which only the length and the loudness are said.
pub fn microphone() -> Result<String, String> {
    let sound = Arc::new(Mutex::new((0_usize, 0.0_f32)));
    let hears = sound.clone();
    let begun = Instant::now();
    let take = Box::new(move |samples: &[f32]| {
        let mut sound = hears.lock().expect("no holder panics");
        sound.0 += samples.len();
        sound.1 = samples
            .iter()
            .fold(sound.1, |most, one| most.max(one.abs()));
    });
    let open = microphone::open::<Windows>(take, Box::new(|| {}))?;
    let opened = begun.elapsed();
    let rate = open.rate();
    std::thread::sleep(Duration::from_secs(3));
    drop(open);
    let (samples, loudest) = *sound.lock().expect("no holder panics");
    let seconds = samples as f64 / f64::from(rate);
    let found = format!(
        "opened in {} ms; {seconds:.1} seconds at {rate} a second, at its loudest {:.0}% of full",
        opened.as_millis(),
        loudest * 100.0
    );
    match samples > 0 && loudest > 0.0 {
        true => Ok(found),
        false => Err(format!("{found}: no sound came")),
    }
}
