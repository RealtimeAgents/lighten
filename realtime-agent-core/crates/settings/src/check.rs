//! Whether a model answers: one tiny request to it, and when that is refused, why.

use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use futures_util::StreamExt;
use ra_core::ordinary;
use ra_model::{
    Account, Address, ChatGpt, Error, ErrorKind, Event, Kind, Model, ModelConfig, Part, Provider,
    Question, Questions, Request, RigModel, Role, SecretStore, Stop, Told, Trouble, Turn,
};
use ra_words::{Wording, say};
use serde::Serialize;

use crate::AppConfig;
use crate::offers::sees;

/// The account whose models are paid by a plan.
const PLAN: &str = "chatgpt";

/// A red dot on white, 64 pixels wide: some models take no smaller ones.
const PICTURE: &[u8] = include_bytes!("../picture.jpg");

/// A model that read fewer tokens than this of a request as large as a task's first was not given all
/// of it: that has about 5000, however they are counted.
const CUT: u64 = 4200;

/// What one tiny request to a model came to.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelCheck {
    /// A reply came, whole.
    pub ok: bool,
    /// From sending the request to the end of the reply, or to the failure.
    pub ms: u64,
    /// Why there was no reply, in words for the user; absent when there was one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Wording>,
    /// What kind of failure it was, for the pages to say what to do now; absent with a reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Trouble>,
    /// In how many seconds a limit that is used up is there again, where the provider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_s: Option<u64>,
    /// Of one the user adds, once it answered: whether it takes pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<bool>,
    /// It thinks before it writes, though it is told not to: its first tokens held no word.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub thinks: bool,
}

impl ModelCheck {
    fn answered(started: Instant, thinks: bool) -> Self {
        Self {
            thinks,
            ok: true,
            ms: started.elapsed().as_millis() as u64,
            reason: None,
            kind: None,
            wait_s: None,
            pictures: None,
        }
    }

    /// Of a model nobody said yet whether it takes pictures, which was `shown` one or not: one that
    /// answered only without is as good as any, and is known to take none.
    pub(crate) fn finding_pictures(self, shown: bool) -> Self {
        match self.kind {
            Some(Trouble::NoPictures) => Self {
                ok: true,
                reason: None,
                kind: None,
                pictures: Some(false),
                ..self
            },
            _ => Self {
                pictures: self.ok.then_some(shown),
                ..self
            },
        }
    }

    /// Of one that `thinks` and wrote nothing, with all the room it can have.
    pub(crate) fn thinking(self) -> Self {
        Self {
            ok: false,
            kind: Some(Trouble::Thinks),
            pictures: None,
            ..self
        }
    }

    pub fn failed(started: Instant, reason: Wording) -> Self {
        Self {
            ok: false,
            ms: started.elapsed().as_millis() as u64,
            reason: Some(reason),
            kind: Some(Trouble::Other),
            wait_s: None,
            pictures: None,
            thinks: false,
        }
    }

    /// Whether there is no money for this model: no waiting changes that, as it does a limit.
    pub fn wants_money(&self) -> bool {
        self.kind == Some(Trouble::Quota) && self.wait_s.is_none()
    }

    /// For a page: its reason in the user's language.
    pub fn shown(mut self) -> Self {
        self.reason = self.reason.map(|reason| reason.shown().into());
        self
    }

    /// A model of the user's `plan`, or one that was asked `with_key`, answered with `error`.
    fn refused(started: Instant, error: &Error, plan: bool, with_key: bool) -> Self {
        let status = error.status.map(|status| format!("HTTP {status}"));
        let reason = match (&error.message, status) {
            // The settings show the provider's message alone, and the status.
            (Some(said), Some(status)) if *said != status && error.long_wait().is_none() => {
                // What a provider says of a key it does not know names no key.
                let said = match error.status {
                    Some(401) if with_key => say!("check.key_refused", why = said),
                    _ => said.clone(),
                };
                say!("text.in_brackets", what = said, more = status)
            }
            _ => error.words(),
        };
        Self {
            kind: Some(error.trouble(plan)),
            wait_s: error.long_wait().map(|wait| wait.as_secs()),
            ..Self::failed(started, reason)
        }
    }
}

/// Asks the model called `name` in `config`, as [`check`] does.
pub fn check_model(
    config: &AppConfig,
    name: &str,
    secrets: Option<Arc<dyn SecretStore>>,
) -> ModelCheck {
    match config.models.iter().find(|model| model.name == name) {
        Some(model) => check(model, secrets),
        None => ModelCheck::failed(Instant::now(), say!("check.no_model", name = name)),
    }
}

/// Sends one request to a model that it answers with a word, with its key from the environment or,
/// for a ChatGPT model, the sign-in kept in `secrets`. A decision model is asked a question it can
/// answer. One of a server of the user's own is told as much as in the first round of a task, for what
/// its server has room for is known of no other; when it is said to take pictures it gets a small one
/// too; when that is refused it is asked once more without, and when that is as well, its server is asked
/// which models it has. Blocks until all is answered or failed, each request within the model's own
/// limits. Nothing is recorded.
pub(crate) fn check(model: &ModelConfig, secrets: Option<Arc<dyn SecretStore>>) -> ModelCheck {
    let started = Instant::now();
    let plan = match (model.provider, secrets) {
        (Provider::Chatgpt, Some(secrets)) => match ChatGpt::new(secrets, None) {
            Ok(chatgpt) => Some(chatgpt),
            Err(error) => return ModelCheck::failed(started, error.detail),
        },
        _ => None,
    };
    let made = match plan.clone() {
        Some(chatgpt) => RigModel::signed_in(model.clone(), None, chatgpt),
        None => RigModel::new(model.clone(), None),
    };
    let asked = match made {
        Ok(asked) => asked,
        Err(error) => {
            return ModelCheck {
                kind: Some(error.trouble(plan.is_some())),
                ..ModelCheck::failed(started, error.detail)
            };
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime on this thread can always be built");
    // Of an account's models it is known which take pictures.
    let own = Account::of(model).is_none() && !model.provider.decides();
    let picture = own && sees(model);
    runtime.block_on(async {
        let (mut started, mut said) = (Instant::now(), ping(&asked, own, picture).await);
        if picture && said.as_ref().is_err_and(|error| turned_down(error)) {
            let again = Instant::now();
            match ping(&asked, own, false).await {
                Ok(thinks) => {
                    let error = said.expect_err("it was turned down");
                    return ModelCheck {
                        thinks,
                        kind: Some(Trouble::NoPictures),
                        ..ModelCheck::refused(
                            started,
                            &error,
                            plan.is_some(),
                            model.api_key_env.is_some(),
                        )
                    };
                }
                // Whatever is wrong now is not the picture.
                without => (started, said) = (again, without),
            }
        }
        let error = match said {
            Ok(thinks) => return ModelCheck::answered(started, thinks),
            Err(error) => error,
        };
        let with_key = model.api_key_env.is_some();
        let tried = ModelCheck::refused(started, &error, plan.is_some(), with_key);
        if let Some(chatgpt) = &plan {
            return match has_no_plan(model, &error, chatgpt).await {
                true => ModelCheck {
                    kind: Some(Trouble::NoPlan),
                    ..tried
                },
                false => tried,
            };
        }
        // It took the request, and answers what cannot be read in this way.
        let strange = error.kind == ErrorKind::Protocol && matches!(error.status, Some(200..=299));
        match strange || turned_down(&error) {
            true => ModelCheck {
                kind: missing(model, &error).await.or(tried.kind),
                ..tried
            },
            false => tried,
        }
    })
}

/// One request with a picture or without, tiny or as `large` as a task's first, until its reply has
/// ended. Whether its tokens were used up without a word: then the model thinks first.
async fn ping(model: &RigModel, large: bool, picture: bool) -> Result<bool, Error> {
    let ok = "Reply with the one word ok.";
    let (system, text) = match large {
        true => {
            let (told, screen) = ordinary();
            (told, format!("{screen}This is no task, only a check. {ok}"))
        }
        false => (ok.into(), "ping".into()),
    };
    let mut parts = vec![Part::Text(text)];
    parts.extend(picture.then(|| Part::Jpeg(Bytes::from_static(PICTURE))));
    let mut reply = model.ask(Questions {
        evidence: parts.clone(),
        questions: vec![Question {
            name: "ping".into(),
            text: "Is this the word ping?".into(),
            kind: Kind::Predicate,
        }],
        words: Request {
            system,
            turns: vec![Turn {
                role: Role::User,
                parts,
            }],
            max_output_tokens: 16,
            effort: None,
        },
    });
    let mut wrote = false;
    while let Some(step) = reply.next().await {
        let (usage, stop) = match step? {
            Told::Event(Event::End { usage, stop, .. }) => (usage, stop),
            Told::Event(Event::Text { delta, .. }) => {
                wrote |= !delta.trim().is_empty();
                continue;
            }
            _ => continue,
        };
        // Some servers leave the beginning out without a word where there is no room for all of it.
        return match usage.map(|usage| usage.input_tokens) {
            Some(came @ 1..CUT) if large => Err(Error::new(
                ErrorKind::Refused,
                format!("its context length is too short: {came} tokens of the request were read"),
            )),
            _ => Ok(stop == Stop::Length && !wrote),
        };
    }
    Err(Error::new(ErrorKind::Protocol, say!("check.stopped")))
}

/// Whether a server that was reached, and took the key, turned the request itself down. Some answer
/// a picture they cannot read as a fault of their own; 503 says only that it is too early, as while
/// llama.cpp loads a model.
fn turned_down(error: &Error) -> bool {
    matches!(error.kind, ErrorKind::Refused | ErrorKind::Server)
        && error.status != Some(503)
        && matches!(error.trouble(false), Trouble::Other | Trouble::Busy)
}

/// Whether the ChatGPT account that a request was turned down for has no plan that is paid.
async fn has_no_plan(model: &ModelConfig, error: &Error, chatgpt: &ChatGpt) -> bool {
    let turned_down = error
        .status
        .is_some_and(|status| (400..500).contains(&status));
    let (true, Some(account)) = (turned_down, Account::find(PLAN)) else {
        return false;
    };
    let plan = account.plan(&model.base_url, chatgpt).await;
    plan.is_ok_and(|plan| plan.title.eq_ignore_ascii_case("free"))
}

/// What is wrong, by the server's own list, with a request that was turned down: there is no such model,
/// no server of models at this address at all, or it has the model and is not spoken with in this way.
/// None when it is something else.
async fn missing(model: &ModelConfig, error: &Error) -> Option<Trouble> {
    let accounts = Account::of(model).is_some();
    if accounts && model.provider != Provider::OpenaiChat && !model.provider.decides() {
        return None;
    }
    let key = model.api_key_env.as_deref().and_then(ra_model::keys::find);
    let there = Address::read(&model.base_url)?;
    let has = there.models(model.provider, key.as_deref()).await;
    match (has, error.status) {
        (Ok(there), _) if !there.contains(&model.model) => Some(Trouble::NoModel),
        (Ok(_), Some(200..=299 | 404 | 405 | 501)) if !accounts => Some(Trouble::Format),
        (Ok(_), _) => None,
        // Without a word of its own it is a page that is not there, as where `/v1` is left out.
        (Err(_), Some(404)) if error.message.as_deref() == Some("HTTP 404") => {
            Some(Trouble::Unreachable)
        }
        (Err(_), Some(404)) => Some(Trouble::NoModel),
        // Another program's port, or its page: no server of models either.
        (Err(_), Some(200..=299)) if !accounts => Some(Trouble::Unreachable),
        _ => None,
    }
}
