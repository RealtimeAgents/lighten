//! One model's settings, as a configuration file holds them.

use serde::{Deserialize, Serialize};

use crate::Thresholds;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
    /// The name agents and records use for this model.
    pub name: String,
    pub provider: Provider,
    /// Where requests go: `https://openrouter.ai/api/v1`, ChatGPT's
    /// `https://chatgpt.com/backend-api/codex`, or a server on this machine.
    pub base_url: String,
    /// The environment variable that holds the key. Left out for `chatgpt`, which signs in
    /// instead, and for a decision model's server or one of the user's own that needs no key, such as
    /// one on this machine, which is then sent none; every other provider needs one. The key
    /// itself is never in a configuration, a record or an error.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// The provider's name for the model.
    pub model: String,
    /// What the user reads for it. Left out: its maker's name for it, where the app knows it
    /// ([`ModelConfig::called`]).
    #[serde(default)]
    pub title: Option<String>,
    /// How much the model reasons before it answers, in the same words for every provider:
    /// `none`, `minimal`, `low`, `medium`, `high`, `xhigh` or `max`. Each provider gets it in its
    /// own field (OpenAI's `reasoning_effort` or `reasoning.effort`, Anthropic's `thinking`,
    /// Gemini's thinking level), and a level the model does not take fails its request with the
    /// reason. Left out: what the app knows of the model's family
    /// ([`ModelConfig::with_profile`]); of no known family the provider's default, which for a
    /// model that reasons is often `medium`, seconds slower a step than `none` or `low`. Only for
    /// models reached by HTTP requests; `extra` is merged after it and wins.
    #[serde(default)]
    pub effort: Option<Effort>,
    /// JSON merged into the request body as it is: this is how OpenRouter's `provider` routing
    /// and anything else without a setting of its own are set. With `prompt_cache_options` in it
    /// the requests to an OpenAI model get no marks for the prompt cache ([`crate::Marks`]).
    #[serde(default)]
    pub extra: Option<serde_json::Value>,
    pub limits: Limits,
    /// What the provider reports a reply cost goes before them. Left out, they are the shipped
    /// list's ([`ModelConfig::known`]); of a model it does not have either the cost is what the
    /// provider reports, or unknown, and then the session's budget does not count it.
    #[serde(default)]
    pub prices: Option<Prices>,
    /// Go straight to the server, past any proxy the environment names: for servers on this
    /// machine.
    #[serde(default)]
    pub no_proxy: bool,
    /// What the model is shown of the screen. This and the fields after it, when left out, are
    /// what the app knows of the model's family ([`ModelConfig::with_profile`]). Of no known
    /// family: a screenshot and the controls as text.
    #[serde(default)]
    pub observation: Option<Observation>,
    /// How the model writes points. Of no known family: pixels.
    #[serde(default)]
    pub points: Option<PointsConfig>,
    /// As the pointing model: the question it is asked, with `{target}` for what to find and
    /// `{width}` and `{height}` for the picture's size, sent without other instructions. Of no
    /// known family: a question any model can answer.
    #[serde(default)]
    pub ask: Option<String>,
    /// As the pointing model: how its answer is read, as a regular expression whose groups `x`
    /// and `y` are the point. Of no known family: its first two numbers.
    #[serde(default)]
    pub answer: Option<String>,
    /// As the pointing model, when reached by HTTP requests: JSON merged into the request body
    /// of its question, after `extra`: an answer without reasoning, or one held to a schema.
    #[serde(default)]
    pub ask_extra: Option<serde_json::Value>,
    /// What an agent of this model is told after the instructions every model gets: what they say
    /// too and it does not keep to. Of no known family: nothing.
    #[serde(default)]
    pub instruction: Option<String>,
    /// Lines the model writes in a form of its own, and the command each stands for. What it
    /// writes is then read, kept and told back to it as that command, once its line is whole. Of
    /// no known family: none, and every line is read as it is written.
    #[serde(default)]
    pub lines: Option<Vec<LineForm>>,
    /// Of a decision model: where a probability of its is a yes and where a no, which differs
    /// from model to model. Left out: the session's.
    #[serde(default)]
    pub thresholds: Option<Thresholds>,
}

/// A form of its own that a model writes a line in ([`ModelConfig::lines`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineForm {
    /// The form, as a regular expression that finds the line or a part of it.
    pub written: String,
    /// What stands in the place of what was found, with the expression's groups as `$1`, `$2`.
    pub read: String,
}

/// What a model is shown of the screen, by the names OSWorld gives them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Observation {
    /// The picture alone: for a model that points well by itself.
    Screenshot,
    /// The controls as text, and no picture: for a model that takes none. No request to it
    /// carries a picture, whoever asks.
    A11yTree,
    #[default]
    ScreenshotA11yTree,
    /// The picture with each control's number drawn on it (set-of-mark): for a model that sees
    /// but reads a long list badly.
    Som,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Chat Completions, OpenAI's or anything that speaks it: OpenRouter, local servers.
    OpenaiChat,
    OpenaiResponses,
    Anthropic,
    /// Ollama's own interface, `{base_url}/api/chat`. What it speaks of the others' gives a model a
    /// context of 4096 tokens on most computers, less than a task's rounds have, and takes no word on
    /// it: here `extra` says how long it is to be, `{"options": {"num_ctx": 16384}}`.
    Ollama,
    Gemini,
    /// A Gemini model given Gemini's own computer-use tool: it acts by function calls, which
    /// become command lines. Its agent's points are `{"scale": 1000}`, which every `gemini-`
    /// model gets when its configuration does not say.
    GeminiComputerUse,
    /// OpenAI's Realtime API: text replies over a WebSocket session kept open between requests.
    OpenaiRealtime,
    /// A Gemini Live session kept open across requests; the model acts through a tool.
    GeminiLive,
    /// A voice session on OpenAI's Realtime API: the user talks with the model, which sees the screen and
    /// acts through tools ([`crate::Model::live`]). It answers no single request; `openai_realtime`, over the
    /// same API, does.
    OpenaiLive,
    /// A ChatGPT plan, signed in instead of a key: the Responses format of ChatGPT's own backend.
    /// It reports tokens but no cost, as a plan has no price per token.
    Chatgpt,
    /// A decision model on OpenAI's Decisions API, or on a server that speaks it, at
    /// `{base_url}/decisions`. A decision model, of this kind or the next two, answers typed
    /// questions with probabilities and writes no text ([`crate::Model::ask`]): it can be the
    /// judge, and no agent. Like `openai_chat` it may name no key.
    OpenaiDecisions,
    /// A decision model on OpenRouter, whose questions and answers have a form of their own, at
    /// `{base_url}/decisions`.
    OpenrouterDecisions,
    /// A decision model on a server that speaks TypeSafe's System One API, at
    /// `{base_url}/systemone`: OpenRouter's form but for the pictures, which go as Ollama takes
    /// them.
    Systemone,
}

impl Provider {
    /// Whether its models answer typed questions only.
    pub fn decides(self) -> bool {
        matches!(
            self,
            Provider::OpenaiDecisions | Provider::OpenrouterDecisions | Provider::Systemone
        )
    }

    /// Whether the user can talk with its models: they listen and speak in a session that stays
    /// open ([`crate::Model::live`]), and answer no single request.
    pub fn is_live(self) -> bool {
        matches!(self, Provider::GeminiLive | Provider::OpenaiLive)
    }

    /// Whether its models can be asked something: the others only act, by calls, or talk.
    pub fn answers(self) -> bool {
        !matches!(self, Provider::GeminiComputerUse) && !self.is_live()
    }

    /// The variable its key is usually kept in. None: its models need no key, or the server the
    /// entry names says which.
    pub fn key_variable(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
            Provider::Gemini | Provider::GeminiComputerUse | Provider::GeminiLive => {
                Some("GEMINI_API_KEY")
            }
            Provider::OpenaiResponses
            | Provider::OpenaiRealtime
            | Provider::OpenaiLive
            | Provider::OpenaiDecisions => Some("OPENAI_API_KEY"),
            Provider::OpenrouterDecisions => Some("OPENROUTER_API_KEY"),
            Provider::OpenaiChat | Provider::Ollama | Provider::Systemone | Provider::Chatgpt => {
                None
            }
        }
    }
}

/// A reasoning effort ([`ModelConfig::effort`]), lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// No reasoning.
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    /// As a configuration writes it.
    pub fn word(self) -> &'static str {
        match self {
            Effort::None => "none",
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

impl From<Effort> for rig_core::completion::Reasoning {
    fn from(effort: Effort) -> Self {
        use rig_core::completion::Effort as Level;
        match effort {
            Effort::None => Self::Off,
            Effort::Minimal => Self::Effort(Level::Minimal),
            Effort::Low => Self::Effort(Level::Low),
            Effort::Medium => Self::Effort(Level::Medium),
            Effort::High => Self::Effort(Level::High),
            Effort::Xhigh => Self::Effort(Level::XHigh),
            Effort::Max => Self::Effort(Level::Max),
        }
    }
}

/// How long a reply may take. Each limit ends the reply with a timeout error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// From sending to the reply's first piece of any kind.
    pub first_ms: u64,
    /// Between two pieces.
    pub idle_ms: u64,
    /// For the whole reply.
    pub total_ms: u64,
}

/// Dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Prices {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
    /// Prices by what the tokens are, for a provider that bills text, pictures and sound apart
    /// and says how many tokens of a turn were which: those one talks with. With them a token of a kind
    /// named here costs that kind's price, and `input` and `output` are for the tokens the
    /// provider names no kind for. Without them every token costs `input` or `output`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<KindPrices>,
}

/// Dollars per million tokens of each kind ([`Prices::kinds`]).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KindPrices {
    pub input_text: f64,
    /// Pictures, and the frames of a video.
    pub input_image: f64,
    pub input_audio: f64,
    pub output_text: f64,
    pub output_audio: f64,
    /// What each kind costs that the provider read from its cache, where it says how many tokens of
    /// each those were. Left out: as much as the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<CachedPrices>,
}

/// Dollars per million tokens of each kind that came from the provider's cache
/// ([`KindPrices::cached`]).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CachedPrices {
    pub text: f64,
    pub image: f64,
    pub audio: f64,
}

/// `"pixels"`, `{"scale": 1000}` for models that write 0 to 1000 on both axes,
/// `{"multiple_of": 28}`, or `{"fixed": {"told": [1280, 720], "spans": [1280, 736]}}`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PointsConfig {
    Pixels,
    Scale(f64),
    /// Pixels of the picture as the model's own preprocessing resized it, each side to the
    /// nearest multiple of this number: 28 for Qwen2.5-VL and the models made from it.
    MultipleOf(u32),
    /// Pixels of a screen of one size, which the model has learned and keeps to whatever picture
    /// it is sent and whatever it is told: it is told its picture has the size `told`, and the
    /// whole picture, of any size and shape, is `spans` wide and high in the points it writes.
    Fixed {
        told: [u32; 2],
        spans: [u32; 2],
    },
}
