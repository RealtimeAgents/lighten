//! The app's pages and their files, as a web view asks for them.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Setup,
    Settings,
    Card,
    Cursor,
    /// The figure that stands on the screen.
    Avatar,
    /// What Live sends and may cost, before it is turned on for the first time.
    Live,
}

impl Page {
    /// A session's, on the screen as long as it runs: they show its steps, and ask for the first.
    pub const SMALL: [Self; 3] = [Self::Card, Self::Cursor, Self::Avatar];

    pub fn is_small(self) -> bool {
        Self::SMALL.contains(&self)
    }

    pub fn file(self) -> &'static str {
        match self {
            Self::Setup => "index.html",
            Self::Settings => "settings.html",
            Self::Card => "card.html",
            Self::Cursor => "cursor.html",
            Self::Avatar => "avatar.html",
            Self::Live => "live.html",
        }
    }
}

/// What a page may ask for: a file of the pages' folder, and nothing outside.
fn file(folder: &Path, asked: &str) -> Option<PathBuf> {
    let asked = Path::new(asked.trim_start_matches('/'));
    let inside = asked
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    inside.then(|| folder.join(asked))
}

fn kind(file: &Path) -> &'static str {
    match file.extension().and_then(|ending| ending.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

/// The kind and the bytes of the file at a page's address; none when there is no such file.
pub fn read(folder: &Path, asked: &str) -> Option<(&'static str, Vec<u8>)> {
    let file = file(folder, asked)?;
    Some((kind(&file), std::fs::read(file).ok()?))
}
