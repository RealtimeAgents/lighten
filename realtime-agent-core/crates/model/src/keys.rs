//! The keys of the user's accounts, by the names that the models' entries give them (`api_key_env`).
//!
//! What the user gave stays in this program's memory and is not put into its environment: whatever the program
//! starts would inherit that, and could read them all. A name that nobody gave a key for is looked up in the
//! environment, as where the program was started from a terminal that has it.

use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

static GIVEN: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// Has the models find this key under this name from now on, or none that was given.
pub fn give(name: &str, key: Option<&str>) {
    let mut given = GIVEN.write().unwrap_or_else(PoisonError::into_inner);
    match key {
        Some(key) => given.insert(name.into(), key.into()),
        None => given.remove(name),
    };
}

/// The key under this name.
pub fn find(name: &str) -> Option<String> {
    let given = GIVEN.read().unwrap_or_else(PoisonError::into_inner);
    given
        .get(name)
        .cloned()
        .or_else(|| std::env::var(name).ok())
}
