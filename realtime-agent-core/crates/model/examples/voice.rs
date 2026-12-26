//! Tries a model one talks with against its real server, for a minute at most, and prints what
//! comes when. It costs money: without `--yes` it says so, and asks nobody anything.
//!
//!   OPENAI_API_KEY=… cargo run -p ra-model --example voice -- \
//!       openai_live gpt-realtime-2.1 FRAME.jpg [SPEECH.wav] --yes
//!   GEMINI_API_KEY=… cargo run -p ra-model --example voice -- gemini_live gemini-live-1 FRAME.jpg --yes
//!
//! It asks what the picture shows; has the model call a tool and gives it the result; with
//! SPEECH.wav (16 kHz, mono, 16 bits: a question of a few seconds) it speaks to the model, and speaks
//! again over the answer; and it asks a second session, which goes on from the first, what was done
//! there. What the model said is in `voice.wav`. To look for: no error; both sides' words, the
//! user's first; `Interrupted` and an end `cut: true` after the second time; the tokens of the
//! picture in the first usage; that the second session knows the command; what it cost at the end.

use std::time::{Duration, Instant};

use bytes::Bytes;
use ra_model::{
    Account, LiveIn, LiveOut, LiveSession, LiveSetup, LiveTool, Model, ModelConfig, Provider,
    RigModel,
};
use serde_json::json;

/// Whatever happens, it is over by then.
const AT_MOST: Duration = Duration::from_secs(60);

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let (flags, arguments): (Vec<String>, Vec<String>) = std::env::args()
        .skip(1)
        .partition(|one| one.starts_with("--"));
    let [provider, model, frame, speech @ ..] = &arguments[..] else {
        panic!("PROVIDER MODEL FRAME.jpg [SPEECH.wav] [--yes]");
    };
    let provider: Provider = serde_json::from_value(json!(provider)).expect("a provider");
    let mut accounts = Account::all().iter();
    let account = accounts.find(|account| account.providers.contains(&provider));
    let account = account.expect("a provider with an account");
    let config: ModelConfig = serde_json::from_value(json!({
        "name": "voice", "provider": provider_word(provider), "model": model,
        "base_url": account.base_url, "api_key_env": account.key,
        "limits": {"first_ms": 20_000, "idle_ms": 20_000, "total_ms": 60_000},
    }))
    .expect("an entry");
    let config = config.with_profile();
    if !flags.iter().any(|flag| flag == "--yes") {
        return println!("It costs money, and nothing was asked. With --yes it is tried.");
    }

    let frame = Bytes::from(std::fs::read(frame).expect("the JPEG is readable"));
    let speech = speech.first().map(|file| {
        let file = std::fs::read(file).expect("the WAV is readable");
        // After the usual header.
        Bytes::from(file).slice(44..)
    });
    let model = RigModel::new(config, None).expect("the model builds");
    let setup = LiveSetup {
        instructions: "You talk with the user and see their screen. Answer in one short sentence."
            .into(),
        tools: vec![LiveTool {
            name: "act".into(),
            description: "Runs a command on the user's computer.".into(),
            parameters: json!({
                "type": "OBJECT", "properties": {"command": {"type": "STRING"}}, "required": ["command"]
            }),
            blocking: true,
        }],
        resume: None,
    };
    let mut talk = Tried {
        session: model.live(setup.clone()).expect("a session"),
        began: Instant::now(),
        handle: None,
        voice: Vec::new(),
        cost: 0.0,
    };
    let all = async {
        talk.until(|event| *event == LiveOut::Ready).await;
        talk.sends(LiveIn::Frame(frame));
        talk.sends(LiveIn::Text("What do you see?".into()));
        talk.until(ends).await;
        talk.sends(LiveIn::Text("Run the command `noop`.".into()));
        talk.until(|event| matches!(event, LiveOut::ToolCall { .. }))
            .await;
        talk.until(sounds).await;
        talk.until(ends).await;
        if let Some(speech) = &speech {
            talk.speaks(speech).await;
            talk.until(sounds).await;
            talk.speaks(speech).await;
            talk.until(ends).await;
            talk.until(ends).await;
        }
        // Another session goes on from there.
        let resume = talk.handle.clone();
        talk.session = model
            .live(LiveSetup { resume, ..setup })
            .expect("a session");
        talk.until(|event| *event == LiveOut::Ready).await;
        talk.sends(LiveIn::Text("Which command did you run?".into()));
        talk.until(ends).await;
    };
    if tokio::time::timeout(AT_MOST, all).await.is_err() {
        println!("It was not over after {AT_MOST:?}.");
    }
    println!("It cost ${:.4}.", talk.cost);
    std::fs::write("voice.wav", wav(&talk.voice)).expect("a file can be written here");
}

fn ends(event: &LiveOut) -> bool {
    matches!(event, LiveOut::ReplyEnded { .. })
}

fn sounds(event: &LiveOut) -> bool {
    matches!(event, LiveOut::Audio { .. })
}

fn provider_word(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenaiLive => "openai_live",
        Provider::GeminiLive => "gemini_live",
        _ => panic!("nobody talks with a model of this provider"),
    }
}

struct Tried {
    session: LiveSession,
    began: Instant,
    /// The newest to go on from.
    handle: Option<String>,
    voice: Vec<u8>,
    cost: f64,
}

impl Tried {
    fn sends(&self, input: LiveIn) {
        self.session
            .input
            .send(input)
            .expect("the session is there");
    }

    /// As a microphone gives it: 20 ms at a time, and a second of silence after it.
    async fn speaks(&self, speech: &Bytes) {
        let silence = Bytes::from(vec![0; 32_000]);
        for sound in [speech, &silence] {
            for piece in sound.chunks(640) {
                self.sends(LiveIn::Audio(Bytes::copy_from_slice(piece)));
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

    /// Prints what comes, answers what is called, and stops after what `last` accepts.
    async fn until(&mut self, last: impl Fn(&LiveOut) -> bool) {
        while let Some(event) = self.session.events.recv().await {
            let at = self.began.elapsed().as_millis();
            match &event {
                LiveOut::Audio { reply, pcm, .. } => {
                    println!("{at:>6} ms  voice of reply {reply}: {} ms", pcm.len() / 48);
                    self.voice.extend(pcm);
                }
                other => println!("{at:>6} ms  {other:?}"),
            }
            match &event {
                LiveOut::Usage(usage) => self.cost += usage.cost_usd.unwrap_or(0.0),
                LiveOut::Resumable(handle) => self.handle = Some(handle.clone()),
                LiveOut::ToolCall { call, name, .. } => self.sends(LiveIn::ToolResult {
                    call: call.clone(),
                    name: name.clone(),
                    output: "Done.".into(),
                }),
                LiveOut::Ended(_) => panic!("the session is over"),
                _ => {}
            }
            if last(&event) {
                return;
            }
        }
    }
}

fn wav(sound: &[u8]) -> Vec<u8> {
    let (length, rate) = (sound.len() as u32, 24_000u32);
    let mut wav = Vec::with_capacity(44 + sound.len());
    wav.extend(b"RIFF");
    wav.extend((36 + length).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(length.to_le_bytes());
    wav.extend(sound);
    wav
}
