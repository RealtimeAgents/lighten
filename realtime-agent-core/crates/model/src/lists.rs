//! Which models an account or a provider has, asked of itself, each in its own form
//! ([`Account::list`]); and how much is left of a plan. For whoever picks one, never for a task.

use std::time::Duration;

use ra_words::{Wording, say};
use rig_reqwest::reqwest::{Client, RequestBuilder, redirect::Policy, retry};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::accounts::{Account, Lists};
use crate::chatgpt::ChatGpt;
use crate::config::{Effort, Prices};

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(20);

/// A model as its provider lists it. What that does not say is not there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    /// The provider's id.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Who made it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    /// Whether it takes pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<bool>,
    /// The user can talk with it in a session that stays open.
    pub live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efforts: Option<Vec<Effort>>,
    /// The day it came out, `2026-10-26`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices: Option<Prices>,
}

/// What is left of a plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// What it is called, as its provider says it: `pro`.
    pub title: String,
    /// Of its longest window, from 0 to 1, and how many days that has.
    pub left: f64,
    pub days: u32,
}

/// What an account lets one in with.
pub enum With<'a> {
    Nothing,
    Key(&'a str),
    SignIn(&'a ChatGpt),
}

impl Account {
    /// The models it says it has, in its order. One request. The error is for the user. `base_url`:
    /// where it is, but for a test.
    pub async fn models(&self, base_url: &str, with: With<'_>) -> Result<Vec<Listed>, Wording> {
        let list = self.list.expect("one that lists its models was asked");
        let base = base_url.trim_end_matches('/');
        let address = match list {
            Lists::Openai | Lists::Openrouter | Lists::Vercel => format!("{base}/models"),
            Lists::Anthropic => format!("{base}/v1/models?limit=1000"),
            Lists::Gemini => format!("{base}/v1beta/models?pageSize=1000"),
            // It leaves out what a client of this version of theirs could not use.
            Lists::Chatgpt => format!("{base}/models?client_version=1.0.0"),
        };
        let client = client()?;
        let mut request = client.get(address);
        request = match (list, with) {
            (Lists::Anthropic, With::Key(key)) => request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            (Lists::Gemini, With::Key(key)) => request.header("x-goog-api-key", key),
            (_, With::Key(key)) => request.bearer_auth(key),
            (_, With::SignIn(chatgpt)) => signed(request, chatgpt).await?,
            (_, With::Nothing) => request,
        };
        let answer = self.answer(request).await?;
        let all = answer["data"].as_array().or(answer["models"].as_array());
        let all = all.ok_or_else(|| say!("source.no_list", title = &self.title))?;
        Ok(all.iter().filter_map(|one| listed(list, one)).collect())
    }

    /// How much is left of the plan of a ChatGPT account.
    pub async fn plan(&self, base_url: &str, chatgpt: &ChatGpt) -> Result<Plan, Wording> {
        #[derive(Deserialize)]
        struct Usage {
            plan_type: String,
            rate_limit: Option<Limits>,
        }
        #[derive(Deserialize)]
        struct Limits {
            primary_window: Option<Window>,
            secondary_window: Option<Window>,
        }
        #[derive(Deserialize)]
        struct Window {
            used_percent: f64,
            limit_window_seconds: u64,
        }
        let base = base_url.trim_end_matches('/').trim_end_matches("/codex");
        let request = client()?.get(format!("{base}/wham/usage"));
        let answer = self.answer(signed(request, chatgpt).await?).await?;
        let no_list = || say!("source.no_list", title = &self.title);
        let usage: Usage = serde_json::from_value(answer).map_err(|_| no_list())?;
        let windows = usage.rate_limit.into_iter();
        let windows = windows.flat_map(|limits| [limits.primary_window, limits.secondary_window]);
        let longest = windows
            .flatten()
            .max_by_key(|window| window.limit_window_seconds);
        let longest = longest.ok_or_else(no_list)?;
        Ok(Plan {
            title: usage.plan_type,
            left: (1.0 - longest.used_percent / 100.0).clamp(0.0, 1.0),
            days: (longest.limit_window_seconds / 86_400) as u32,
        })
    }

    async fn answer(&self, request: RequestBuilder) -> Result<Value, Wording> {
        let away = |why: String| say!("source.away", title = &self.title, why = why);
        let answer = request.send().await;
        let answer = answer.map_err(|error| away(error.without_url().to_string()))?;
        match answer.status().as_u16() {
            200 => {}
            401 | 403 => return Err(say!("source.refused", title = &self.title)),
            status => return Err(away(format!("HTTP {status}"))),
        }
        let answer = answer.json().await;
        answer.map_err(|_| say!("source.no_list", title = &self.title))
    }
}

fn client() -> Result<Client, Wording> {
    let client = Client::builder()
        .retry(retry::never())
        .redirect(Policy::none())
        .connect_timeout(CONNECT)
        .timeout(ANSWER);
    client.build().map_err(|error| error.to_string().into())
}

async fn signed(request: RequestBuilder, chatgpt: &ChatGpt) -> Result<RequestBuilder, Wording> {
    let (token, account) = chatgpt.credential().await.map_err(|error| error.words())?;
    let request = request.bearer_auth(token);
    Ok(match account {
        Some(account) => request.header("chatgpt-account-id", account),
        None => request,
    })
}

/// One of a list, when it is a model that can be picked.
fn listed(list: Lists, one: &Value) -> Option<Listed> {
    let text = |name: &str| one[name].as_str().map(str::to_owned);
    let words = |value: &Value| -> Vec<String> {
        let all = value.as_array().into_iter().flatten();
        all.filter_map(|one| one.as_str().map(str::to_owned))
            .collect()
    };
    // Dollars a token, as text.
    let price = |name: &str| {
        let price = one["pricing"][name].as_str()?.parse::<f64>().ok()?;
        (price >= 0.0).then_some(price * 1e6)
    };
    let prices = |input: &str, cached: &str, output: &str| {
        let (input, output) = price(input).zip(price(output))?;
        Some(Prices {
            input,
            cached_input: price(cached).unwrap_or(input),
            output,
            kinds: None,
        })
    };
    let sees = |kinds: &Value| words(kinds).contains(&"image".into());
    Some(match list {
        Lists::Openai => Listed {
            id: text("id")?,
            // DeepSeek says it, OpenAI does not.
            pictures: (one["input_modalities"].is_array()).then(|| sees(&one["input_modalities"])),
            ..Listed::default()
        },
        Lists::Vercel => {
            let id = text("id")?;
            let writes = words(&one["modalities"]["output"]).contains(&"text".into());
            // Those of its batches are answered hours later.
            if one["type"] != "language" || !writes || id.ends_with("-batch") {
                return None;
            }
            let options = one["reasoning_options"].as_array().into_iter().flatten();
            let mut levels = options.filter(|option| option["type"] == "effort");
            let levels = levels.next().map(|option| {
                let levels = option["values"].as_array().into_iter().flatten();
                levels
                    .filter_map(|level| serde_json::from_value(level.clone()).ok())
                    .collect()
            });
            Listed {
                id,
                title: text("name"),
                pictures: Some(sees(&one["modalities"]["input"])),
                efforts: levels,
                prices: prices("input", "input_cache_read", "output"),
                ..Listed::default()
            }
        }
        Lists::Anthropic => Listed {
            id: text("id")?,
            title: text("display_name"),
            ..Listed::default()
        },
        Lists::Openrouter => {
            let about = &one["architecture"];
            if !words(&about["output_modalities"]).contains(&"text".into()) {
                return None;
            }
            // `Company: Model`.
            let name = text("name").unwrap_or_default();
            let (company, title) = name.split_once(": ").unwrap_or(("", &name));
            let some = |words: &str| Some(words.to_owned()).filter(|words| !words.is_empty());
            Listed {
                id: text("id")?,
                title: some(title.trim_end_matches(" (latest)")),
                company: some(company),
                pictures: Some(sees(&about["input_modalities"])),
                prices: prices("prompt", "input_cache_read", "completion"),
                ..Listed::default()
            }
        }
        Lists::Gemini => {
            let ways = words(&one["supportedGenerationMethods"]);
            let live = ways.contains(&"bidiGenerateContent".into());
            if !live && !ways.contains(&"generateContent".into()) {
                return None;
            }
            Listed {
                id: text("name")?.trim_start_matches("models/").into(),
                title: text("displayName"),
                live,
                ..Listed::default()
            }
        }
        Lists::Chatgpt => {
            if one["visibility"] == "hide" {
                return None;
            }
            let levels = one["supported_reasoning_levels"].as_array();
            let levels = levels.map(|levels| {
                let levels = levels.iter().map(|level| level["effort"].clone());
                levels
                    .filter_map(|level| serde_json::from_value(level).ok())
                    .collect()
            });
            let takes = one["input_modalities"].as_array();
            Listed {
                id: text("slug")?,
                title: text("display_name"),
                pictures: Some(takes.is_none_or(|takes| takes.contains(&"image".into()))),
                efforts: levels,
                ..Listed::default()
            }
        }
    })
}
