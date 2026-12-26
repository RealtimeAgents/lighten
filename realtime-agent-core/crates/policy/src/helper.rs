//! The other side of [`crate::apart`]: the program `ra-policy-engine`, which runs one policy's
//! JavaScript. Before it reads anything it gives up, for good, the network, the file system and
//! starting other programs ([`crate::restrict`]); then it loads the policy it is sent and
//! calls its functions as it is told, asking the core over its standard output for every answer
//! about the screen. It holds no state the core does not hold too: killed, it is started again
//! and given the same policy.

use std::io::{Stdin, Stdout};

use serde_json::{Value, json};

use crate::js::{Evaluator, Failure, Host, Limits, QuickJs};
use crate::restrict;
use crate::wire::{
    ANSWER, CALL, LOAD, LOADED, QUERY, REFUSED, RESULT, joined, read_frame, split, write_frame,
};

/// Asks the core.
struct Pipe {
    input: Stdin,
    output: Stdout,
}

impl Host for Pipe {
    fn query(&mut self, name: &str, args: &str) -> Result<String, String> {
        let gone = |error: std::io::Error| format!("the core is gone: {error}");
        write_frame(&mut self.output.lock(), QUERY, &joined(name, args)).map_err(gone)?;
        match read_frame(&mut self.input.lock()).map_err(gone)? {
            Some((ANSWER, body)) => String::from_utf8(body).map_err(|error| error.to_string()),
            Some((REFUSED, body)) => Err(String::from_utf8_lossy(&body).into_owned()),
            _ => Err("the core is gone".into()),
        }
    }
}

/// Runs the process: `--memory-mb N` is the most memory it may map; `--check` makes it try
/// what it must not be able to do and print what came of it, instead of serving.
pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    let memory_mb = args
        .iter()
        .position(|arg| arg == "--memory-mb")
        .and_then(|at| args.get(at + 1))
        .and_then(|value| value.parse::<u64>().ok());
    let Some(memory_mb) = memory_mb else {
        eprintln!("usage: ra-policy-engine --memory-mb N [--check]");
        std::process::exit(64);
    };
    // Before a byte of a policy is read: nothing a policy does can come before this.
    if let Err(why) = restrict::apply(memory_mb << 20) {
        eprintln!("ra-policy-engine: not restricted, so not running: {why}");
        std::process::exit(70);
    }
    if args.iter().any(|arg| arg == "--check") {
        let tried = restrict::check();
        println!("{tried}");
        std::process::exit(if tried["restricted"] == json!(true) {
            0
        } else {
            1
        });
    }
    serve();
}

/// Serves the core until it closes the input.
fn serve() {
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let mut policy: Option<QuickJs<Pipe>> = None;
    loop {
        // The lock on the input is let go before the call: the policy's questions read it.
        let frame = read_frame(&mut input.lock());
        // An error on the pipe is the core gone: there is no one left to tell.
        let Ok(Some((kind, body))) = frame else {
            return;
        };
        let reply = match kind {
            LOAD => {
                let loaded = load(&body);
                let reply = match &loaded {
                    Ok(evaluator) => json!({"ok": evaluator.functions()}),
                    Err(why) => json!({"error": why}),
                };
                policy = loaded.ok();
                (LOADED, reply)
            }
            CALL => {
                let (Some(evaluator), Some((name, argument))) = (policy.as_mut(), split(&body))
                else {
                    return;
                };
                let pipe = Pipe {
                    input: std::io::stdin(),
                    output: std::io::stdout(),
                };
                let (_, result) = evaluator.call(name, argument, pipe);
                let reply = match result {
                    Ok(json) => json!({"ok": json}),
                    Err(Failure::Thrown(message)) => json!({"thrown": message}),
                    Err(Failure::Timeout) => json!({"timeout": true}),
                    Err(Failure::Memory) => json!({"memory": true}),
                    // The process does not run a policy in yet another one.
                    Err(Failure::Stopped(why)) => json!({"thrown": why}),
                };
                (RESULT, reply)
            }
            _ => return,
        };
        if write_frame(&mut output.lock(), reply.0, reply.1.to_string().as_bytes()).is_err() {
            return;
        }
    }
}

fn load(body: &[u8]) -> Result<QuickJs<Pipe>, String> {
    let asked: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let limits: Limits =
        serde_json::from_value(asked["limits"].clone()).map_err(|error| error.to_string())?;
    let source = asked["source"].as_str().ok_or("no policy was sent")?;
    QuickJs::load(asked["tools"].as_str().unwrap_or_default(), source, limits)
}
