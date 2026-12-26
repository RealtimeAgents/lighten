//! Jobs in a browser of their own: while the main agent or the user goes on at the desktop, another
//! session of the core works in web pages that nobody sees. The browser is the user's Chrome, Edge
//! or Chromium, with a profile of its own; it takes neither the mouse nor the window in front.
//!
//! What a session needs of a system, a page gives over Chrome's DevTools protocol ([`page`]): its
//! pictures, its controls, a mouse and keys that only the page gets. A job ([`job`]) is started,
//! asked about, followed and stopped as one of a command-line agent's is.

mod cdp;
pub mod chrome;
pub mod find;
mod hand;
pub mod job;
mod keys;
pub mod page;
mod read;
pub mod terminal;

/// The app a page belongs to, for the core and the rules.
const APP: &str = "realtime-agent.browser";
/// Its process, as far as the core is told: there is no other.
const PID: i64 = 1;

/// An address without what may let somebody in: a name and a password before its host, and all from
/// its `?` or `#` on. One that is no place (`data:`) is only its kind.
fn bare(address: &str) -> String {
    let place = address.split(['?', '#']).next().unwrap_or_default();
    match place.split_once("://") {
        Some((kind, rest)) => {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = host.rsplit('@').next().unwrap_or_default();
            format!("{kind}://{host}/{path}")
        }
        None if place.starts_with("about:") => place.into(),
        None => place.split(':').next().unwrap_or_default().into(),
    }
}

/// Whose page an address is, for a question about it: its host, or what there is of a bare one without.
fn host(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    match host.is_empty() {
        true => bare(address),
        false => host.into(),
    }
}
