//! What the pages ask that needs no window: answered on threads beside the one with the windows,
//! in the order it was asked where one waits for another.

use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use ra_browser::find::{find as browser_there, usual};
use ra_browser::job as browser;
use ra_settings::AppConfig;
use ra_shell::bridge::{Answer, Refused, Request};
use ra_shell::pages::Pages;
use ra_shell::sign_in::{SignIn, check_key, test_model};
use ra_shell::speech::Speech;
use ra_shell::try_voice::TryVoice;
use ra_shell::update::Updates;
use ra_words::say;
use serde_json::{Value, json};

use super::system::System;

pub struct Services {
    pub pages: Pages,
    pub speech: Speech,
    pub sign_in: SignIn,
    pub try_voice: TryVoice,
    pub updates: Updates,
    /// Whether the system can start it at login.
    pub at_login: bool,
}

/// These may take long, and nothing waits for them.
const SLOW: [&str; 23] = [
    "cli_agents.known",
    "cli_agents.check",
    "history.clear",
    "history.delete",
    "history.get",
    "history.list",
    "history.text",
    "storage.get",
    "speech.delete",
    "command.link",
    "configuration.export",
    "browser.open",
    "model.test",
    "keys.check",
    "voice.try",
    "voice.microphones",
    "voice.useMicrophone",
    "models.served",
    "models.check",
    "apps.choose",
    "chatgpt.signOut",
    "permissions.request",
    "update.look",
];

/// A recogniser has so many tenths of a second to load.
const LOADS_IN: u32 = 100;

fn done(result: Result<(), String>) -> Answer {
    result.map(|()| json!({})).map_err(Refused::failed)
}

impl Services {
    fn answer<S: System>(&self, request: &Request, asks: Option<S::Window>) -> Answer {
        if let Some(answer) = self
            .pages
            .answer(request)
            .or_else(|| self.speech.answer(request))
            .or_else(|| self.updates.answer(request))
        {
            // What was still to come of it is not wanted either.
            if request.method == "speech.delete" && answer.is_ok() {
                self.speech.cancel(request.text("id").unwrap_or_default());
            }
            return answer;
        }
        let named = request.text("name").unwrap_or_default();
        match request.method.as_str() {
            "app.info" => Ok(json!({
                "platform": std::env::consts::OS,
                "version": S::VERSION,
                "preferred_languages": S::languages(),
            })),
            "browser.name" => {
                let first = || browser_there(None).ok().map(|found| found.name);
                Ok(json!({"name": usual().or_else(first)}))
            }
            "permissions.get" => {
                let stands = |name| match S::permission(name).is_given {
                    true => "granted",
                    false => "denied",
                };
                Ok(json!({
                    "screen_recording": stands("screen_recording"),
                    "accessibility": stands("accessibility"),
                    "microphone": stands("microphone"),
                    "speech_recognition": stands("speech_recognition"),
                }))
            }
            // Nothing asks the user for them: the system's own switch is all there is.
            "permissions.request" | "permissions.openSettings" => {
                let page = S::permission(named)
                    .page
                    .ok_or_else(|| Refused::invalid("No such permission."))?;
                done(S::start(page))
            }
            "keys.openPage" => {
                let provider = request.text("provider").unwrap_or_default();
                let pages = ra_shell::accounts::key_pages();
                let page = pages[provider].as_str();
                let page = page.ok_or_else(|| Refused::invalid(say!("page.no_key_page")))?;
                done(S::start(page))
            }
            "chatgpt.signIn" => {
                self.sign_in.begin();
                Ok(json!({}))
            }
            "chatgpt.openPage" => {
                let page = self.sign_in.page();
                let page = page.ok_or_else(|| Refused::failed(say!("sign_in.no_code")))?;
                match page.starts_with("https://") {
                    true => done(S::start(&page)),
                    false => Err(Refused::failed(say!("sign_in.no_page"))),
                }
            }
            "chatgpt.cancel" => {
                self.sign_in.stop();
                Ok(json!({}))
            }
            "chatgpt.signOut" => self.sign_in.sign_out(),
            "model.test" => test_model(&self.pages, request),
            "browser.open" => {
                let address = request.text("address").unwrap_or_default();
                let config = AppConfig::read(&self.pages.folder.config());
                let config = config.map_err(Refused::failed)?;
                browser::sign_in(&config.session.browser, address).map_err(Refused::failed)?;
                Ok(json!({}))
            }
            "keys.check" => check_key(&self.pages, request),
            "voice.try" => self.try_voice(request),
            "voice.microphones" => {
                let all = S::microphones().into_iter();
                let all =
                    all.map(|one| json!({"id": one.id, "name": one.name, "in_use": one.in_use}));
                Ok(json!({"microphones": all.collect::<Vec<_>>()}))
            }
            "voice.useMicrophone" => {
                let id = request.text("id").unwrap_or_default();
                done(S::use_microphone(id))
            }
            "voice.soundSettings" => done(S::sound_settings()),
            // What is new and the file are on one page: neither Windows' programs, which are not
            // signed, nor the files of a package manager are the app's to replace.
            "update.start" | "update.notes" => {
                let update = self.updates.update();
                let update = update.ok_or_else(|| Refused::failed(say!("update.not_known")))?;
                done(S::start(&update.page))
            }
            "login.get" => S::login(None).map_err(Refused::failed),
            "login.set" => {
                let on = request.params.get("on").and_then(Value::as_bool);
                let on = on.ok_or_else(|| Refused::invalid("On, or off?"))?;
                // The system would start one with a folder of its own without it, and what is there
                // is the usual app's.
                S::login(self.at_login.then_some(on)).map_err(Refused::failed)
            }
            "files.reveal" => done(S::reveal(&self.pages.reveals(request)?)),
            "history.give" => done(S::reveal(&self.pages.given(request)?)),
            "history.export" => done(S::reveal(&self.pages.table(request)?)),
            "configuration.export" => done(S::reveal(&self.pages.exported()?)),
            "command.link" => S::link(),
            "apps.choose" => S::choose_app(asks).map_err(Refused::failed),
            "appearance.get" => Ok(json!({"live2d": false, "bundled": null, "figure": null})),
            "appearance.chooseModel" => Err(Refused::unavailable(say!("set.no_avatar"))),
            other => Err(Refused::unknown(other)),
        }
    }

    /// No session runs beside the setup that would have loaded the recogniser: it is loaded here.
    fn try_voice(&self, request: &Request) -> Answer {
        self.try_voice.answer(request, || {
            let config = self.pages.folder.read().map_err(Refused::failed)?;
            self.speech.prepare(&config);
            for _ in 0..LOADS_IN {
                if self.speech.is_ready().is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            self.speech.is_ready().map_err(Refused::failed)
        })
    }
}

/// Gets an answer when it is there.
pub type Then = Box<dyn FnOnce(&Request, Answer) + Send>;

/// The line of what is asked.
pub struct Queue<S: System> {
    services: Arc<Services>,
    line: Sender<(Request, Option<S::Window>, Then)>,
}

impl<S: System> Queue<S> {
    pub fn new(services: Arc<Services>) -> Self {
        let (line, asked) = channel::<(Request, Option<S::Window>, Then)>();
        let answers = services.clone();
        std::thread::spawn(move || {
            for (request, asks, then) in asked {
                let answer = answers.answer::<S>(&request, asks);
                then(&request, answer);
            }
        });
        Self { services, line }
    }

    /// `asks` is the window that does: a window the answer needs opens over it.
    pub fn ask(&self, request: Request, asks: Option<S::Window>, then: Then) {
        if !SLOW.contains(&request.method.as_str()) {
            // The thread of the line runs as long as the app does.
            let _ = self.line.send((request, asks, then));
            return;
        }
        let services = self.services.clone();
        std::thread::spawn(move || {
            let answer = services.answer::<S>(&request, asks);
            then(&request, answer);
        });
    }
}
