//! Other programs that work through this one: the MCP server of the session that runs.

use ra_embed::ShellEvent;

use super::App;
use super::system::System;

/// The settings that say what other programs may do. A session that runs follows them at once.
pub const SETTINGS: [&str; 2] = ["mcp", "terminal_answers"];

impl<S: System> App<S> {
    /// The session that runs does as the configuration now says of these settings.
    pub(super) fn lets_programs_in(&mut self, settings: &[&str]) {
        // A file that does not read is said elsewhere.
        let config = self.services.pages.folder.read().unwrap_or_default();
        let Some(running) = &self.session else { return };
        for name in settings {
            let on = config[*name] == true;
            match *name {
                "terminal_answers" => running.session.send(ShellEvent::TerminalAnswers { on }),
                _ => {
                    let place = ra_protocol::mcp::place(&self.home.folder.0);
                    let served = running.session.serve_mcp(on.then_some(&*place));
                    self.not_served = served.err();
                }
            }
        }
    }

    /// The switch that makes a yes typed in a terminal the user's is not for an agent to press.
    pub(super) fn is_at_work(&self) -> bool {
        self.busy() == Some("task") || self.is_driven
    }
}
