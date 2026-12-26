//! The policy's language: restricted JavaScript in QuickJS.
//!
//! A policy has no clock, no randomness, no modules, no `eval` and no `Function` from text, and
//! nothing asynchronous ever runs: promises are made but their jobs are never run, and a function
//! that returns a promise returns no JSON. Everything the policy learns comes through the one
//! host function behind `env`, and everything it gives back is JSON, so a call is fully described
//! by its input, the host's answers and its output.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use rquickjs::context::intrinsic::{
    Eval, Json, MapSet, Promise, RegExp, RegExpCompiler, TypedArrays,
};
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Runtime};

/// What one call may use.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Limits {
    /// Wall time of one call, loading the policy included.
    pub call_ms: u64,
    pub memory_bytes: usize,
    pub stack_bytes: usize,
    /// Questions to the host in one call.
    pub queries: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // A tick that takes longer than a frame, 33 ms at 30 a second, does not fall behind: the frames
            // that come meanwhile are one step, on the newest. What it decides comes a little later, and
            // of one that is cut off nothing comes at all: this is for those that would never end.
            call_ms: 100,
            memory_bytes: 32 << 20,
            stack_bytes: 512 << 10,
            queries: 2000,
        }
    }
}

/// What answers a policy's questions about its environment, by name and JSON arguments.
pub trait Host: Send + 'static {
    /// The answer as JSON, or why there is none; the policy sees an error it can catch.
    fn query(&mut self, name: &str, args: &str) -> Result<String, String>;
}

/// Why a call returned nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The policy threw, or the call broke a rule of the language: the message.
    Thrown(String),
    /// It ran past [`Limits::call_ms`].
    Timeout,
    /// It ran out of [`Limits::memory_bytes`].
    Memory,
    /// The process the policy runs in ended, or was stopped because it did not answer in time
    /// or grew past its memory: why, in words. The next call starts it again.
    Stopped(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Thrown(message) => f.write_str(message),
            Failure::Timeout => f.write_str("it ran longer than its time limit"),
            Failure::Memory => f.write_str("it used more than its memory limit"),
            Failure::Stopped(why) => f.write_str(why),
        }
    }
}

/// Runs a policy's functions. Another engine can stand in for QuickJS behind this.
pub trait Evaluator<H: Host>: Send {
    /// Calls the policy's function `name` with `env` and the JSON `argument`, and returns its
    /// result as JSON. `host` answers the policy's questions during the call and is handed back.
    fn call(&mut self, name: &str, argument: &str, host: H) -> (H, Result<String, Failure>);
    /// Whether the policy defines a function of this name.
    fn defines(&self, name: &str) -> bool;
    /// The process the policy runs in, when it is not this one.
    fn process(&self) -> Option<u32> {
        None
    }
}

/// The code run before every policy: `env`, and the language's restrictions.
const PRELUDE: &str = include_str!("prelude.js");

/// One policy in its own QuickJS runtime.
pub struct QuickJs<H> {
    // The context holds the runtime too; both are kept so that the runtime outlives it.
    context: Context,
    runtime: Runtime,
    slot: Arc<Mutex<Option<H>>>,
    /// Microseconds after `epoch` when the call under way must stop; 0 between calls.
    deadline: Arc<AtomicU64>,
    epoch: Instant,
    limits: Limits,
}

impl<H: Host> QuickJs<H> {
    /// Loads `source` after the prelude and `tools`, the JavaScript of the tools it calls. An
    /// error says why it does not load, in words for the model that wrote it.
    pub fn load(tools: &str, source: &str, limits: Limits) -> Result<Self, String> {
        let runtime = Runtime::new().map_err(|error| format!("no JavaScript runtime: {error}"))?;
        runtime.set_memory_limit(limits.memory_bytes);
        runtime.set_max_stack_size(limits.stack_bytes);
        let deadline = Arc::new(AtomicU64::new(0));
        let epoch = Instant::now();
        {
            let deadline = deadline.clone();
            runtime.set_interrupt_handler(Some(Box::new(move || {
                let until = deadline.load(Ordering::Relaxed);
                until != 0 && epoch.elapsed().as_micros() as u64 > until
            })));
        }
        // No Date, no Proxy, no WeakRef: a clock, and objects whose behaviour depends on what
        // the garbage collector did.
        let context = Context::custom::<(
            Eval,
            RegExpCompiler,
            RegExp,
            Json,
            MapSet,
            TypedArrays,
            Promise,
        )>(&runtime)
        .map_err(|error| format!("no JavaScript context: {error}"))?;
        let slot: Arc<Mutex<Option<H>>> = Arc::new(Mutex::new(None));
        let engine = Self {
            context,
            runtime,
            slot,
            deadline,
            epoch,
            limits,
        };
        engine.arm();
        let loaded = engine.context.with(|ctx| -> Result<(), String> {
            let host = engine.slot.clone();
            let ask = Function::new(ctx.clone(), move |name: String, args: String| -> String {
                let mut slot = host.lock().unwrap_or_else(PoisonError::into_inner);
                let host = slot
                    .as_mut()
                    .expect("a host is in the slot while a function of the policy runs");
                match host.query(&name, &args) {
                    Ok(answer) => answer,
                    Err(error) => serde_json::json!({ "__error": error }).to_string(),
                }
            })
            .map_err(|error| error.to_string())?;
            ctx.globals()
                .set("__host", ask)
                .map_err(|error| error.to_string())?;
            ctx.eval::<(), _>(PRELUDE)
                .catch(&ctx)
                .map_err(|error| format!("the prelude did not load: {}", caught(&ctx, error)))?;
            ctx.eval::<(), _>(tools)
                .catch(&ctx)
                .map_err(|error| format!("its tools did not load: {}", caught(&ctx, error)))?;
            let mut options = rquickjs::context::EvalOptions::default();
            options.global = true;
            options.strict = true;
            options.filename = Some("policy.js".into());
            ctx.eval_with_options::<(), _>(source, options)
                .catch(&ctx)
                .map_err(|error| caught(&ctx, error))
        });
        let timed_out = engine.timed_out();
        engine.disarm();
        match loaded {
            Ok(()) => Ok(engine),
            Err(_) if timed_out => Err(format!(
                "the policy's top level ran longer than {} ms",
                limits.call_ms
            )),
            Err(error) => Err(error),
        }
    }

    /// The names of the functions the policy defines.
    pub fn functions(&self) -> Vec<String> {
        self.context.with(|ctx| {
            let globals = ctx.globals();
            globals
                .keys::<String>()
                .flatten()
                .filter(|name| {
                    globals
                        .get::<_, rquickjs::Value>(name.as_str())
                        .is_ok_and(|value| value.is_function())
                })
                .collect()
        })
    }

    fn arm(&self) {
        let until = self.epoch.elapsed().as_micros() as u64 + self.limits.call_ms * 1000;
        self.deadline.store(until.max(1), Ordering::Relaxed);
    }

    fn timed_out(&self) -> bool {
        let until = self.deadline.load(Ordering::Relaxed);
        until != 0 && self.epoch.elapsed().as_micros() as u64 > until
    }

    fn disarm(&self) {
        self.deadline.store(0, Ordering::Relaxed);
    }
}

impl<H: Host> Evaluator<H> for QuickJs<H> {
    fn call(&mut self, name: &str, argument: &str, host: H) -> (H, Result<String, Failure>) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        self.arm();
        let result = self.context.with(|ctx| -> Result<String, String> {
            let run: Function = ctx
                .globals()
                .get("__run")
                .map_err(|error| error.to_string())?;
            run.call::<_, String>((name, argument))
                .catch(&ctx)
                .map_err(|error| caught(&ctx, error))
        });
        let timed_out = self.timed_out();
        self.disarm();
        let host = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("the host put in the slot is still there");
        let result = match result {
            Ok(json) => Ok(json),
            Err(_) if timed_out => Err(Failure::Timeout),
            Err(message) if message.contains("out of memory") => {
                // What the policy left behind is let go, so that the next call has room.
                self.runtime.run_gc();
                Err(Failure::Memory)
            }
            Err(message) => Err(Failure::Thrown(message)),
        };
        (host, result)
    }

    fn defines(&self, name: &str) -> bool {
        self.context.with(|ctx| {
            ctx.globals()
                .get::<_, rquickjs::Value>(name)
                .is_ok_and(|value| value.is_function())
        })
    }
}

/// An error the policy caused, in one line: the message and where.
fn caught<'js>(ctx: &Ctx<'js>, error: CaughtError<'js>) -> String {
    match error {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            let place = exception
                .stack()
                .and_then(|stack| {
                    stack
                        .lines()
                        .find(|line| line.contains("policy.js"))
                        .map(|line| line.trim().to_string())
                })
                .map(|place| format!(" ({place})"))
                .unwrap_or_default();
            format!("{message}{place}")
        }
        CaughtError::Value(value) => {
            let text = ctx
                .json_stringify(value)
                .ok()
                .flatten()
                .and_then(|text| text.to_string().ok());
            format!("it threw {}", text.unwrap_or_else(|| "a value".into()))
        }
        CaughtError::Error(error) => error.to_string(),
    }
}
