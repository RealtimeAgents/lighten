//! The library a shell in another language links: all of `ra_embed`'s C side ([`ra_embed::ffi`]), and
//! here what `ra_embed` cannot have, as it is made of it: the browser of the app's own, what carries
//! out an action ([`executor`]), what the pages ask ([`pages`]), how the user is heard ([`hearing`])
//! and where the small windows are ([`overlay`]). The header is `crates/embed/include/ra_embed.h`.

pub mod executor;
pub mod hearing;
pub mod overlay;
pub mod pages;

use std::ffi::{CStr, c_char};
use std::path::Path;

pub use ra_embed::ffi;
use ra_embed::ffi::{border, c_string};
use ra_settings::AppConfig;
use ra_words::Wording;

/// Gives the sessions of this program a browser for their jobs, where their configuration has it on.
#[unsafe(no_mangle)]
pub extern "C" fn ra_use_browser() {
    border(drop, ra_browser::job::install);
}

/// # Safety
/// The two are strings that end in a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_browser_open(
    config_file: *const c_char,
    address: *const c_char,
) -> *mut c_char {
    let opened = border(Err, || {
        // SAFETY: the caller's promise.
        let [file, address] = [config_file, address].map(|text| unsafe { CStr::from_ptr(text) });
        let file = file.to_string_lossy();
        let config = AppConfig::read(Path::new(&*file)).map_err(Wording::from)?;
        ra_browser::job::sign_in(&config.session.browser, &address.to_string_lossy())
    });
    match opened {
        Ok(()) => std::ptr::null_mut(),
        Err(why) => c_string(&why.shown()),
    }
}
