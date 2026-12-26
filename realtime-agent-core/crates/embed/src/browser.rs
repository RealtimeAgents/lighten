//! Who does a session's jobs in a browser of their own ([`ra_core::BrowserConfig`]). That is a
//! session of this library's on a page (crates/browser), which is made of this library: so the
//! program that has both says so here.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use ra_cli_agent::{Acp, CliAgent, CliAgents, Events, Job};
use ra_model::SecretStore;
use ra_settings::{AppConfig, browser_beside};

/// Makes what does them, from the desktop's configuration and the shell's store.
pub type Browsers = fn(AppConfig, Option<Arc<dyn SecretStore>>) -> Arc<dyn CliAgents>;

static BROWSERS: OnceLock<Browsers> = OnceLock::new();

/// Said once, before the first session. Without it no session has a browser, whatever its
/// configuration says, and no model is told of one.
pub fn use_browsers(browsers: Browsers) {
    // The same is said again by a program that starts its parts twice.
    let _ = BROWSERS.set(browsers);
}

/// What does the jobs of a session of this configuration, whose files are in `folder` where a shell
/// said so.
pub(crate) fn of(
    config: &AppConfig,
    folder: Option<&Path>,
    secrets: &Option<Arc<dyn SecretStore>>,
) -> Option<Arc<dyn CliAgents>> {
    let make = BROWSERS.get().filter(|_| config.session.browser.on)?;
    let mut config = config.clone();
    if let Some(folder) = folder {
        browser_beside(&mut config.session.browser, folder);
    }
    Some(make(config, secrets.clone()))
}

/// Starts each job where it belongs.
pub(crate) struct Runners {
    pub(crate) commands: Acp,
    pub(crate) browser: Option<Arc<dyn CliAgents>>,
}

impl CliAgents for Runners {
    fn start(&self, agent: &CliAgent, work: &str, events: Events) -> Box<dyn Job> {
        match &self.browser {
            Some(browser) if agent.browser => browser.start(agent, work, events),
            _ => self.commands.start(agent, work, events),
        }
    }
}
