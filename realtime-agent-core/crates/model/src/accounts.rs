//! Where models come from, the accounts and providers there are: data, in `accounts.json`, which
//! says what each field is.

use std::sync::LazyLock;

use ra_words::Wording;
use rig_reqwest::reqwest::Url;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::config::{ModelConfig, Provider};
use crate::profiles::Published;

static ACCOUNTS: LazyLock<Vec<Account>> = LazyLock::new(|| {
    let shipped: Shipped =
        serde_json::from_str(include_str!("../accounts.json")).expect("the shipped file reads");
    shipped.accounts
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    accounts: Vec<Account>,
}

/// An account or a provider that has models.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub id: String,
    pub title: Wording,
    #[serde(default)]
    pub short: Option<String>,
    /// Who made its models, where that is one company.
    #[serde(default)]
    pub company: Option<String>,
    pub providers: Vec<Provider>,
    pub base_url: String,
    pub how: LetsIn,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub key_page: Option<String>,
    #[serde(default)]
    pub key_starts: Vec<String>,
    #[serde(default)]
    pub key_may_start: Vec<String>,
    #[serde(default)]
    pub plans_page: Option<String>,
    pub pays: Pays,
    #[serde(default)]
    pub list: Option<Lists>,
    /// How it is told how much to think, where that is not OpenAI's way.
    #[serde(default)]
    pub(crate) effort: Option<EffortIn>,
    /// What every new entry of its models has besides.
    #[serde(default)]
    pub entry: serde_json::Map<String, serde_json::Value>,
    /// Its models, by its ids, as long as it was not asked; where `prices.json` does not have it.
    #[serde(default)]
    pub models: Vec<String>,
    pub info: Wording,
    #[serde(default)]
    free_terms: Option<Published>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LetsIn {
    SignIn,
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pays {
    Plan,
    Use,
}

/// The forms in which one says itself which models it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lists {
    Openai,
    Openrouter,
    Vercel,
    Gemini,
    Anthropic,
    Chatgpt,
}

/// The fields of a Chat Completions request that say how much to think, where they are not OpenAI's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EffortIn {
    /// `reasoning.effort`, for every model.
    Reasoning,
    /// `reasoning_effort`, and `thinking.type` to have none.
    Thinking,
}

impl Account {
    /// Every one, in the order Settings has them.
    pub fn all() -> &'static [Self] {
        &ACCOUNTS
    }

    /// That of this id.
    pub fn find(id: &str) -> Option<&'static Self> {
        ACCOUNTS.iter().find(|account| account.id == id)
    }

    /// The one an entry is reached at; none for a server of the user's own.
    pub fn of(model: &ModelConfig) -> Option<&'static Self> {
        let there = server(&model.base_url)?;
        ACCOUNTS
            .iter()
            .find(|account| account.providers.contains(&model.provider) && account.has(&there))
    }

    /// Whether an entry with this address is reached there.
    pub fn is_at(&self, address: &str) -> bool {
        server(address).is_some_and(|there| self.has(&there))
    }

    /// What the user should know before a key without billing is used, by its own terms.
    pub fn free_terms(&self) -> Option<&Wording> {
        self.free_terms.as_ref().map(|terms| &terms.says)
    }

    /// `api.openai.com`.
    pub fn host(&self) -> String {
        let own = server(&self.base_url).expect("the shipped file has addresses");
        own.host_str().unwrap_or_default().into()
    }

    /// The first of its `providers` that is talked with, or of those that are not.
    pub fn provider(&self, live: bool) -> Option<Provider> {
        let mut all = self.providers.iter().copied();
        all.find(|one| one.is_live() == live)
    }

    /// Whether this server is its company's: the one a new entry gets, or one under its name, as
    /// `eu.api.openai.com` is.
    fn has(&self, there: &Url) -> bool {
        let own = server(&self.base_url).expect("the shipped file has addresses");
        let (own, there) = (own.host_str(), there.host_str());
        let before = there
            .zip(own)
            .and_then(|(there, own)| there.strip_suffix(own));
        before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
    }
}

/// The server an address is on; none for what is no address.
fn server(address: &str) -> Option<Url> {
    Url::parse(address).ok().filter(Url::has_host)
}

impl ModelConfig {
    /// Where it is reached, for the user: the name of the account or the provider, or a server's
    /// address, without the name and the password that can stand in it.
    pub fn from(&self) -> String {
        if let Some(account) = Account::of(self) {
            return account.title.shown();
        }
        if let Some(server) = server(&self.base_url) {
            let host = server.host_str().unwrap_or_default();
            let port = server.port().map(|port| format!(":{port}"));
            return format!("{host}{}", port.unwrap_or_default());
        }
        let (_, rest) = self
            .base_url
            .rsplit_once('@')
            .unwrap_or(("", &self.base_url));
        rest.split('/').next().unwrap_or_default().into()
    }
}
