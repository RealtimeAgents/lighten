//! What models are called and cost and whether they take pictures, for the entries of the
//! configuration that do not say: a dated copy of part of the open list at models.dev, `prices.json`, which
//! `tools/prices.py` makes. The app asks models.dev for nothing itself.
//!
//! An entry is known by its provider's address and the provider's id of the model, both as they
//! are written: one the copy has no such pair for has no price, as a server on this machine, and
//! is said to have none rather than given that of a model with a similar name. A price is the
//! list's for a request of the usual kind, or as many times that as faster answers cost where the entry
//! asks for them (`faster.json`): not that of another service tier asked for in `extra`, nor the higher
//! one some providers take for a prompt of hundreds of thousands of tokens.
//!
//! What models.dev does not have is in `prices-more.json`, in the same form, from the makers' pages.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::accounts::Account;
use crate::config::{CachedPrices, Effort, KindPrices, ModelConfig, Observation, Prices, Provider};
use crate::faster::Pace;
use crate::lists::Listed;
use crate::profiles::last_part;

static LIST: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../prices.json")).expect("the shipped file reads")
});
static MORE: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../prices-more.json")).expect("the shipped file reads")
});

/// The providers of both, each with the date of its prices. A model that is in both counts as it is
/// in the first.
fn lists() -> impl Iterator<Item = (&'static ProviderList, &'static str)> {
    let dated = |list: &'static Shipped| list.providers.iter().map(|it| (it, list.date));
    dated(&LIST).chain(dated(&MORE))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    #[serde(rename = "source")]
    _source: IgnoredAny,
    date: &'static str,
    providers: Vec<ProviderList>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderList {
    #[serde(rename = "provider")]
    _provider: IgnoredAny,
    /// What the address of its API begins with, after `https://`.
    address: &'static str,
    /// By the provider's id.
    models: HashMap<&'static str, Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
    pub name: String,
    #[serde(default)]
    pub efforts: Option<Vec<Effort>>,
    /// It is talked with in a session that stays open.
    #[serde(default)]
    live: bool,
    /// The day it came out.
    #[serde(default)]
    released: Option<String>,
    input: Option<f64>,
    cached_input: Option<f64>,
    output: Option<f64>,
    input_audio: Option<f64>,
    output_audio: Option<f64>,
    input_image: Option<f64>,
    cached_audio: Option<f64>,
    cached_image: Option<f64>,
    pictures: bool,
}

/// The models the list has at the address of `account`, as if it had said so itself.
pub fn known_at(account: &Account) -> Vec<Listed> {
    let there = |provider: &&ProviderList| {
        let rest = account
            .base_url
            .split_once("://")
            .map_or("", |(_, rest)| rest);
        rest.starts_with(provider.address)
    };
    let rows = lists().map(|(provider, _)| provider).filter(there);
    let rows = rows.flat_map(|provider| &provider.models);
    let mut known: Vec<_> = rows
        .map(|(id, row)| Listed {
            id: (*id).into(),
            title: Some(row.name.clone()),
            company: None,
            pictures: Some(row.pictures),
            live: row.live,
            efforts: row.efforts.clone(),
            released: row.released.clone(),
            prices: row.prices(account.providers[0]),
        })
        .collect();
    known.sort_by(|a, b| a.id.cmp(&b.id));
    known.dedup_by(|again, first| again.id == first.id);
    known
}

/// What the list has on the model of this id, for a provider that lists it by its id alone.
pub fn known_of(id: &str) -> Option<Listed> {
    let row = Row::anywhere(id)?;
    Some(Listed {
        id: id.into(),
        title: Some(row.name.clone()),
        company: None,
        pictures: Some(row.pictures),
        live: row.live,
        efforts: row.efforts.clone(),
        released: row.released.clone(),
        prices: None,
    })
}

impl Row {
    /// The model of this id wherever it is reached: its name and how it is used are the same
    /// everywhere, unlike its price.
    pub fn anywhere(model: &str) -> Option<&'static Self> {
        static BY_ID: LazyLock<HashMap<String, &Row>> = LazyLock::new(|| {
            // Of one that is there twice the last stays: what was read at its maker's own.
            let lists = [&LIST, &MORE].into_iter().flat_map(|list| &list.providers);
            let all = lists.flat_map(|provider| &provider.models);
            all.map(|(id, row)| (last_part(id), row)).collect()
        });
        BY_ID.get(&last_part(model)).copied()
    }

    fn prices(&self, provider: Provider) -> Option<Prices> {
        let (input, output) = (self.input?, self.output?);
        // What the list has no price for costs the dearest it could.
        let flat = Prices {
            input,
            cached_input: self.cached_input.unwrap_or(input),
            output,
            kinds: None,
        };
        Some(match provider {
            // Reports how many tokens were of which kind, pictures too, and thinking as of none.
            Provider::GeminiLive => {
                let input_audio = self.input_audio.unwrap_or(input);
                let output_audio = self.output_audio.unwrap_or(output);
                let (most_in, most_out) = (input.max(input_audio), output.max(output_audio));
                Prices {
                    input: most_in,
                    cached_input: most_in,
                    output: most_out,
                    kinds: Some(KindPrices {
                        input_text: input,
                        input_image: most_in,
                        input_audio,
                        output_text: output,
                        output_audio,
                        cached: None,
                    }),
                }
            }
            // Says how many of each kind came from its cache, too. What it counts of no kind is dearest.
            Provider::OpenaiLive => {
                let input_audio = self.input_audio.unwrap_or(input);
                let output_audio = self.output_audio.unwrap_or(output);
                let input_image = self.input_image.unwrap_or(input);
                let cached = flat.cached_input;
                Prices {
                    input: input.max(input_audio).max(input_image),
                    output: output.max(output_audio),
                    kinds: Some(KindPrices {
                        input_text: input,
                        input_image,
                        input_audio,
                        output_text: output,
                        output_audio,
                        cached: Some(CachedPrices {
                            text: cached,
                            image: self.cached_image.unwrap_or(input_image),
                            audio: self.cached_audio.unwrap_or(input_audio),
                        }),
                    }),
                    ..flat
                }
            }
            // A decision writes no text: what it reads is what it costs (docs/extend/decisions.md).
            _ if provider.decides() => Prices {
                output: 0.0,
                ..flat
            },
            _ => flat,
        })
    }
}

/// Where something known of a model comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Its entry in the user's configuration.
    Entry,
    /// What the app keeps of the model's family (`models.json`).
    Family,
    /// The copy of models.dev's list or what is kept beside it, as of [`Known::list_date`].
    List,
}

/// What is known of a model besides how it is reached ([`ModelConfig::known`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Known {
    /// What it costs. None: nobody says, and the budget counts it only when the provider reports
    /// a reply's cost, as OpenRouter does; or a plan pays for it (`chatgpt`).
    pub prices: Option<Prices>,
    pub prices_from: Option<Source>,
    /// Whether it takes pictures, where that is known.
    pub pictures: Option<bool>,
    pub pictures_from: Option<Source>,
    /// The day the list it is in was made, `2026-12-22`.
    pub list_date: &'static str,
    /// Whether it is asked for faster answers; none where its provider has no such thing.
    pub faster: Option<Pace>,
    /// Whether it can be the one the user talks with in Live.
    pub live: bool,
    /// Whether it can be asked a question about the screen, and not only act or talk.
    pub answers: bool,
    /// The variable of the key it needs: the entry's own, or the one its provider's key is usually
    /// kept in ([`Provider::key_variable`]).
    pub key: Option<String>,
}

impl ModelConfig {
    /// Its row of the shipped lists, and the date of that.
    fn listed(&self) -> Option<(&'static Row, &'static str)> {
        // A plan has no price per token, whatever the same model costs elsewhere.
        if self.provider == Provider::Chatgpt {
            return None;
        }
        let (_, address) = self.base_url.split_once("://")?;
        let mut here = lists().filter(|(listed, _)| {
            let rest = address.strip_prefix(listed.address);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        here.find_map(|(provider, date)| Some((provider.models.get(self.model.as_str())?, date)))
    }

    /// Its price in the shipped copy of the list.
    pub(crate) fn listed_prices(&self) -> Option<Prices> {
        let prices = self.listed()?.0.prices(self.provider)?;
        Some(self.at_its_pace(prices))
    }

    /// What it costs, whether it takes pictures, and who says so: the entry itself before
    /// anything the app ships. And what it can be used for, and with which key.
    pub fn known(&self) -> Known {
        let own = self.prices.map(|prices| (prices, Source::Entry));
        let prices = own.or_else(|| Some((self.listed_prices()?, Source::List)));
        let shown = |observation: Observation| observation != Observation::A11yTree;
        let pictures = (self.observation)
            .map(|own| (shown(own), Source::Entry))
            .or_else(|| Some((shown(Observation::of_family(&self.model)?), Source::Family)))
            .or_else(|| Some((self.listed()?.0.pictures, Source::List)));
        Known {
            prices: prices.map(|(prices, _)| prices),
            prices_from: prices.map(|(_, from)| from),
            pictures: pictures.map(|(takes, _)| takes),
            pictures_from: pictures.map(|(_, from)| from),
            list_date: self.listed().map_or(LIST.date, |(_, date)| date),
            faster: self.pace(),
            live: self.provider.is_live(),
            answers: self.provider.answers(),
            key: (self.api_key_env.clone())
                .or_else(|| self.provider.key_variable().map(str::to_owned)),
        }
    }
}
