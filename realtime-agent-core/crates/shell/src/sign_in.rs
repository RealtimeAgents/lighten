//! The sign-in with a ChatGPT plan, and one tiny request that tries a model
//! (docs/code/bridge.md, "Keys and the ChatGPT sign-in"). The Mac's
//! `AccountMethods.swift`.

use std::sync::{Arc, Mutex};

use ra_embed::SecretStore;
use ra_model::ChatGpt;
use ra_settings::{AppConfig, check_model};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::accounts;
use crate::bridge::{Answer, Refused, Request};
use crate::config::{fill_keys, key_typed, trying};
use crate::pages::Pages;

/// Hears the data of each `chatgpt.step` event of the pages.
pub type Tell = Arc<dyn Fn(Value) + Send + Sync>;

pub struct SignIn {
    store: Arc<dyn SecretStore>,
    tell: Tell,
    /// The one under way: dropped, it ends.
    under_way: Mutex<Option<oneshot::Sender<()>>>,
    /// Where the user enters the code.
    page: Arc<Mutex<Option<String>>>,
}

pub(crate) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime on this thread can always be built")
}

impl SignIn {
    pub fn new(store: Arc<dyn SecretStore>, tell: Tell) -> Self {
        Self {
            store,
            tell,
            under_way: Mutex::default(),
            page: Arc::default(),
        }
    }

    /// The page of the last code, for the browser.
    pub fn page(&self) -> Option<String> {
        self.page.lock().expect("no holder panics").clone()
    }

    pub fn begin(&self) {
        let (stop, stopped) = oneshot::channel();
        // Before the new one's first word: one under way is over.
        *self.under_way.lock().expect("no holder panics") = Some(stop);
        let (store, tell, page) = (self.store.clone(), self.tell.clone(), self.page.clone());
        std::thread::spawn(move || {
            let tells = tell.clone();
            let shows = move |code: ra_model::DeviceCode| {
                let uri = code.verification_uri.clone();
                *page.lock().expect("no holder panics") = Some(uri);
                tells(json!({
                    "step": "code", "code": code.user_code, "page": code.verification_uri,
                }));
            };
            let signed_in = runtime().block_on(async {
                let chatgpt = ChatGpt::new(store, None)?;
                tokio::select! {
                    done = chatgpt.sign_in(shows) => done.map(Some),
                    _ = stopped => Ok(None),
                }
            });
            match signed_in {
                Ok(Some(())) => tell(json!({"step": "signed_in"})),
                Ok(None) => {}
                Err(error) => tell(json!({
                    "step": "failed", "detail": error.detail.shown(), "kind": error.sign_in_trouble(),
                })),
            }
        });
    }

    pub fn stop(&self) {
        *self.under_way.lock().expect("no holder panics") = None;
    }

    /// Removes the sign-in, once OpenAI was asked to end it.
    pub fn sign_out(&self) -> Answer {
        self.stop();
        let done =
            runtime().block_on(async { ChatGpt::new(self.store.clone(), None)?.sign_out().await });
        match (done, self.store.load()) {
            (_, Ok(None)) => Ok(json!({})),
            (Err(error), _) => Err(Refused::failed(error.detail)),
            (Ok(why), _) => {
                let still = || say!("sign_out.still_kept");
                Err(Refused::failed(why.map_or_else(still, Wording::from)))
            }
        }
    }
}

/// `model.test`: one tiny request to the model the page means. It waits for the reply.
pub fn test_model(pages: &Pages, request: &Request) -> Answer {
    let text = pages.folder.text().map_err(Refused::failed)?;
    let (account, name) = (request.text("account"), request.text("model"));
    let main = pages.main();
    let main = main.as_ref().map(|main| main.name.as_str());
    let (config, name) = accounts::to_test(text, account, name, main)?;
    fill_keys(&config, &*pages.keys).map_err(Refused::failed)?;
    let config = AppConfig::of(config, &pages.folder.config()).map_err(Refused::failed)?;
    let mut tried = json!(check_model(&config, &name, Some(pages.sign_in.clone())).shown());
    tried["model"] = json!(name);
    Ok(tried)
}

/// `keys.check`: the same tiny request to the provider's usual model with a key that is not kept yet,
/// or to the one for a key without money.
pub fn check_key(pages: &Pages, request: &Request) -> Answer {
    let key = key_typed(request.text("key"));
    if key.is_empty() {
        return Err(Refused::invalid(say!("page.key_empty")));
    }
    let provider = request.text("provider").unwrap_or_default();
    let text = pages.folder.text().map_err(Refused::failed)?;
    let ask = |config, name: &str| {
        let config = AppConfig::of(config, &pages.folder.config()).map_err(Refused::failed)?;
        Ok(check_model(&config, name, None))
    };
    trying(&key, |variable| {
        accounts::try_key(&text, provider, variable, ask)
    })
}
