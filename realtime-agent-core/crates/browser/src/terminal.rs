//! `ra-browse`: one task in a page, from a terminal and without the app, on a machine without a
//! screen too (docs/use/browser.md).

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clap::Parser;
use ra_cli_agent::Event;
use ra_settings::AppConfig;
use serde_json::{Value, json};

use crate::job::{Doing, Heard, sign_in};

/// Does a task in a browser that nobody sees: the answer goes to the output, what it does on the way
/// to the error output, and the session's records into a folder.
#[derive(Parser)]
#[command(name = "ra-browse", version)]
struct Options {
    /// The session's configuration, the same file the app reads.
    #[arg(long, value_name = "FILE")]
    config: PathBuf,
    /// Where the records go, with result.json beside them. A folder of its own for each run keeps
    /// them apart.
    #[arg(long, value_name = "FOLDER", default_value = "browse-records")]
    records: PathBuf,
    /// The address it begins at. Without it the page is empty.
    #[arg(long, value_name = "ADDRESS")]
    page: Option<String>,
    /// One of the configuration's models, in the place of the one it says.
    #[arg(long, value_name = "NAME")]
    model: Option<String>,
    /// The browser's profile, with its cookies and sign-ins. Without it the run has a new one, which
    /// is gone afterwards.
    #[arg(long, value_name = "FOLDER")]
    profile: Option<PathBuf>,
    /// It is stopped after so many seconds.
    #[arg(long, value_name = "SECONDS", default_value_t = 600.0)]
    limit: f64,
    /// Opens the browser of --profile with its window, at --page, to sign in somewhere; no task is
    /// done.
    #[arg(long, requires = "profile", requires = "page")]
    sign_in: bool,
    /// What to do, in words.
    #[arg(required_unless_present = "sign_in")]
    task: Vec<String>,
}

pub fn main() -> ExitCode {
    let options = Options::parse();
    match run(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("ra-browse: {why}");
            ExitCode::from(2)
        }
    }
}

/// The configuration of the run: the file's, with what the command line says.
fn configuration(options: &Options, profile: &Path) -> Result<AppConfig, String> {
    let file = &options.config;
    let wrong = |why: String| format!("{}: {why}", file.display());
    let text = std::fs::read_to_string(file).map_err(|error| wrong(error.to_string()))?;
    let mut config: Value =
        serde_json::from_str(&text).map_err(|error| wrong(error.to_string()))?;
    if let Some(model) = &options.model {
        ra_shell::run_task::choose_model(&mut config, model)?;
    }
    let mut config = AppConfig::of(config, file).map_err(wrong)?;
    config.records_dir = Some(options.records.clone());
    let browser = &mut config.session.browser;
    browser.profile = Some(profile.into());
    let downloads = || options.records.join("downloads");
    browser.downloads.get_or_insert_with(downloads);
    Ok(config)
}

fn run(options: Options) -> Result<bool, String> {
    // What pages showed is in the files of a run, also of the browser's: they are the user's alone, and
    // the folder may be one that others read.
    #[cfg(unix)]
    unsafe {
        libc::umask(0o077)
    };
    let made = std::fs::create_dir_all(&options.records);
    made.map_err(|error| format!("{}: {error}", options.records.display()))?;
    // It goes when the run is over, however that ends.
    let fresh = match &options.profile {
        Some(_) => None,
        None => Some(Fresh::beside(&options.records)?),
    };
    let own = fresh.as_ref().map(|fresh| &fresh.0);
    let profile = options.profile.as_ref().or(own).expect("one of the two");
    let config = configuration(&options, profile)?;
    if options.sign_in {
        let address = options.page.as_deref().unwrap_or_default();
        sign_in(&config.session.browser, address)?;
        return Ok(true);
    }
    let (tells, heard) = channel();
    let (events, follows) = channel();
    let events = Mutex::new(events);
    let doing = Doing {
        config,
        secrets: None,
        work: options.task.join(" "),
        address: options.page.clone(),
        tells: tells.clone(),
        events: Box::new(move |event| {
            // Whoever follows is there until the last one.
            let _ = events.lock().expect("no holder panics").send(event);
        }),
    };
    let begun = Instant::now();
    let limit = Duration::try_from_secs_f64(options.limit).map_err(|e| format!("--limit: {e}"))?;
    let stops = tells.clone();
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        let _ = stops.send(Heard::Cancel);
    });
    let works = std::thread::spawn(move || {
        let (events, last) = doing.run(&heard);
        events(last);
    });
    let (mut records, mut cost_usd) = (None, None);
    let mut asked = Asked::to(tells.clone());
    let (ended, words) = loop {
        match follows.recv().map_err(|_| "it broke off")? {
            Event::Records(file) => records = Some(file),
            Event::Progress(does) => eprintln!("{:>6.1} s  {does}", begun.elapsed().as_secs_f64()),
            Event::Usage(usage) => cost_usd = usage.cost.map(|(usd, _)| usd),
            Event::Asks {
                request,
                text,
                about,
            } => {
                let mut text = text.to_string();
                let about = about.as_deref();
                let facts = [
                    ("to", about.and_then(|about| about.to.as_ref())),
                    ("it says", about.and_then(|about| about.sends.as_ref())),
                ];
                for (name, fact) in facts {
                    if let Some(fact) = fact {
                        text += &format!("\n  {name}: {}", fact.replace('\n', "\n    "));
                    }
                }
                asked.puts(request, &text);
            }
            Event::Done(words) => break ("done", words),
            Event::Failed(why) => break ("failed", why),
            Event::Stopped => break ("stopped", String::new()),
            Event::AsksNoMore { request } => asked.takes_back(request),
            Event::Mode { .. } | Event::At(_) => {}
        }
    };
    // It has said its last.
    let _ = works.join();
    drop(fresh);
    let result = json!({
        "task": options.task.join(" "), "page": options.page.as_deref().map(crate::bare), "ended": ended, "text": words,
        "seconds": begun.elapsed().as_secs_f64(), "cost_usd": cost_usd, "asked": asked.all(),
        "records": records,
    });
    let file = options.records.join("result.json");
    std::fs::write(&file, format!("{result:#}\n"))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    eprintln!(
        "{ended} after {:.1} s; records in {}",
        begun.elapsed().as_secs_f64(),
        options.records.display()
    );
    println!("{words}");
    Ok(ended == "done")
}

/// A profile of the run's own: a folder that was not there before, and that it takes away again.
struct Fresh(PathBuf);

impl Fresh {
    fn beside(records: &Path) -> Result<Self, String> {
        let wrong = |error: std::io::Error| format!("{}: {error}", records.display());
        let records = std::path::absolute(records).map_err(wrong)?;
        for n in 1.. {
            let folder = records.join(format!("new-profile-{n}"));
            match std::fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(wrong(error)),
            }
        }
        unreachable!("some name is free")
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// How long a question is on the terminal before a line counts as its answer: one typed for the
/// question before it is not.
const READ_IN: Duration = Duration::from_millis(700);

/// The questions on the terminal. Whoever types there is waited for on a thread of its own: the run goes
/// on, and is over at its limit, whether anybody answers or not.
struct Asked {
    tells: Sender<Heard>,
    all: Arc<Mutex<Vec<One>>>,
    /// Somebody reads what is typed.
    reads: bool,
}

struct One {
    request: u64,
    text: String,
    since: Instant,
    /// `None` while it waits for its answer.
    yes: Option<bool>,
    is_over: bool,
}

impl Asked {
    fn to(tells: Sender<Heard>) -> Self {
        Self {
            tells,
            all: Arc::default(),
            reads: false,
        }
    }

    /// Without a terminal the answer is no.
    fn puts(&mut self, request: u64, text: &str) {
        eprint!("\n{text}\n[y/N] ");
        let _ = std::io::stderr().flush();
        let there = std::io::stdin().is_terminal();
        self.lock().push(One {
            request,
            text: text.into(),
            since: Instant::now(),
            yes: (!there).then_some(false),
            is_over: !there,
        });
        if !there {
            eprintln!("nobody is here to say yes");
            let _ = self.tells.send(Heard::Answer(request, false));
        } else if !std::mem::replace(&mut self.reads, true) {
            let (tells, all) = (self.tells.clone(), self.all.clone());
            std::thread::spawn(move || {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    let mut all = all.lock().expect("no holder panics");
                    let Some(one) = all.iter_mut().find(|one| !one.is_over) else {
                        continue;
                    };
                    if one.since.elapsed() < READ_IN {
                        eprint!("that came before this question could be read: [y/N] ");
                        continue;
                    }
                    let yes = line.trim().eq_ignore_ascii_case("y");
                    (one.yes, one.is_over) = (Some(yes), true);
                    let _ = tells.send(Heard::Answer(one.request, yes));
                }
            });
        }
    }

    fn takes_back(&self, request: u64) {
        let mut all = self.lock();
        let one = all.iter_mut().find(|one| one.request == request);
        if let Some(one) = one.filter(|one| !one.is_over) {
            one.is_over = true;
            eprintln!("it is asked no more");
        }
    }

    fn all(&self) -> Vec<Value> {
        let all = self.lock();
        let told = |one: &One| json!({"question": one.text, "yes": one.yes});
        all.iter().map(told).collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<One>> {
        self.all.lock().expect("no holder panics")
    }
}
