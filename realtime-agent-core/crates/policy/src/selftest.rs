//! A check of the process a policy's JavaScript runs in, on the machine and from the program
//! that will use it: `ra-desktop --self-test policy`. It posts nothing and shows nothing.

use std::path::Path;
use std::time::Instant;

use ra_protocol::{Changed, Frame, Geometry, ImageEncoding, Rect};
use serde_json::{Value, json};

use crate::{Change, Engine, Input, Settings};

/// Counts its ticks and asks about the frame each time.
const POLICY: &str =
    "function tick(env, state) { env.frame(); return {state: {n: (state.n || 0) + 1}}; }";

/// Runs `helper --check`, then a policy in `helper` for 200 steps, ends the process from
/// outside once, and steps again. Returns what the system refused the process, how long the
/// policy took to load and each step to run, and whether the policy ran on after its process
/// was ended; `ok` is true when all of it is as it must be.
pub fn run(helper: &Path) -> Value {
    let check = std::process::Command::new(helper)
        .args(["--memory-mb", "128", "--check"])
        .env_clear()
        .output();
    let refused = match &check {
        Ok(output) => serde_json::from_slice::<Value>(&output.stdout)
            .unwrap_or_else(|_| json!({"error": String::from_utf8_lossy(&output.stderr)})),
        Err(error) => json!({"error": error.to_string()}),
    };
    let mut engine = Engine::isolated(Settings::default(), 1_000_000, 1, helper.to_path_buf());
    let mut now_us = 1_000_000;
    let frame = |id: u64, now_us: u64| Input::Frame {
        frame: Box::new(Frame {
            frame_id: id,
            captured_us: now_us,
            geometry: Geometry {
                image: [1366, 768],
                source: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 1366.0,
                    h: 768.0,
                },
                display: 1,
                layout: 1,
            },
            changed: Changed::Nothing {},
            skipped: 0,
            last_action: None,
            frontmost: None,
            pointer: None,
            elements: None,
            stages: None,
            encoding: ImageEncoding::Jpeg,
        }),
        jpeg: bytes::Bytes::new(),
    };
    engine.step(vec![frame(1, now_us)], now_us);
    let began = Instant::now();
    let candidate = match engine.prepare(Change::Whole(POLICY.into()), 1) {
        Ok(candidate) => candidate,
        Err(why) => return json!({"ok": false, "refused": refused, "load_error": why}),
    };
    let load_ms = began.elapsed().as_secs_f64() * 1000.0;
    engine.install(candidate, now_us);
    let first = engine.process();
    let mut times_us = Vec::new();
    let mut failures = 0;
    let mut step = |engine: &mut Engine, id: u64| {
        now_us += 10_000;
        let began = Instant::now();
        let stepped = engine.step(vec![frame(id, now_us)], now_us);
        let took = began.elapsed().as_micros() as u64;
        let failed = u32::from(stepped.record["tick"].get("failed").is_some());
        (took, failed, stepped.record["state"]["n"].as_u64())
    };
    for id in 2..202 {
        let (took, failed, _) = step(&mut engine, id);
        times_us.push(took);
        failures += failed;
    }
    times_us.sort_unstable();
    // The process is ended from outside, as the system might end it.
    let ended = first.is_some_and(|process| {
        let (kill, how) = match cfg!(windows) {
            true => ("taskkill", ["/f", "/pid"].as_slice()),
            false => ("/bin/kill", ["-9"].as_slice()),
        };
        std::process::Command::new(kill)
            .args(how)
            .arg(process.to_string())
            .status()
            .is_ok_and(|status| status.success())
    });
    let (_, failed, _) = step(&mut engine, 202);
    let (restart_us, after, counted) = step(&mut engine, 203);
    let second = engine.process();
    let ran_on = ended && failed == 1 && after == 0 && counted == Some(201) && second != first;
    let restricted = refused["restricted"] == json!(true);
    json!({
        "ok": restricted && failures == 0 && ran_on,
        "refused": refused,
        "load_ms": load_ms,
        "steps": times_us.len(),
        "step_us_p50": times_us[times_us.len() / 2],
        "step_us_p95": times_us[times_us.len() * 95 / 100],
        "failed": failures,
        "process_ended": ended,
        "ran_on_in_a_new_process": ran_on,
        "restart_step_us": restart_us,
    })
}
