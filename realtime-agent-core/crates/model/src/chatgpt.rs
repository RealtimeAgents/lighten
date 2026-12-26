//! Signing in with a ChatGPT plan instead of a key: rig's device-code sign-in, kept in a store the
//! shell provides (on a Mac the login keychain), and refreshed through rig when it expires.

use std::sync::Arc;
use std::time::Duration;

use http::{Request, Response};
use ra_words::{Wording, say};
use rig_core::error::BoxError;
use rig_core::http_client::{self, BoxedStream, HttpClientExt, RequestBody};
use rig_core::providers::auth::{AuthError, DeviceCodeHandler, TokenStore};
use rig_core::providers::chatgpt::auth::{AuthSource, Authenticator, SignedOut};
use rig_core::wasm_compat::{WasmBoxedFuture, WasmCompatSend};
use rig_reqwest::ReqwestClient;

use crate::record::unreached;
use crate::said;
use crate::{Error, ErrorKind};

/// Where a sign-in is kept between runs: one item, such as an entry in the macOS login keychain.
/// It is called from the model's own threads.
pub trait SecretStore: Send + Sync {
    /// What is kept, or `None` when nothing is.
    fn load(&self) -> Result<Option<String>, String>;
    /// Keeps `value` in place of what was kept.
    fn save(&self, value: &str) -> Result<(), String>;
    /// Removes what is kept; removing nothing succeeds.
    fn delete(&self) -> Result<(), String>;
}

/// What a device-code sign-in asks of the user: to enter `user_code` on the page at
/// `verification_uri`, on any device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
}

/// A ChatGPT plan's sign-in, kept in a [`SecretStore`]. Clones share the store, the token held in
/// memory and the lock a refresh holds.
#[derive(Clone)]
pub struct ChatGpt {
    auth: Authenticator,
    http: SignInServer,
    store: Arc<dyn SecretStore>,
    /// How long a sign-in waits for the user to enter its code.
    waits: Duration,
}

/// A code is good for 15 minutes; a moment before, so that the user hears of it from here.
const CODE_LASTS: Duration = Duration::from_secs(15 * 60 - 5);
/// The host of every address rig's ChatGPT sign-in sends to.
const OPENAI_SIGN_IN: &str = "auth.openai.com";

fn refused(detail: impl Into<Wording>) -> Error {
    Error::new(ErrorKind::Refused, detail)
}

impl ChatGpt {
    /// The sign-in kept in `store`. Signing in, refreshing and signing out go to OpenAI, or to
    /// `sign_in_server` in its place: the scheme, host and port of a server on this machine that
    /// stands in for OpenAI's, such as a test's.
    pub fn new(store: Arc<dyn SecretStore>, sign_in_server: Option<&str>) -> Result<Self, Error> {
        let stand_in = match sign_in_server {
            None => None,
            Some(url) => {
                let uri: http::Uri = url
                    .parse()
                    .map_err(|_| refused(format!("the sign-in server {url} is not a URL")))?;
                let (Some(scheme), Some(authority)) = (uri.scheme(), uri.authority()) else {
                    return Err(refused(format!(
                        "the sign-in server {url} names no scheme and host"
                    )));
                };
                Some((scheme.clone(), authority.clone()))
            }
        };
        // As for the models: nothing is resent or redirected by the client itself. A sign-out
        // must end even when the revocation is never answered, so a request may take 30 s.
        let mut builder = rig_reqwest::reqwest::Client::builder()
            .retry(rig_reqwest::reqwest::retry::never())
            .redirect(rig_reqwest::reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30));
        // A server on this machine is reached directly, past any proxy the environment names.
        if stand_in.is_some() {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|error| refused(format!("the HTTP client could not be built: {error}")))?;
        // No device flow starts by itself: a model whose sign-in is gone fails and says so; only
        // `sign_in` asks the user.
        let auth = Authenticator::new(
            AuthSource::OAuth,
            Kept(store.clone()),
            DeviceCodeHandler::default(),
            false,
        );
        Ok(Self {
            auth,
            http: SignInServer {
                client: ReqwestClient::from(client),
                stand_in,
            },
            store,
            waits: CODE_LASTS,
        })
    }

    /// With another time for the code to be entered in: a test's.
    pub fn waiting(self, waits: Duration) -> Self {
        Self { waits, ..self }
    }

    /// Signs in with a device code, whatever is kept: `show` is given the code and the page to
    /// enter it at, once, before the sign-in starts waiting for the user. It waits as long as the code
    /// is good, up to 15 minutes, and then fails with [`ErrorKind::Timeout`]; once the user has
    /// entered the code, the sign-in is kept in the store. Dropping the future stops waiting.
    pub async fn sign_in(
        &self,
        show: impl Fn(DeviceCode) + Send + Sync + 'static,
    ) -> Result<(), Error> {
        let auth = self
            .auth
            .clone()
            .with_device_code_handler(DeviceCodeHandler::new(move |prompt| {
                show(DeviceCode {
                    user_code: prompt.user_code,
                    verification_uri: prompt.verification_uri,
                })
            }));
        let signed_in = auth.sign_in_with_device_code(&self.http);
        match tokio::time::timeout(self.waits, signed_in).await {
            Ok(done) => done
                .map(drop)
                .map_err(|error| failure("sign_in.failed", error)),
            Err(_) => Err(Error::new(ErrorKind::Timeout, say!("sign_in.expired"))),
        }
    }

    /// Signs out: OpenAI is asked to revoke the kept tokens, then they are removed from the store,
    /// whether or not it confirmed. `Ok(None)` when it did, or nothing was kept; `Ok(Some(why))`
    /// when the sign-in is gone here but OpenAI did not confirm.
    pub async fn sign_out(&self) -> Result<Option<String>, Error> {
        let signed_out = self
            .auth
            .sign_out(&self.http)
            .await
            .map_err(|error| failure("sign_out.failed", error))?;
        Ok(match signed_out {
            SignedOut::NotSignedIn | SignedOut::Forgotten { revoked: Ok(()) } => None,
            SignedOut::Forgotten { revoked: Err(why) } => Some(why),
        })
    }

    /// Whether a sign-in is kept.
    pub(crate) fn is_signed_in(&self) -> Result<bool, Error> {
        self.store
            .load()
            .map(|kept| kept.is_some())
            .map_err(|why| refused(say!("sign_in.unread", why = why)))
    }

    /// The access token to send now and the ChatGPT account it belongs to: the one in memory
    /// while it lasts, else the kept one, refreshed when it has expired.
    pub(crate) async fn credential(&self) -> Result<(String, Option<String>), Error> {
        match self.auth.auth_context(&self.http).await {
            Ok(context) => Ok((context.api_key.expose().to_owned(), context.account_id)),
            // What rig says when nothing usable is kept and it may not ask the user.
            Err(AuthError::Message(why)) => Err(Error::new(
                ErrorKind::SignedOut,
                say!("sign_in.gone", why = why),
            )),
            Err(error) => Err(failure("sign_in.not_refreshed", error)),
        }
    }
}

/// A sign-in failure as the models' errors name failures: by the sign-in server's status, else
/// by what went wrong. `what` failed, as the words of that key say.
fn failure(what: &str, error: AuthError) -> Error {
    let because = |why: &str| say!(what, why = why);
    let reply = match &error {
        AuthError::Http(reply) | AuthError::Reply { source: reply, .. } => Some(reply),
        _ => None,
    };
    let refusal = reply.and_then(|reply| reply.non_success_status());
    let (wait, message) = reply
        .zip(refusal)
        .map(|(reply, status)| {
            let headers = reply.non_success_headers().cloned().unwrap_or_default();
            let body = reply.non_success_body().unwrap_or_default();
            // There is no key to hide: the sign-in's tokens are rig's, as in the detail.
            said::response("", status, headers, body)
        })
        .unzip();
    let status = refusal.map(|status| status.as_u16());
    let kind = match (status, &error) {
        (Some(429), _) => ErrorKind::RateLimited,
        (Some(status), _) if status >= 500 => ErrorKind::Server,
        (Some(_), _) => ErrorKind::Refused,
        (None, AuthError::Http(error)) if unreached(error) => ErrorKind::Unreachable,
        (None, AuthError::Http(_)) => ErrorKind::Network,
        (None, AuthError::Json(_)) => ErrorKind::Protocol,
        (None, _) => ErrorKind::Refused,
    };
    Error {
        kind,
        detail: {
            let room = 400 - because("").chars().count();
            because(&error.to_string().chars().take(room).collect::<String>())
        },
        status,
        wait: wait.flatten(),
        message: message.map(|message| because(&message)),
    }
}

/// rig's token store over the shell's: the one record rig keeps, under the key `chatgpt`.
struct Kept(Arc<dyn SecretStore>);

impl TokenStore for Kept {
    fn load<'a>(&'a self, _key: &'a str) -> WasmBoxedFuture<'a, Result<Option<String>, BoxError>> {
        let loaded = self.0.load().map_err(BoxError::from);
        Box::pin(async move { loaded })
    }

    fn save<'a>(
        &'a self,
        _key: &'a str,
        record: &'a str,
    ) -> WasmBoxedFuture<'a, Result<(), BoxError>> {
        let saved = self.0.save(record).map_err(BoxError::from);
        Box::pin(async move { saved })
    }

    fn delete<'a>(&'a self, _key: &'a str) -> WasmBoxedFuture<'a, Result<(), BoxError>> {
        let deleted = self.0.delete().map_err(BoxError::from);
        Box::pin(async move { deleted })
    }
}

/// Where it is asked, again and again, whether the user has entered the code.
const ENTERED: &str = "/deviceauth/token";
/// So long after a line that broke it is asked again.
const ASKS_AGAIN: Duration = Duration::from_secs(3);

/// The client for the sign-in server: rig names OpenAI's addresses itself, so a request for one
/// goes to the stand-in instead when there is one. A line that breaks while the user enters the code, as
/// when a VPN is turned on for that page, does not end the sign-in: the code stays good, and it is asked
/// again until the time for it is over.
#[derive(Clone)]
struct SignInServer {
    client: ReqwestClient,
    stand_in: Option<(http::uri::Scheme, http::uri::Authority)>,
}

impl HttpClientExt for SignInServer {
    fn send(
        &self,
        mut req: Request<RequestBody>,
    ) -> impl Future<Output = http_client::Result<Response<BoxedStream>>> + WasmCompatSend + 'static
    {
        if let Some((scheme, authority)) = &self.stand_in
            && req.uri().host() == Some(OPENAI_SIGN_IN)
        {
            let mut parts = req.uri().clone().into_parts();
            parts.scheme = Some(scheme.clone());
            parts.authority = Some(authority.clone());
            *req.uri_mut() = http::Uri::from_parts(parts)
                .expect("a URI's own path with another scheme and authority is a URI");
        }
        let client = self.client.clone();
        async move {
            let (parts, body) = req.into_parts();
            let RequestBody::Bytes(body) = body else {
                return client.send(Request::from_parts(parts, body)).await;
            };
            loop {
                let req = Request::from_parts(parts.clone(), RequestBody::Bytes(body.clone()));
                match client.send(req).await {
                    Err(error)
                        if error.non_success_status().is_none()
                            && parts.uri.path().ends_with(ENTERED) =>
                    {
                        tokio::time::sleep(ASKS_AGAIN).await;
                    }
                    done => return done,
                }
            }
        }
    }
}
