//! A session against a real model and no machine: one picture stands for the screen, and every
//! action is reported as posted without being run. It shows what the model writes for a task and
//! when, and each request that fails as it fails. It costs money, unless the configuration's models
//! are fake ones (docs/extend/python.md, "Try it without the app").
//!
//! As the Mac shell does, it sends a frame without a picture every `capture.heartbeat_ms` while
//! the screen "rests": after a failed request the agent asks again only once a newer frame has
//! come. The session's records stay in memory: `records_dir`, `save_frames` and `save_requests`
//! are not read.
//!
//!   OPENROUTER_API_KEY=… cargo run --release -p ra-embed --example dry -- CONFIG.json SCREEN.jpg WIDTH HEIGHT ROUNDS TASK…

use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ra_core::Records;
use ra_embed::{Embedded, OutcomeName, ShellCommand, ShellEvent};
use ra_protocol::{
    AllowedApps, Capability, Changed, Display, Frontmost, Geometry, Grant, Hello, PROTOCOL,
    Permissions, Platform, Rect, Window,
};
use ra_settings::AppConfig;
use serde_json::{Value, json};

/// The question that Settings has of a Python file that may not run yet, for those that the team in
/// use, a file with this text, is in or takes a part from.
fn ask_about_python(config: &str, team: &str) {
    let ask = |method: &str, params: Value| {
        let request = json!({"config": config, "method": method, "params": params});
        ra_settings::settings(request.to_string().as_bytes()).expect("the files beside it read")
    };
    let view = ask("team.get", json!({}));
    for asked in view["asks"].as_array().into_iter().flatten() {
        let file = asked["file"].as_str().unwrap();
        if !team.contains(&format!("@{file}\"")) {
            continue;
        }
        println!(
            "{file} is a Python program and can do on this computer whatever you can. Allow it to \
             run? [y/N]"
        );
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).unwrap();
        if answer.trim() == "y" {
            let yes = json!({"file": file, "hash": asked["hash"]});
            ask("team.allow", yes);
        }
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [config, screen, width, height, rounds, task @ ..] = arguments.as_slice() else {
        panic!("CONFIG.json SCREEN.jpg WIDTH HEIGHT ROUNDS TASK…");
    };
    let file = config;
    let config = AppConfig::read(file.as_ref()).expect("the configuration reads");
    if let Some(name) = config.session.team.as_ref().and_then(|a| a.name.as_ref()) {
        let beside = Path::new(file).with_file_name("teams");
        let team = std::fs::read_to_string(beside.join(format!("{name}.json")));
        ask_about_python(file, &team.unwrap_or_default());
    }
    let config = AppConfig::read(file.as_ref()).expect("the configuration reads");
    let screen = Bytes::from(std::fs::read(screen).expect("the picture is readable"));
    let image: [u32; 2] = [width.parse().unwrap(), height.parse().unwrap()];
    let rounds: usize = rounds.parse().unwrap();
    let [w, h] = image.map(f64::from);
    let hello = Hello {
        protocol: PROTOCOL.into(),
        platform: Platform::Fake,
        shell: "dry".into(),
        displays: vec![Display {
            id: 1,
            origin: [0.0, 0.0],
            size: [w, h],
            pixels: image,
            main: true,
            name: None,
        }],
        layout: 1,
        capabilities: vec![Capability::Capture, Capability::Input],
        permissions: Permissions {
            screen_recording: Grant::Granted,
            accessibility: Grant::Granted,
            microphone: Grant::Undetermined,
        },
        allowed_apps: AllowedApps::All {},
        pre_authorized: false,
    };
    let (sink, commands) = channel();
    let (records, lines) = Records::memory();
    // Keys only: a ChatGPT model's sign-in is kept by the app.
    let (setup, gate) = config.setup(None, records).expect("the models are made");
    let session = Embedded::with(
        setup,
        gate,
        hello,
        1_000_000,
        Box::new(move |command| {
            let _ = sink.send(command);
        }),
    )
    .expect("the session starts");

    let mut frames = 0;
    // A frame that shows no change goes without its picture, as the Mac's heartbeats do.
    let mut frame = |session: &Embedded, changed: bool| {
        frames += 1;
        session.event(
            ShellEvent::Frame {
                frame_id: frames,
                captured_us: session.now_us(),
                geometry: Geometry {
                    image,
                    source: Rect {
                        x: 0.0,
                        y: 0.0,
                        w,
                        h,
                    },
                    display: 1,
                    layout: 1,
                },
                changed: if changed {
                    Changed::Everything {}
                } else {
                    Changed::Nothing {}
                },
                skipped: 0,
                stages: None,
                frontmost: Some(Frontmost {
                    app: "App".into(),
                    bundle_id: None,
                    pid: 1,
                    window: Some(Window { id: 1, title: None }),
                }),
                pointer: None,
                elements: None,
            },
            if changed {
                screen.clone()
            } else {
                Bytes::new()
            },
        );
    };
    frame(&session, true);
    let mut last_frame = Instant::now();
    let began = Instant::now();
    let ms = move || began.elapsed().as_secs_f64() * 1e3;
    session.event(
        ShellEvent::UserText {
            text: task.join(" "),
        },
        Bytes::new(),
    );
    println!("{:>7.0} ms  the user: {}", ms(), task.join(" "));
    // The capture's default until the core says how it wants the screen.
    let mut heartbeat = Duration::from_millis(1000);
    let mut last_command = Instant::now();
    let mut records_read = 0;
    let mut looks = 0;
    // When the task went back to idle: its last reply's cost comes after that.
    let mut idle_after_task: Option<Instant> = None;
    loop {
        match commands.recv_timeout(Duration::from_millis(50)) {
            Ok(command) => {
                last_command = Instant::now();
                match command {
                    ShellCommand::Configure { capture } => {
                        heartbeat = Duration::from_millis(u64::from(capture.heartbeat_ms));
                    }
                    ShellCommand::Post {
                        action_id, action, ..
                    } => {
                        println!(
                            "{:>7.0} ms  post {action_id}: {}",
                            ms(),
                            serde_json::to_string(&action).unwrap()
                        );
                        let now = session.now_us();
                        session.event(
                            ShellEvent::Posted {
                                start_us: now,
                                end_us: now,
                                outcome: OutcomeName::Done,
                                detail: None,
                                progress: None,
                                held: Vec::new(),
                                way: None,
                            },
                            Bytes::new(),
                        );
                        // The screen "changes" a little after each action, and comes to rest.
                        std::thread::sleep(Duration::from_millis(30));
                        frame(&session, true);
                        last_frame = Instant::now();
                    }
                    ShellCommand::ShowConfirm { action_id, confirm } => {
                        println!(
                            "{:>7.0} ms  confirm {action_id}: {} (answered yes)",
                            ms(),
                            confirm.text
                        );
                        session.event(
                            ShellEvent::ConfirmAnswered {
                                action_id,
                                answer: ra_embed::AnswerName::Yes,
                            },
                            Bytes::new(),
                        );
                    }
                    ShellCommand::Show { show } => {
                        if let Some(text) = &show.text {
                            println!("{:>7.0} ms  text: {}", ms(), text.text.trim());
                        }
                        if let Some(state) = show.state {
                            println!("{:>7.0} ms  state: {state:?}", ms());
                            let state = format!("{state:?}");
                            if state == "Thinking" {
                                looks += 1;
                                if looks > rounds {
                                    println!("{:>7.0} ms  (stopping after {rounds} rounds)", ms());
                                    break;
                                }
                            }
                            if state == "Idle" && looks > 0 {
                                idle_after_task = Some(Instant::now());
                            }
                            if state == "WaitingUser" {
                                break;
                            }
                        }
                        if let Some(cost) = show.cost_usd {
                            println!("{:>7.0} ms  cost so far: ${cost:.5}", ms());
                            if idle_after_task.is_some() {
                                break;
                            }
                        }
                    }
                    other => println!(
                        "{:>7.0} ms  {}",
                        ms(),
                        serde_json::to_string(&other).unwrap()
                    ),
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let new: Vec<Value> = lines.lock().unwrap()[records_read..].to_vec();
        records_read += new.len();
        for record in new.iter().filter(|record| record["kind"] == "model") {
            let error = &record["error"];
            if !error.is_null() {
                let status = error["status"]
                    .as_u64()
                    .map_or(String::new(), |status| format!(", HTTP {status}"));
                println!(
                    "{:>7.0} ms  request {} to {} failed ({}{status}): {}",
                    ms(),
                    record["reply_id"].as_str().unwrap_or("?"),
                    record["model"].as_str().unwrap_or("?"),
                    error["kind"].as_str().unwrap_or("?"),
                    error["detail"].as_str().unwrap_or("")
                );
            }
        }
        if last_frame.elapsed() >= heartbeat {
            frame(&session, false);
            last_frame = Instant::now();
        }
        // A task that failed has no last reply whose cost is still to come.
        if idle_after_task.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
            break;
        }
        if last_command.elapsed() > Duration::from_secs(60) {
            println!("{:>7.0} ms  (nothing for 60 s)", ms());
            break;
        }
    }
}
