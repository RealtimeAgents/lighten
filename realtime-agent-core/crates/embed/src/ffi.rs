//! The C side of the boundary: see `include/ra_embed.h`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use bytes::Bytes;
use ra_core::broke::{Broke, Faults, caught};
use ra_model::{ChatGpt, SecretStore};
use ra_protocol::Hello;
use ra_protocol::app_files::{self, AppFile};
use ra_settings::{AppConfig, ModelCheck, check_model};
use ra_words::{Wording, say};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::{Embedded, ShellCommand, ShellEvent};

pub type RaCommandFn = extern "C" fn(context: *mut c_void, json: *const u8, len: usize);

/// Every call from the other language goes through here: a panic would end its whole app on the way
/// out. `failed` is what the function returns then, of the reason in words for the user. What panics
/// in the work for a session is caught before, and ends that ([`Embedded::event`]).
pub fn border<T>(failed: impl FnOnce(Wording) -> T, work: impl FnOnce() -> T) -> T {
    let why = |broke: Broke| say!("system.fault", why = broke.to_string());
    caught(work).unwrap_or_else(|broke| failed(why(broke)))
}

/// Reads or changes how the models of a configuration file work together, and the user's own models
/// in it, without opening any model, store or session. The request carries no key.
///
/// # Safety
/// The JSON pointer is valid for len bytes. Free the return value with ra_string_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_team_settings(pointer: *const u8, len: usize) -> *mut c_char {
    let failed = |error: &str| c_string(&serde_json::json!({"error": error}).to_string());
    border(
        |why| failed(&why.shown()),
        || {
            // SAFETY: the caller supplies a valid slice for this call.
            let data = unsafe { bytes(pointer, len) };
            match ra_settings::settings(data) {
                Ok(result) => c_string(&serde_json::json!({"result": result}).to_string()),
                Err(error) => failed(&error),
            }
        },
    )
}

/// # Safety
/// As the header says for `ra_use_sign_in`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_use_sign_in(secrets: *const RaSecretStore) {
    border(drop, || {
        // SAFETY: the caller's promise: a store that lives as long as the process.
        if let Some(secrets) = unsafe { secrets.as_ref() } {
            ra_settings::use_sign_in(Arc::new(*secrets));
        }
    });
}

/// # Safety
/// As the header says for `ra_check_model`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_check_model(
    config_json: *const u8,
    config_len: usize,
    model: *const c_char,
    secrets: *const RaSecretStore,
) -> *mut c_char {
    let started = Instant::now();
    let failed = |why| ModelCheck::failed(started, why);
    let check = border(failed, || {
        // SAFETY: the caller's promise: `config_json` holds `config_len` bytes, `model` is a
        // NUL-terminated string, `secrets` is NULL or a store that lives through the call.
        let (bytes, name, secrets) = unsafe {
            (
                std::slice::from_raw_parts(config_json, config_len),
                CStr::from_ptr(model).to_string_lossy().into_owned(),
                secrets.as_ref().copied(),
            )
        };
        match AppConfig::parse(bytes) {
            Ok(config) => check_model(
                &config,
                &name,
                secrets.map(|store| Arc::new(store) as Arc<dyn SecretStore>),
            ),
            Err(error) => failed(say!("start.unread", why = error)),
        }
    });
    c_string(&serde_json::to_string(&check.shown()).expect("a check is plain JSON"))
}

/// What the header calls `ra_session`.
pub struct RaSession(Embedded);

impl RaSession {
    /// Where what breaks in the work for it is heard.
    pub fn faults(&self) -> &Faults {
        self.0.faults()
    }
}

/// The shell's callback and the pointer it wants back. The header says it is called from the
/// library's threads, so the shell has made whatever is behind the pointer safe for that.
struct Callback {
    function: RaCommandFn,
    context: *mut c_void,
}

unsafe impl Send for Callback {}
unsafe impl Sync for Callback {}

impl Callback {
    fn call(&self, command: ShellCommand) {
        let json = command.json();
        (self.function)(self.context, json.as_ptr(), json.len());
    }
}

/// # Safety
/// The pointer is valid for `len` bytes, or `len` is 0.
pub unsafe fn bytes<'a>(pointer: *const u8, len: usize) -> &'a [u8] {
    if pointer.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: the caller's promise.
        unsafe { std::slice::from_raw_parts(pointer, len) }
    }
}

/// What the header calls `ra_secret_store`: the shell's store for one secret, the ChatGPT
/// sign-in.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RaSecretStore {
    pub context: *mut c_void,
    pub load: extern "C" fn(
        context: *mut c_void,
        out: *mut c_void,
        found: extern "C" fn(out: *mut c_void, value: *const u8, len: usize),
    ) -> bool,
    pub save: extern "C" fn(context: *mut c_void, value: *const u8, len: usize) -> bool,
    pub remove: extern "C" fn(context: *mut c_void) -> bool,
}

// The header says the store is called from the library's threads, so the shell has made it safe
// for that.
unsafe impl Send for RaSecretStore {}
unsafe impl Sync for RaSecretStore {}

impl SecretStore for RaSecretStore {
    fn load(&self) -> Result<Option<String>, String> {
        extern "C" fn found(out: *mut c_void, value: *const u8, len: usize) {
            // SAFETY: `out` is the `Option` below, alive for the whole call to `load`, and the
            // shell promises `value` is valid for `len` bytes during this call.
            unsafe { *(out as *mut Option<Vec<u8>>) = Some(bytes(value, len).to_vec()) };
        }
        let mut kept: Option<Vec<u8>> = None;
        if !(self.load)(self.context, &mut kept as *mut _ as *mut c_void, found) {
            return Err("the shell's secret store could not be read".into());
        }
        kept.map(|bytes| {
            String::from_utf8(bytes).map_err(|_| "the shell's secret store holds no text".into())
        })
        .transpose()
    }

    fn save(&self, value: &str) -> Result<(), String> {
        if (self.save)(self.context, value.as_ptr(), value.len()) {
            Ok(())
        } else {
            Err("the shell's secret store refused to keep the sign-in".into())
        }
    }

    fn delete(&self) -> Result<(), String> {
        if (self.remove)(self.context) {
            Ok(())
        } else {
            Err("the shell's secret store refused to remove the sign-in".into())
        }
    }
}

fn start(
    config: &[u8],
    hello: &[u8],
    now_us: u64,
    secrets: Option<RaSecretStore>,
    callback: Callback,
) -> Result<Embedded, Wording> {
    let config = AppConfig::parse(config).map_err(|error| say!("start.unread", why = error))?;
    let hello: Hello = serde_json::from_slice(hello)
        .map_err(|error| format!("the hello does not read: {error}"))?;
    Embedded::start(
        config.of_the_user(),
        secrets.map(|secrets| Arc::new(secrets) as Arc<dyn SecretStore>),
        hello,
        now_us,
        Box::new(move |command| callback.call(command)),
    )
}

/// `text` as a C string for the caller to free with [`ra_string_free`].
pub fn c_string(text: &str) -> *mut c_char {
    CString::new(text.replace('\0', " "))
        .expect("no NUL is left")
        .into_raw()
}

/// Null, and why in `error`.
///
/// # Safety
/// `error` is null or points to a pointer that can be written.
pub(crate) unsafe fn nothing<T>(error: *mut *mut c_char, why: &Wording) -> *mut T {
    if !error.is_null() {
        // SAFETY: `error` is not null, and the caller promises it can be written.
        unsafe { *error = c_string(&why.shown()) };
    }
    std::ptr::null_mut()
}

/// # Safety
/// As the header says: the two JSON pointers are valid for their lengths, `secrets` is null or
/// points to a store, `error` is null or points to a pointer that can be written, and `context`
/// may be used from other threads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_start(
    config_json: *const u8,
    config_len: usize,
    hello_json: *const u8,
    hello_len: usize,
    now_us: u64,
    secrets: *const RaSecretStore,
    command: RaCommandFn,
    context: *mut c_void,
    error: *mut *mut c_char,
) -> *mut RaSession {
    // SAFETY: the caller's promise about `error`.
    let failed = |reason: Wording| unsafe { nothing(error, &reason) };
    border(failed, || {
        // SAFETY: the caller's promise about the pointers.
        let (config, hello, secrets) = unsafe {
            (
                bytes(config_json, config_len),
                bytes(hello_json, hello_len),
                secrets.as_ref().copied(),
            )
        };
        let callback = Callback {
            function: command,
            context,
        };
        match start(config, hello, now_us, secrets, callback) {
            Ok(embedded) => Box::into_raw(Box::new(RaSession(embedded))),
            Err(reason) => failed(reason),
        }
    })
}

/// # Safety
/// `session` came from [`ra_start`] and was not stopped; the pointers are valid for their
/// lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_event(
    session: *mut RaSession,
    json: *const u8,
    json_len: usize,
    block: *const u8,
    block_len: usize,
) -> bool {
    border(
        |_| false,
        || {
            // SAFETY: the caller's promise.
            let (session, json, block) =
                unsafe { (&*session, bytes(json, json_len), bytes(block, block_len)) };
            match serde_json::from_slice::<ShellEvent>(json) {
                Ok(event) => {
                    session.0.event(event, Bytes::copy_from_slice(block));
                    true
                }
                Err(_) => false,
            }
        },
    )
}

/// # Safety
/// `session` came from [`ra_start`] and was not stopped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_now_us(session: *const RaSession) -> u64 {
    // SAFETY: the caller's promise.
    border(|_| 0, || unsafe { &*session }.0.now_us())
}

/// # Safety
/// `session` came from [`ra_start`] and was not stopped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_records_file(session: *const RaSession) -> *mut c_char {
    border(
        |_| std::ptr::null_mut(),
        // SAFETY: the caller's promise.
        || match unsafe { &*session }.0.records_file() {
            None => std::ptr::null_mut(),
            Some(path) => {
                let path = path
                    .to_str()
                    .expect("the path is made from the configuration's JSON text");
                CString::new(path).expect("a path holds no NUL").into_raw()
            }
        },
    )
}

/// # Safety
/// `session` came from [`ra_start`]; it is not used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_stop(session: *mut RaSession) {
    border(drop, || {
        if !session.is_null() {
            // SAFETY: the caller's promise; taking the box back frees it at the end of the call.
            let mut session = unsafe { Box::from_raw(session) };
            session.0.stop();
        }
    });
}

pub type RaSignInFn = extern "C" fn(context: *mut c_void, json: *const u8, len: usize);

/// What the header calls `ra_sign_in`: a sign-in on a thread of its own.
pub struct RaSignIn {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// What a sign-in tells the shell, in the order it happens.
#[derive(Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum SignInStep {
    Code {
        user_code: String,
        verification_uri: String,
    },
    SignedIn,
    Failed {
        detail: String,
        kind: ra_model::Trouble,
    },
}

/// The shell's progress callback and the pointer it wants back, used from the sign-in's thread
/// as the header allows.
struct Progress {
    function: RaSignInFn,
    context: *mut c_void,
}

unsafe impl Send for Progress {}
unsafe impl Sync for Progress {}

impl Progress {
    fn tell(&self, step: &SignInStep) {
        let json = serde_json::to_vec(step).expect("a step is plain JSON");
        (self.function)(self.context, json.as_ptr(), json.len());
    }
}

/// # Safety
/// `server` is null or a NUL-terminated string.
unsafe fn sign_in_server(server: *const c_char) -> Option<String> {
    // SAFETY: the caller's promise.
    (!server.is_null()).then(|| {
        unsafe { CStr::from_ptr(server) }
            .to_string_lossy()
            .into_owned()
    })
}

fn sign_in(
    secrets: RaSecretStore,
    server: Option<String>,
    progress: Progress,
    stopped: oneshot::Receiver<()>,
) {
    let progress = Arc::new(progress);
    let shown = progress.clone();
    let signs_in = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| not_started(error.to_string()))
            .and_then(|runtime| {
                runtime.block_on(async {
                    let chatgpt = ChatGpt::new(Arc::new(secrets), server.as_deref())?;
                    let signing_in = chatgpt.sign_in(move |code| {
                        shown.tell(&SignInStep::Code {
                            user_code: code.user_code,
                            verification_uri: code.verification_uri,
                        })
                    });
                    tokio::select! {
                        signed_in = signing_in => {
                            signed_in.map(Some)
                        }
                        // Stopped, or the handle let go of: the shell hears nothing more.
                        _ = stopped => Ok(None),
                    }
                })
            })
    };
    match border(|why| Err(not_started(why)), signs_in) {
        Ok(Some(())) => progress.tell(&SignInStep::SignedIn),
        Ok(None) => {}
        Err(error) => progress.tell(&SignInStep::Failed {
            detail: error.detail.shown(),
            kind: error.sign_in_trouble(),
        }),
    }
}

fn not_started(why: impl Into<Wording>) -> ra_model::Error {
    let why = say!("sign_in.not_started", why = why);
    ra_model::Error::new(ra_model::ErrorKind::Refused, why)
}

/// # Safety
/// As the header says: `secrets` points to a store, `server` is null or a NUL-terminated string,
/// and `context` may be used from another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_chatgpt_sign_in(
    secrets: *const RaSecretStore,
    server: *const c_char,
    progress: RaSignInFn,
    context: *mut c_void,
) -> *mut RaSignIn {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise about both pointers.
            let (secrets, server) = unsafe { (*secrets, sign_in_server(server)) };
            let progress = Progress {
                function: progress,
                context,
            };
            let (stop, stopped) = oneshot::channel();
            match std::thread::Builder::new()
                .name("ra-sign-in".into())
                .spawn(move || sign_in(secrets, server, progress, stopped))
            {
                Ok(thread) => Box::into_raw(Box::new(RaSignIn {
                    stop: Some(stop),
                    thread: Some(thread),
                })),
                Err(_) => std::ptr::null_mut(),
            }
        },
    )
}

/// # Safety
/// `sign_in` came from [`ra_chatgpt_sign_in`]; it is not used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_sign_in_stop(sign_in: *mut RaSignIn) {
    border(drop, || {
        if sign_in.is_null() {
            return;
        }
        // SAFETY: the caller's promise; taking the box back frees it at the end of the call.
        let mut sign_in = unsafe { Box::from_raw(sign_in) };
        drop(sign_in.stop.take());
        if let Some(thread) = sign_in.thread.take() {
            let _ = thread.join();
        }
    })
}

/// # Safety
/// As the header says: `secrets` points to a store and `server` is null or a NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_chatgpt_sign_out(
    secrets: *const RaSecretStore,
    server: *const c_char,
) -> *mut c_char {
    border(
        |why| c_string(&why.shown()),
        || {
            // SAFETY: the caller's promise about both pointers.
            let (secrets, server) = unsafe { (*secrets, sign_in_server(server)) };
            let signed_out = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| say!("sign_out.not_started", why = error.to_string()))
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let chatgpt = ChatGpt::new(Arc::new(secrets), server.as_deref())
                            .map_err(|error| error.detail)?;
                        chatgpt.sign_out().await.map_err(|error| error.detail)
                    })
                });
            match signed_out {
                Ok(None) => std::ptr::null_mut(),
                Ok(Some(why)) => c_string(&say!("sign_out.unconfirmed", why = why).shown()),
                Err(why) => c_string(&why.shown()),
            }
        },
    )
}

/// Checks the process policies' JavaScript runs in ([`ra_core::policy_selftest`]): what the
/// system refuses it, and that a policy runs in it and runs on after it is ended. Returns the
/// report as JSON.
///
/// # Safety
/// `helper` is a NUL-terminated path.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_policy_selftest(helper: *const c_char) -> *mut c_char {
    let failed = |why: Wording| {
        let report = serde_json::json!({"ok": false, "error": why.shown()});
        c_string(&report.to_string())
    };
    border(failed, || {
        // SAFETY: the caller's promise.
        let helper = unsafe { std::ffi::CStr::from_ptr(helper) }.to_string_lossy();
        let report = ra_core::policy_selftest(std::path::Path::new(helper.as_ref()));
        c_string(&report.to_string())
    })
}

/// The words called `key` with the values of the JSON object `values`, null for none, in `language`:
/// each a text, a number, or words of their own as `{"key": …, "values": {…}}`.
///
/// # Safety
/// `key` and `language` are NUL-terminated strings, `values` is null or one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_words(
    key: *const c_char,
    values: *const c_char,
    language: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let [key, values, language] = unsafe { [text(key), text(values), text(language)] };
    let key = key.unwrap_or_default();
    border(
        |_| c_string(key),
        || {
            let values: serde_json::Value = match values {
                Some(values) => serde_json::from_str(values).unwrap_or_default(),
                None => serde_json::json!({}),
            };
            let words: Result<Wording, _> =
                serde_json::from_value(serde_json::json!({"key": key, "values": values}));
            match words {
                Ok(words) => c_string(&words.in_language(language.unwrap_or_default())),
                // Values that are no words: a fault in the shell, seen by the key.
                Err(_) => c_string(key),
            }
        },
    )
}

/// Where the app whose folder is `folder` keeps what [`AppFile`] calls `name`; null for a name of none.
///
/// # Safety
/// Both are NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_place(name: *const c_char, folder: *const c_char) -> *mut c_char {
    let none = std::ptr::null_mut;
    border(
        |_| none(),
        || {
            // SAFETY: the caller's promise.
            let [name, folder] = unsafe { [text(name), text(folder)] };
            let place = serde_json::from_value::<AppFile>(serde_json::json!(name)).ok();
            let path = place
                .zip(folder)
                .map(|(it, folder)| it.within(folder.as_ref()));
            path.map_or_else(none, |path| c_string(&path.display().to_string()))
        },
    )
}

/// The folder of the user's app; null where the system has none for it.
#[unsafe(no_mangle)]
pub extern "C" fn ra_home() -> *mut c_char {
    let none = std::ptr::null_mut;
    let home = || app_files::home().map_or_else(none, |home| c_string(&home.display().to_string()));
    border(|_| none(), home)
}

/// Chooses the language the user is spoken to in, and speaks it from now on in all this library says
/// to the user by itself ([`ra_words::choose`]). Returns it.
///
/// # Safety
/// `setting` is null or a NUL-terminated string, `preferred` a NUL-terminated JSON array of
/// language tags.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_language(
    setting: *const c_char,
    preferred: *const c_char,
) -> *mut c_char {
    border(
        |_| c_string(ra_words::ENGLISH),
        || {
            // SAFETY: the caller's promise.
            let [setting, preferred] = unsafe { [text(setting), text(preferred)] };
            let preferred: Vec<String> =
                serde_json::from_str(preferred.unwrap_or("[]")).unwrap_or_default();
            let language = ra_words::choose(setting, &preferred);
            ra_words::speak(language);
            c_string(language)
        },
    )
}

/// # Safety
/// `text` is null or a NUL-terminated string that lives as long as what is returned.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

/// # Safety
/// `string` came from [`ra_start`]'s `error`, [`ra_chatgpt_sign_out`] or
/// [`ra_policy_selftest`], or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_string_free(string: *mut c_char) {
    border(drop, || {
        if !string.is_null() {
            // SAFETY: the caller's promise.
            drop(unsafe { CString::from_raw(string) });
        }
    });
}
