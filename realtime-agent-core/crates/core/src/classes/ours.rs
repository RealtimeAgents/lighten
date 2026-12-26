//! The classes the app comes with. Each makes agents of its values, and where several work together
//! the member that gives them their work ([`crate::member::ours`]).

use std::collections::BTreeMap;

use ra_words::say;

use super::hand::{AUDIT, POINT};
use super::{Class, Kind, Lowered, Mode, Parameter, Takes, Values};
use crate::ability::AskConfig;
use crate::checks::Delegate;
use crate::member::Team;
use crate::member::ours::{Route, Switch, Watch};
use crate::page::{Item, MINUTES, Section};
use crate::{AgentConfig, CheckWhen, DoneCheckConfig, HedgeConfig, LiveConfig};

/// The longest reply of an agent that watches: a note of a sentence or two.
const WATCHER_TOKENS: u32 = 200;
const DAY: f64 = 86_400.0;

pub(super) fn classes() -> Vec<Class> {
    vec![
        ordinary("single", vec![fast()], [], |values, into| {
            into.agents.push(main(values, "fast"));
            into.takes = Takes::ALL;
        }),
        ordinary(
            "watch",
            vec![
                Parameter::new("worker", Kind::AnyModel, say!("class.fast"), ""),
                Parameter {
                    kind: Kind::Model,
                    ..strong("watches")
                },
                seconds("every_s", 20.0),
                flag("check_done", true),
                Parameter::new("confidence", Kind::Fraction, say!("class.confidence"), "")
                    .starts_as(0.8)
                    .between(0.001, 1.0),
            ],
            [
                Section::new(
                    say!("class.watches"),
                    [
                        the_model("strong"),
                        Item::new("every_s").unit("seconds"),
                        Item::new("check_done"),
                    ],
                ),
                Section::new(
                    say!("class.watches"),
                    [Item::new("confidence").with("check_done")],
                )
                .folded(),
            ],
            |values, into| {
                let strong = values.text("strong");
                let check = values.flag("check_done").then(|| DoneCheckConfig {
                    model: Some(strong.clone()),
                    confidence: values.number("confidence"),
                    when: CheckWhen::OnDone,
                });
                into.agents.push(main(values, "worker"));
                into.agents.push(AgentConfig {
                    max_output_tokens: WATCHER_TOKENS,
                    done_check: check,
                    ..AgentConfig::new("watcher", &strong, false)
                });
                let watch = Watch {
                    worker: "main".into(),
                    watchers: vec![("watcher".into(), Some(values.number("every_s")))],
                };
                into.members = Some(Team::new("watch", watch));
                into.takes = Takes::ALL;
            },
        ),
        ordinary(
            "switch",
            vec![
                fast(),
                strong("strong"),
                count("refusals", 3),
                Parameter {
                    info: say!("class.still_replies_info"),
                    ..count("still_replies", 3)
                },
                seconds("idle_s", 60.0),
                flag("ask_again", true),
                flag("fail", true),
                count("back_after", 1),
                Parameter::new(
                    "judge",
                    Kind::JudgeModel,
                    say!("class.judge"),
                    say!("class.judge_info"),
                )
                .or_none(say!("class.none")),
                seconds("judge_every_s", 5.0),
            ],
            [
                Section::new(
                    say!("class.strong"),
                    [the_model("strong"), Item::new("still_replies")],
                ),
                Section::new(
                    say!("class.strong"),
                    [
                        Item::new("refusals"),
                        Item::new("idle_s").unit("seconds"),
                        Item::new("ask_again"),
                        Item::new("fail"),
                        Item::new("back_after"),
                        Item::new("judge"),
                        Item::new("judge_every_s").unit("seconds").with("judge"),
                    ],
                )
                .folded(),
            ],
            |values, into| {
                into.agents.push(main(values, "fast"));
                into.agents
                    .push(AgentConfig::new("strong", &values.text("strong"), true));
                let switch = Switch {
                    fast: "main".into(),
                    strong: "strong".into(),
                    refusals: values.count("refusals"),
                    still_replies: values.count("still_replies"),
                    idle_s: values.number("idle_s"),
                    ask_again: values.flag("ask_again"),
                    fail: values.flag("fail"),
                    back_after: values.count("back_after"),
                    judge: values.maybe("judge").map(|model| AskConfig::of([model])),
                    judge_every_s: values.number("judge_every_s"),
                };
                into.members = Some(Team::new("switch", switch));
                into.takes = Takes::ALL;
            },
        ),
        ordinary(
            "route",
            vec![
                fast(),
                strong("strong"),
                Parameter::new("asks", Kind::Model, say!("class.asks"), "")
                    .or_as("fast", say!("class.as_main")),
            ],
            [
                Section::new(say!("class.strong"), [the_model("strong")]),
                Section::new(say!("class.strong"), [Item::new("asks")]).folded(),
            ],
            |values, into| {
                into.agents.push(main(values, "fast"));
                into.agents
                    .push(AgentConfig::new("strong", &values.text("strong"), true));
                let route = Route {
                    fast: "main".into(),
                    strong: "strong".into(),
                    asks: values.text("asks"),
                };
                into.members = Some(Team::new("route", route));
                into.takes = Takes::ALL;
            },
        ),
        Class {
            id: "live_front".into(),
            version: 1,
            modes: vec![Mode::Live],
            title: say!("class.live_front"),
            info: say!("class.live_front_info"),
            params: vec![
                Parameter::new("voice", Kind::LiveModel, say!("class.voice"), ""),
                seconds("idle_off_s", 300.0),
                flag("hand_over", true),
                flag("acts", true),
                flag("speak", true),
                Parameter::new("own_calls", Kind::Count, say!("class.own_calls"), "")
                    .starts_as(30)
                    .between(1.0, 100.0),
                Parameter::new("may_ask", Kind::Flag, say!("class.live_may_ask"), "")
                    .starts_as(false),
            ],
            page: vec![
                Section::new(say!("block.live"), [the_model("voice")]),
                Section::new(
                    say!("block.live"),
                    [
                        Item::new("speak"),
                        Item::new("hand_over"),
                        Item::new("acts"),
                        Item::new("own_calls").with("hand_over"),
                        Item::new("idle_off_s").unit(MINUTES),
                        Item::new("may_ask"),
                    ],
                )
                .folded(),
            ],
            lower: live_front,
            code: None,
        },
    ]
}

/// A class for ordinary tasks: its own parameters, the main model first, and those every main model
/// has. `own`: how its page shows its own, but for the main model.
fn ordinary<const OWN: usize>(
    id: &str,
    params: Vec<Parameter>,
    own: [Section; OWN],
    lower: super::Lower,
) -> Class {
    let shared = [
        Parameter::new(
            "backup",
            Kind::Model,
            say!("class.backup"),
            say!("class.backup_info"),
        )
        .or_none(say!("class.none")),
        Parameter::new(
            "backup_after_ms",
            Kind::Count,
            say!("class.backup_after_ms"),
            "",
        )
        .starts_as(1500)
        .between(1.0, 600_000.0),
        Parameter::new("instruction", Kind::Text, say!("class.instruction"), "")
            .or_none(say!("class.instruction_none"))
            .between(1.0, 4000.0),
        Parameter::new(
            "max_output_tokens",
            Kind::Count,
            say!("class.max_output_tokens"),
            "",
        )
        .starts_as(300)
        .between(1.0, 1_000_000.0),
    ];
    let page = [
        Section::new(say!("class.fast"), [the_model(&params[0].name)]),
        Section::new(
            "",
            [
                Item::new("instruction"),
                Item::new("max_output_tokens"),
                Item::new("backup"),
                Item::new("backup_after_ms").unit("ms").with("backup"),
            ],
        )
        .folded(),
    ];
    Class {
        id: id.into(),
        version: 1,
        modes: vec![Mode::Normal],
        title: say!(&format!("class.{id}")),
        info: say!(&format!("class.{id}_info")),
        params: params.into_iter().chain(shared).collect(),
        page: page.into_iter().chain(own).collect(),
        lower,
        code: None,
    }
}

/// The model under a heading that says which one it is.
fn the_model(param: &str) -> Item {
    Item {
        title: Some(say!("class.works")),
        ..Item::new(param)
    }
}

fn fast() -> Parameter {
    Parameter::new("fast", Kind::Member, say!("class.fast"), "")
}

/// `called`: what the stronger model is there for.
fn strong(called: &str) -> Parameter {
    Parameter::new("strong", Kind::Member, say!(&format!("class.{called}")), "")
}

fn seconds(name: &str, default: f64) -> Parameter {
    Parameter::new(name, Kind::Seconds, say!(&format!("class.{name}")), "")
        .starts_as(default)
        .between(0.001, DAY)
}

fn count(name: &str, default: u32) -> Parameter {
    Parameter::new(name, Kind::Count, say!(&format!("class.{name}")), "")
        .starts_as(default)
        .between(1.0, 1000.0)
}

fn flag(name: &str, default: bool) -> Parameter {
    Parameter::new(name, Kind::Flag, say!(&format!("class.{name}")), "").starts_as(default)
}

/// The agent that acts, with what every class for ordinary tasks can set about it.
fn main(values: &Values, model: &str) -> AgentConfig {
    AgentConfig {
        hedge: values.maybe("backup").map(|model| HedgeConfig {
            after_ms: values.count("backup_after_ms").into(),
            model,
            points: None,
        }),
        instruction: values.maybe("instruction"),
        max_output_tokens: values.count("max_output_tokens"),
        ..AgentConfig::new("main", &values.text(model), true)
    }
}

fn live_front(values: &Values, into: &mut Lowered) {
    let hands_over = values.flag("hand_over");
    let acts = values.flag("acts");
    // The session takes a Live agent that is there alone, or that may not act, only when told so.
    if !hands_over || !acts {
        into.checks.live = Some(match hands_over {
            true => Delegate::Normal,
            false => Delegate::None,
        });
    }
    // Without the team behind it a task while Live is on is Live's own, which has no list and does
    // not go on by itself.
    if !hands_over {
        into.takes = Takes {
            live: true,
            both: false,
            ..into.takes
        };
    }
    if values.flag("may_ask") {
        let there: BTreeMap<_, _> = [("find", POINT), ("check", AUDIT)]
            .into_iter()
            .filter(|(_, key)| into.checks.bindings.contains_key(*key))
            .map(|(tool, key)| (tool.to_owned(), key.to_owned()))
            .collect();
        if !there.is_empty() {
            into.checks.tools.insert("live".into(), there);
        }
    }
    into.agents.push(AgentConfig {
        live: Some(LiveConfig {
            idle_off_s: values.number("idle_off_s"),
            alone: !hands_over,
            speak: values.flag("speak"),
            own_calls: values.count("own_calls"),
        }),
        ..AgentConfig::new("live", &values.text("voice"), acts)
    });
}
