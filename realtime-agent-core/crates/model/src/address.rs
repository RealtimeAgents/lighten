//! Where a server of models is, as a user gives it, and which models it says it has: for whoever
//! picks one by its name.

use std::time::Duration;

use ra_words::{Wording, say};
use rig_core::providers::anthropic::wire::normalize_base_url;
use rig_reqwest::reqwest::{Client, StatusCode, Url, redirect::Policy, retry};
use serde::Deserialize;

use crate::{Provider, Trouble, servers};

/// How long a server may take to be reached, and to answer with its whole list.
const CONNECT: Duration = Duration::from_secs(3);
const ANSWER: Duration = Duration::from_secs(10);

/// `https://api.openai.com/v1`: a server's address, up to what each request adds.
#[derive(Debug, Clone, PartialEq)]
pub struct Address(Url);

/// Where Ollama is, by its address as the user has it: with the end of one of its interfaces, too.
pub(crate) fn of_ollama(address: &str) -> &str {
    let bare = address.trim_end_matches('/');
    let mut ends = ["/v1", "/api"].iter();
    ends.find_map(|end| bare.strip_suffix(end)).unwrap_or(bare)
}

/// Why a server gave no list of its models.
#[derive(Debug, Clone, PartialEq)]
pub struct NoList {
    /// `NoList` when it was reached and has none there.
    pub kind: Trouble,
    /// For the user.
    pub why: Wording,
}

impl Address {
    /// None when `text` is no web address.
    pub fn read(text: &str) -> Option<Self> {
        let url = Url::parse(text.trim()).ok()?;
        (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(Self(url))
    }

    /// An address as a user typed or pasted it, with what they left out before it, `http://` for a
    /// server near by and `https://` for another, and without what each request adds at its end. What
    /// is no address stays as it is.
    pub fn completed(text: &str) -> String {
        let text = text.trim();
        let host = text.split('/').next().unwrap_or_default();
        let whole = match text.contains("://") || !host.contains(['.', ':']) {
            true => text.to_owned(),
            false => {
                let near = Self::read(&format!("http://{text}")).is_some_and(|there| there.near());
                format!("{}://{text}", if near { "http" } else { "https" })
            }
        };
        let bare = whole.trim_end_matches('/');
        let mut added = servers::asked_for().iter();
        let without = added.find_map(|end| bare.strip_suffix(end.as_str()));
        without.map_or(whole.clone(), str::to_owned)
    }

    /// Whether both are on one server, which then takes the same key.
    pub fn same_server(&self, other: &Self) -> bool {
        self.0.origin() == other.0.origin()
    }

    /// As it goes into the configuration.
    pub fn text(&self) -> &str {
        self.0.as_str().trim_end_matches('/')
    }

    /// As the user is shown it: without the name and the password that can stand in it.
    fn shown(&self) -> String {
        let mut shown = self.0.clone();
        // An address with a host takes both.
        let _ = (shown.set_username(""), shown.set_password(None));
        shown.as_str().trim_end_matches('/').into()
    }

    /// The server alone, as the user is shown it: `api.example.com`, `10.0.0.7:8000`.
    pub fn server(&self) -> String {
        let host = self.0.host_str().unwrap_or_default();
        match self.0.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.into(),
        }
    }

    /// Whether the server is this computer.
    pub fn is_here(&self) -> bool {
        let host = self.0.host_str().unwrap_or_default();
        let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
        host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
    }

    /// Whether the server is this computer or one in the same network, which a proxy does not reach.
    pub fn near(&self) -> bool {
        let host = self.0.host_str().unwrap_or_default();
        match host.trim_matches(['[', ']']).parse() {
            Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
            Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
            // A name without a dot is `localhost`, or one that only the local network knows.
            Err(_) => !host.contains('.') || host.ends_with(".local"),
        }
    }

    /// Where the list of its models is: here, or, when there is none here, at one of the usual ends
    /// after it, which many leave out. With the address that answered, which is this one while none
    /// did; and what it answered.
    pub async fn found(
        self,
        provider: Provider,
        key: Option<&str>,
    ) -> (Self, Result<Vec<String>, NoList>) {
        let here = self.models(provider, key).await;
        let has_none = |said: &Result<_, NoList>| {
            (said.as_ref())
                .is_err_and(|no| matches!(no.kind, Trouble::NoList | Trouble::Unreachable))
        };
        let ends = servers::ends();
        let whole = ends.iter().any(|end| self.text().ends_with(end.as_str()));
        if !matches!(&here, Err(no) if no.kind == Trouble::NoList) || whole {
            return (self, here);
        }
        for end in ends {
            let there = Self::read(&format!("{}{end}", self.text())).expect("a longer path");
            let said = there.models(provider, key).await;
            if !has_none(&said) {
                return (there, said);
            }
        }
        (self, here)
    }

    fn client(&self) -> rig_reqwest::reqwest::Result<Client> {
        let mut client = Client::builder()
            .retry(retry::never())
            .redirect(Policy::none())
            .connect_timeout(CONNECT)
            .timeout(ANSWER);
        if self.near() {
            client = client.no_proxy();
        }
        client.build()
    }

    /// Whether it is Ollama, which says its version: `GET {address}/api/version`, one request. The port
    /// tells nothing: people change it, and other programs take it.
    pub async fn is_ollama(&self, key: Option<&str>) -> bool {
        #[derive(Deserialize)]
        struct Said {
            #[serde(rename = "version")]
            _version: String,
        }
        let ask = async {
            let url = format!("{}/api/version", of_ollama(self.text()));
            let mut request = self.client()?.get(url);
            if let Some(key) = key {
                request = request.bearer_auth(key);
            }
            request
                .send()
                .await?
                .error_for_status()?
                .json::<Said>()
                .await
        };
        ask.await.is_ok()
    }

    /// The names of the models it has that can be a `provider`'s, in its order: `GET
    /// {address}/models`, one request, with `key` when there is one.
    pub async fn models(
        &self,
        provider: Provider,
        key: Option<&str>,
    ) -> Result<Vec<String>, NoList> {
        #[derive(Deserialize)]
        struct List {
            data: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            id: String,
        }
        let base = match provider {
            // As its requests are sent there, whether the address ends in `/v1` or not.
            Provider::Anthropic => format!("{}/v1", normalize_base_url(self.text())),
            Provider::Ollama => format!("{}/v1", of_ollama(self.text())),
            _ => self.text().to_owned(),
        };
        let mut url = Url::parse(&format!("{base}/models")).expect("a longer path");
        if provider == Provider::OpenrouterDecisions {
            // It lists models that write text unless it is asked for others.
            url.set_query(Some("output_modalities=decisions&input_modalities=image"));
        }
        let no = |kind, why| NoList { kind, why };
        let client = self.client();
        let client = client.map_err(|e| no(Trouble::Other, e.to_string().into()))?;
        let mut request = client.get(url);
        request = match (provider, key) {
            (_, None) => request,
            (Provider::Anthropic, Some(key)) => request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            (_, Some(key)) => request.bearer_auth(key),
        };
        let address = self.shown();
        let no_list = || no(Trouble::NoList, say!("own.no_list", address = &address));
        let answer = match request.send().await {
            Ok(answer) => answer,
            Err(e) if e.is_timeout() => {
                return Err(no(Trouble::Busy, say!("own.too_slow", address = &address)));
            }
            Err(_) => {
                let why = say!("own.no_server", address = &address);
                return Err(no(Trouble::Unreachable, why));
            }
        };
        match (answer.status(), key) {
            (StatusCode::OK, _) => {}
            (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, None) => {
                return Err(no(Trouble::Key, say!("own.wants_key", address = &address)));
            }
            (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, Some(_)) => {
                return Err(no(Trouble::Key, say!("own.wrong_key", address = &address)));
            }
            (StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE, _) => {
                return Err(no(Trouble::Busy, no_list().why));
            }
            _ => return Err(no_list()),
        }
        let list: List = answer.json().await.map_err(|_| no_list())?;
        Ok(list.data.into_iter().map(|entry| entry.id).collect())
    }
}
