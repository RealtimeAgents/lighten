//! Calls a real endpoint once and prints the reply's timeline. It costs money.
//!
//!   OPENROUTER_API_KEY=… cargo run -p ra-model --example live -- MODEL_ID FRAME.jpg [ARCHIVE_DIR]

use std::time::Duration;

use futures_util::StreamExt;
use ra_model::{
    Archive, Event, Limits, Model, ModelConfig, Part, Provider, Request, RigModel, Role, Turn,
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut arguments = std::env::args().skip(1);
    let model_id = arguments.next().expect("the provider's model id");
    let frame =
        std::fs::read(arguments.next().expect("a JPEG file")).expect("the JPEG is readable");
    let archive = arguments.next().map(|dir| Archive {
        dir: dir.into(),
        keep_images: false,
        passwords: Default::default(),
    });
    let config = ModelConfig {
        observation: None,
        points: None,
        ask: None,
        answer: None,
        ask_extra: None,
        instruction: None,
        lines: None,
        thresholds: None,
        name: "live".into(),
        provider: Provider::OpenaiChat,
        base_url: "https://openrouter.ai/api/v1".into(),
        api_key_env: Some("OPENROUTER_API_KEY".into()),
        model: model_id,
        title: None,
        effort: None,
        extra: Some(
            serde_json::json!({"usage": {"include": true}, "reasoning": {"effort": "none"}}),
        ),
        limits: Limits {
            first_ms: 20_000,
            idle_ms: 20_000,
            total_ms: 60_000,
        },
        prices: None,
        no_proxy: false,
    };
    let model = RigModel::new(config, archive).expect("the model builds");
    let request = Request {
        system: format!(
            "You operate a computer. Reply with commands only.\n{}",
            "  click X Y     left click at a point of the screenshot, in its pixels\n  done TEXT     the task is finished"
        ),
        turns: vec![Turn {
            role: Role::User,
            parts: vec![
                Part::Text(
                    "Task: click the largest button or control you can see, then write done."
                        .into(),
                ),
                Part::Jpeg(frame.into()),
            ],
        }],
        max_output_tokens: 120,
        effort: None,
    };
    let mut reply = model.stream(request);
    let mut sent = None;
    while let Some(item) = reply.next().await {
        match item {
            Ok(Event::Sent { at }) => sent = Some(at),
            Ok(Event::FirstByte { at }) => println!("{:>7.0} ms  first byte", ms(sent, at)),
            Ok(Event::Text { delta, at }) => println!("{:>7.0} ms  text {delta:?}", ms(sent, at)),
            Ok(Event::End { at, stop, usage }) => {
                println!("{:>7.0} ms  end {stop:?} {usage:?}", ms(sent, at))
            }
            Err(error) => println!("error: {error:?}"),
        }
    }
    // The archive is written just after the reply is over.
    tokio::time::sleep(Duration::from_millis(200)).await;
}

fn ms(sent: Option<tokio::time::Instant>, at: tokio::time::Instant) -> f64 {
    at.duration_since(sent.expect("Sent comes first"))
        .as_secs_f64()
        * 1e3
}
