//! Code run over what was recorded ([`Reel`]): a change of a policy over the seconds in which a round was
//! lost, or code that only measures and says what it finds, before anything of it acts. It has an engine of
//! its own and begins in the state the policy held then. Nothing it does goes anywhere; so from its first
//! action on that is another than the policy's was, the frames show what came of the other's.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ra_protocol::{Action, Micros, OcrRegion, OcrResult, Receipt, ReceiptStatus, Rect, Times};
use serde_json::Value;

use crate::reel::{Reel, Shot};
use crate::{Change, Engine, Input, Output, Settings, Tool, patch};

/// So long before its part the policy that played runs over the recording too: what it had on its way
/// then, and what it had asked about the screen, is there when the code begins.
const BEFORE_US: Micros = 2_000_000;
/// So much of the recording is held at a time.
const AT_ONCE_US: Micros = 5_000_000;
/// All of it may take so long, and one tick so many times what one that plays may: the computer has the
/// policy to run beside it.
const MOST_TIME: Duration = Duration::from_secs(20);
const SLOWER: u64 = 10;
/// From a step to when what it decided is posted, where nothing was measured.
const LAG_US: Micros = 40_000;

/// What code needs to run over a recording.
#[derive(Clone)]
pub struct Over {
    pub reel: Reel,
    pub settings: Settings,
    /// The program its JavaScript runs in ([`Engine::isolated`]); `None`: this process.
    pub helper: Option<PathBuf>,
    pub tools: Vec<Tool>,
    /// When the engine started that was recorded: its clock is the code's.
    pub started_us: Micros,
    /// The policy that is in, which a patch is of, and each revision there was.
    pub current: String,
    pub sources: BTreeMap<u64, String>,
}

/// What the code made of its part.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    /// Each step, without what came in.
    pub shots: Vec<Shot>,
    /// How long a step took: the median, and what one in ten takes longer than, in ms.
    pub took_ms: (u64, u64),
    /// How many of its questions for text had no answer: only a place that the policy had read itself is
    /// known.
    pub unread: usize,
    /// It did not come to the end of its part, and why.
    pub stopped: Option<String>,
}

impl Over {
    /// Runs all of a policy, or a patch of the one that is in, from `from_us` to `to_us`. An error says,
    /// for its writer, why it cannot run.
    pub fn run(&self, change: &Change, from_us: Micros, to_us: Micros) -> Result<Ran, String> {
        let source = match change {
            Change::Whole(source) => source.clone(),
            Change::Patch(change) => patch::apply(&self.current, change)?,
            Change::Back(to) => (self.sources.get(to).cloned())
                .ok_or_else(|| format!("there is no revision {to} to go back to"))?,
        };
        let before = self
            .reel
            .between(from_us.saturating_sub(BEFORE_US), from_us);
        let mut part = self
            .reel
            .between(from_us + 1, to_us.min(from_us + AT_ONCE_US));
        let first = (before.iter().chain(&part))
            .find(|shot| shot.frame().is_some())
            .ok_or("nothing is recorded of that time")?;
        let mut settings = self.settings.clone();
        settings.limits.tick_ms *= SLOWER;
        let mut engine = Engine::new(settings, self.started_us, 0);
        engine.helper = self.helper.clone();
        engine.equip(self.tools.clone());
        engine.world.templates = self.reel.templates(first.now_us);
        engine.step(frames(first), first.now_us);
        let mut run = Run {
            engine,
            coming: VecDeque::new(),
            read: HashMap::new(),
            down: Vec::new(),
            lag_us: lag(before.iter().chain(&part)).unwrap_or(LAG_US),
            unread: 0,
        };
        run.reads(before.iter().chain(&part));
        let played = |shot: &Shot| self.sources.get(&shot.revision);
        let mut held = None;
        let mut plays = 0;
        for shot in &before {
            if let Some(source) = played(shot)
                && plays != shot.revision
            {
                let state = held.take().unwrap_or_else(|| shot.state.clone());
                run.engine.resume(source, state, shot.now_us)?;
                plays = shot.revision;
            }
            run.step(shot);
            held = Some(shot.state.clone());
        }
        // As it was in truth: over the time before, it may have come to something else.
        let state = held.or_else(|| Some(part.first()?.state.clone()));
        run.engine.resume(
            &source,
            state.unwrap_or_default(),
            from_us.max(first.now_us),
        )?;
        if matches!(change, Change::Whole(_)) {
            let whole = run.engine.prepare(Change::Whole(source), 2)?;
            run.engine.install(whole, from_us.max(first.now_us));
        }
        let (mut shots, mut took, mut stopped) = (Vec::new(), Vec::new(), None);
        let began = Instant::now();
        let mut at_us = from_us;
        'all: loop {
            for shot in &part {
                if began.elapsed() > MOST_TIME {
                    stopped = Some(format!("it was stopped after {} s", MOST_TIME.as_secs()));
                    break 'all;
                }
                let step = Instant::now();
                let made = run.step(shot);
                if shot.frame().is_some() {
                    took.push(step.elapsed().as_millis() as u64);
                }
                let done = made.outputs.into_iter().find_map(|output| match output {
                    Output::Done(why) => Some(why),
                    _ => None,
                });
                shots.push(Shot::of(&made.record, Vec::new()));
                if let Some(why) = done {
                    stopped = Some(format!("it was done: {why}"));
                    break 'all;
                }
            }
            at_us += AT_ONCE_US;
            if at_us >= to_us {
                break;
            }
            part = self.reel.between(at_us + 1, to_us.min(at_us + AT_ONCE_US));
            run.reads(part.iter());
        }
        took.sort_unstable();
        let share = |tenths: usize| took.get(took.len() * tenths / 10).copied().unwrap_or(0);
        Ok(Ran {
            took_ms: (share(5), share(9)),
            unread: run.unread,
            shots,
            stopped,
        })
    }
}

struct Run {
    engine: Engine,
    /// What comes back to the engine, and when.
    coming: VecDeque<(Micros, Input)>,
    /// What was read of each place, and when.
    read: HashMap<[u64; 4], Vec<(Micros, OcrRegion)>>,
    /// The keys and the button that are down after what has landed, or is on its way.
    down: Vec<String>,
    lag_us: Micros,
    unread: usize,
}

impl Run {
    /// What the policy had read on the screen in these steps is known.
    fn reads<'a>(&mut self, shots: impl Iterator<Item = &'a Shot>) {
        for shot in shots {
            for input in &shot.inputs {
                let Input::Ocr(result) = input else {
                    continue;
                };
                for region in &result.regions {
                    let known = self.read.entry(place(&region.rect)).or_default();
                    known.push((shot.now_us, region.clone()));
                }
            }
        }
    }

    fn step(&mut self, shot: &Shot) -> crate::Stepped {
        let now_us = shot.now_us;
        let due = self.coming.iter().filter(|(at, _)| *at <= now_us).count();
        let mut inputs = frames(shot);
        inputs.extend(self.coming.drain(..due).map(|(_, input)| input));
        let made = self.engine.step(inputs, now_us);
        for output in &made.outputs {
            match output {
                Output::Act(act) => {
                    let at = now_us + self.lag_us;
                    self.presses(&act.action);
                    let held = self.down.clone();
                    // A key held for a time is told of once it is up again.
                    let until = match act.action {
                        Action::HoldKey { duration_ms, .. } => {
                            at + Micros::from(duration_ms) * 1000
                        }
                        _ => at,
                    };
                    let place = self.coming.partition_point(|(other, _)| *other <= until);
                    let posted = posted(&act.action_id, at, held);
                    self.coming.insert(place, (until, posted));
                }
                Output::Ocr(asked) => {
                    let known = |rect: &Rect| {
                        let all = self.read.get(&place(rect))?;
                        let since = all.partition_point(|(at, _)| *at <= now_us);
                        let one = all.get(since.saturating_sub(1))?;
                        Some(one.1.clone())
                    };
                    let regions: Vec<_> = asked.rects.iter().filter_map(known).collect();
                    self.unread += asked.rects.len() - regions.len();
                    let read = OcrResult {
                        request_id: asked.request_id,
                        frame_id: asked.frame_id,
                        regions,
                        elapsed_us: 0,
                    };
                    self.coming.push_front((now_us, Input::Ocr(read)));
                }
                _ => {}
            }
        }
        made
    }

    /// What stays down after this action, by the names that a receipt has for it.
    fn presses(&mut self, action: &Action) {
        const BUTTON: &str = "mouse_left";
        let down = &mut self.down;
        match action {
            Action::KeyDown { keys } => {
                let new = keys.iter().filter(|key| !down.contains(key)).cloned();
                let new: Vec<String> = new.collect();
                down.extend(new);
            }
            Action::KeyUp { keys } => down.retain(|key| !keys.contains(key)),
            Action::MouseDown { .. } if !down.iter().any(|one| one == BUTTON) => {
                down.push(BUTTON.into());
            }
            Action::MouseUp { .. } => down.retain(|one| one != BUTTON),
            Action::ReleaseAll {} => down.clear(),
            _ => {}
        }
    }
}

fn frames(shot: &Shot) -> Vec<Input> {
    let frame = |input: &&Input| matches!(input, Input::Frame { .. });
    shot.inputs.iter().filter(frame).cloned().collect()
}

fn place(rect: &Rect) -> [u64; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(f64::to_bits)
}

/// From a step to when what it decided was posted: the median.
fn lag<'a>(shots: impl Iterator<Item = &'a Shot>) -> Option<Micros> {
    let mut decided: HashMap<&str, Micros> = HashMap::new();
    let mut took = Vec::new();
    for shot in shots {
        for input in &shot.inputs {
            if let Input::Receipt(receipt) = input
                && let Some(at) = receipt.times.inject_start_us
                && let Some(since) = decided.remove(receipt.action_id.as_str())
            {
                took.push(at.saturating_sub(since));
            }
        }
        decided.extend(shot.did.iter().map(|(id, _)| (id.as_str(), shot.now_us)));
    }
    took.sort_unstable();
    took.get(took.len() / 2).copied()
}

fn posted(action_id: &str, at_us: Micros, held: Vec<String>) -> Input {
    Input::Receipt(Receipt {
        action_id: action_id.into(),
        status: ReceiptStatus::Applied,
        reason: None,
        detail: None,
        times: Times {
            received_us: at_us,
            checked_us: Some(at_us),
            inject_start_us: Some(at_us),
            inject_end_us: Some(at_us),
        },
        held,
        progress: None,
        way: None,
    })
}

/// What `state` holds that `before` did not, by the names in it; all of it when either is no object.
pub fn changed(before: &Value, state: &Value) -> Value {
    let (Some(old), Some(new)) = (before.as_object(), state.as_object()) else {
        return state.clone();
    };
    let gone = old.keys().filter(|name| !new.contains_key(*name));
    let fresh = new
        .iter()
        .filter(|(name, value)| old.get(*name) != Some(value));
    let fresh = fresh.map(|(name, value)| (name.clone(), value.clone()));
    fresh
        .chain(gone.map(|name| (name.clone(), Value::Null)))
        .collect()
}
