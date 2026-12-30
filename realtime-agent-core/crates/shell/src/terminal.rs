//! `ra-desktop --run-task TEXT`: one task from its text to its end, in a terminal and with no
//! window of this program's: what the agent says is written there, a question is answered with
//! its two hot keys, and the report goes to a file or to the terminal.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ra_core::{Progress, Standing, Step};
use ra_embed::{Embedded, SecretStore};
use ra_protocol::{Confirm, Show};
use ra_settings::AppConfig;
use ra_words::Wording;
use serde_json::{Map, Value, json};

use crate::combo::answers;
use crate::config::{Folder, fill_keys};
use crate::here::Here;
use crate::person::{self, Input};
use crate::run_task::{Asked, End, QUIET, QUIET_WAIT, Watch};
use crate::session::{Face, Session};

/// The terminal, and what the run came to.
#[derive(Default)]
struct Terminal {
    watch: Mutex<Watch>,
}

impl Terminal {
    fn watch(&self) -> MutexGuard<'_, Watch> {
        self.watch.lock().expect("no holder panics")
    }
}

impl Face for Terminal {
    fn display(&self, _: u32) {}

    fn show(&self, show: Show) {
        if let Some(text) = &show.text {
            // Pieces of one reply follow one another.
            match text.append {
                true => eprint!("{}", text.text),
                false => eprint!("\n{}", text.text),
            }
        }
        self.watch().shown(&show);
    }

    fn question(&self, question: Option<&Confirm>) {
        let Some(question) = question else { return };
        let [yes, no] = answers();
        // What a program or a page is called is shown as it is, but for what moves the cursor.
        let text = question.text.replace('\n', " ");
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        eprintln!(
            "\n? {text}\n  {} allows it, {} does not; no answer within {} seconds is a no.",
            yes.shown(),
            no.shown(),
            question.timeout_ms / 1000
        );
    }

    fn step(&self, step: Progress) {
        if let Step::Action { line, .. } = &step.step {
            eprintln!("\n> {line}");
        }
        self.watch().stepped(&step);
    }

    fn driver(&self, _: Option<String>) {}

    fn stands(&self, _: Standing) {}

    fn ended(&self, error: Option<Wording>) {
        self.watch().session_ended(error.map(Into::into));
    }

    fn has_pointer(&self) -> bool {
        false
    }
}

/// Ctrl+C in the terminal: the run lets go of the keys and the mouse before the program ends.
static STOP: AtomicBool = AtomicBool::new(false);

fn stopped() {
    STOP.store(true, Ordering::Release);
}

/// Waits until the person has let go of the mouse and the keyboard for a while; or why the run
/// does not start.
fn quiet<H: Here>() -> Result<(), String> {
    let end = Instant::now() + QUIET_WAIT;
    loop {
        let idle = H::idle();
        if idle >= QUIET {
            return Ok(());
        }
        let lacks = QUIET - idle;
        if Instant::now() + lacks > end || STOP.load(Ordering::Acquire) {
            return Err(format!(
                "the keyboard or mouse was used {} seconds ago; a run starts only after {} seconds \
                 without any, so that it takes none of the user's input",
                idle.as_secs(),
                QUIET.as_secs()
            ));
        }
        std::thread::sleep(lacks);
    }
}

pub fn run<H: Here>(arguments: &[String]) -> ExitCode {
    let asked = match Asked::read(arguments) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("ra-desktop: {why}");
            return ExitCode::from(2);
        }
    };
    H::on_interrupt(stopped);
    let began = carry_out::<H>(&asked);
    let did = began.is_ok();
    let mut report =
        began.unwrap_or_else(|why| Map::from_iter([("did_not_start".into(), json!(why))]));
    report.entry("task").or_insert(json!(asked.text));
    let report = serde_json::to_string_pretty(&Value::Object(report)).expect("a value is JSON");
    match &asked.out {
        Some(out) => {
            if let Err(error) = std::fs::write(out, report + "\n") {
                eprintln!("ra-desktop: the report was not written: {error}");
                return ExitCode::FAILURE;
            }
        }
        None => println!("\n{report}"),
    }
    match did {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}

fn carry_out<H: Here>(asked: &Asked) -> Result<Map<String, Value>, String> {
    H::open()?;
    let folder = match &asked.folder {
        Some(folder) => Folder(folder.clone()),
        None => Folder::usual()?,
    };
    let mut config = folder.read()?;
    asked.apply(&mut config)?;
    fill_keys(&config, &*H::keys())?;
    if !asked.at_once {
        eprintln!(
            "The run starts once the mouse and the keyboard rest for {} seconds.",
            QUIET.as_secs()
        );
        quiet::<H>()?;
    }
    let face = Arc::new(Terminal::default());
    let (options, wrong) = H::options(&config, "run-task", &[]);
    if let Some(why) = wrong {
        eprintln!("safety.ask_first in config.json is not used: {why}");
    }
    if let Some(unread) = folder.says_unread() {
        eprintln!("{unread}");
    }
    let machine = H::machine(&config, &[]);
    let core = AppConfig::of(config, &folder.config())?.of_the_user();
    let secrets: Option<Arc<dyn SecretStore>> = Some(H::sign_in());
    let core = |hello, sink| Embedded::start(core, secrets, hello, 1, sink);
    let session = Session::start(core, machine, options, face.clone())?;
    let session = Arc::new(session);
    let hears = session.clone();
    let heard = move |input: Input| {
        if hears.is_asking()
            && let Some(yes) = person::answer(&input, &answers())
        {
            return hears.answer(yes);
        }
        hears.person(&input);
    };
    let tells = session.clone();
    let here = session.here();
    let watch = H::watch(
        Box::new(heard),
        Box::new(move |why| tells.input_unseen(why)),
    )?;
    drop(here);
    let report = follow(asked, &session, &face);
    // First: nobody else must have the session when it stops.
    drop(watch);
    session.stop();
    report?;
    let records = session.records_file();
    let text = records
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok());
    let mut report = face.watch().report(&text.unwrap_or_default());
    report.insert("model".into(), json!(asked.model));
    report.insert("pre_authorized".into(), json!(asked.pre_authorized));
    report.insert("records".into(), json!(records));
    Ok(report)
}

const TICK: Duration = Duration::from_millis(20);

fn follow(asked: &Asked, session: &Session, face: &Terminal) -> Result<(), String> {
    let begun = Instant::now();
    while !session.has_picture() {
        if let Some(End::Session(why)) = face.watch().end.clone() {
            return Err(why);
        }
        if begun.elapsed() > Duration::from_secs(15) {
            return Err("no picture of the screen came within 15 seconds".into());
        }
        std::thread::sleep(TICK);
    }
    session.says(&asked.text);
    let begun = Instant::now();
    while face.watch().end.is_none() {
        if begun.elapsed() >= asked.limit || STOP.load(Ordering::Acquire) {
            face.watch().limit();
        }
        std::thread::sleep(TICK);
    }
    let end = face.watch().end.clone();
    session.stop_button();
    // What the last reply cost comes after its end.
    if matches!(end, Some(End::Task { .. } | End::Asked)) {
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}
