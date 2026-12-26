//! The command `lighten` where the user's terminal finds it.

use std::path::Path;

use ra_desktop::web::beside;
use ra_protocol::mcp::command;
use ra_shell::bridge::{Answer, Refused};
use ra_words::say;
use serde_json::json;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::w;
use windows_registry::{CURRENT_USER, Type};

/// `command.link`: the folder of the command, in the app's, becomes one of those in which Windows looks
/// for this user's programs.
pub fn link() -> Answer {
    let place = command(&beside("").map_err(Refused::failed)?);
    let folder = place.parent().unwrap_or(&place).display().to_string();
    let folder = folder.as_str();
    let failed = |why: windows::core::Error| {
        let why = why.message();
        Refused::failed(say!("mcp.not_linked", why = why, folder = folder))
    };
    let environment = CURRENT_USER.create("Environment").map_err(failed)?;
    let path = match environment.get_string("Path") {
        Ok(path) => path,
        Err(_) if environment.get_type("Path").is_err() => String::new(),
        // One is there, and does not read: it is not written over.
        Err(why) => return Err(failed(why)),
    };
    let holds_the_app = |other: &str| {
        let app = Path::new(other).parent();
        app.is_some_and(|app| command(app).is_file() && app.join("Lighten.exe").is_file())
    };
    if let Some(path) = with(&path, folder, holds_the_app) {
        // It may name other variables, which Windows puts in.
        let kind = environment.get_type("Path").unwrap_or(Type::ExpandString);
        let kept = match kind {
            Type::String => environment.set_string("Path", path),
            _ => environment.set_expand_string("Path", path),
        };
        kept.map_err(failed)?;
        // Terminals that are opened from now on have it.
        // SAFETY: the text stays, and the wait for each window has an end.
        unsafe {
            let what = LPARAM(w!("Environment").as_ptr() as isize);
            let all = HWND_BROADCAST;
            SendMessageTimeoutW(
                all,
                WM_SETTINGCHANGE,
                WPARAM(0),
                what,
                SMTO_ABORTIFHUNG,
                500,
                None,
            );
        }
    }
    Ok(json!({"text": say!("mcp.linked").shown()}))
}

/// `path` with `folder` in it, in place of another copy of the app; none when it is there already.
pub fn with(path: &str, folder: &str, is_another: impl Fn(&str) -> bool) -> Option<String> {
    let same = |one: &str| {
        let one = one.trim().trim_end_matches('\\');
        one.eq_ignore_ascii_case(folder)
    };
    let all: Vec<&str> = path.split(';').filter(|one| !one.is_empty()).collect();
    if all.iter().any(|one| same(one)) {
        return None;
    }
    let others = all.into_iter().filter(|one| !is_another(one));
    Some(others.chain([folder]).collect::<Vec<_>>().join(";"))
}
