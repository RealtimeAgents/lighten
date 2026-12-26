//! What the pages ask of Windows itself: starting with the user's session, its settings, its file
//! browser and its languages; and that the app runs once.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ra_desktop::system::{AT_LOGIN, HANDOVER};
use ra_desktop::tray::Choice;
use ra_words::{Wording, say};
use serde_json::{Value, json};
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    FileOpenDialog, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHGetKnownFolderItem, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
use windows::core::{HSTRING, PCWSTR, w};

use crate::desktop::{self, Window};

const NAME: &str = "Lighten";

// Starting with the user's session.

/// What Windows starts when the user signs in, which its Settings > Apps > Startup lists.
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where that list keeps what the user turned off there.
const APPROVED: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

/// A value of this user's in the registry, as the bytes it is kept in.
fn kept(key: PCWSTR, name: &HSTRING) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::RRF_RT_ANY;
    let mut bytes = vec![0; 2048];
    let mut length = bytes.len() as u32;
    // SAFETY: the length is the buffer's, and becomes what was written.
    let read = unsafe {
        let into = Some(bytes.as_mut_ptr().cast());
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_ANY,
            None,
            into,
            Some(&mut length),
        )
    };
    read.ok().ok()?;
    bytes.truncate(length as usize);
    Some(bytes)
}

pub fn text(key: PCWSTR, name: &HSTRING) -> Option<String> {
    let mut letters = [0_u16; 1024];
    let mut length = size_of_val(&letters) as u32;
    let mut kind = REG_VALUE_TYPE::default();
    // SAFETY: the length is the buffer's in bytes; the system ends the text with a zero.
    let read = unsafe {
        let into = Some(letters.as_mut_ptr().cast());
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            Some(&mut kind),
            into,
            Some(&mut length),
        )
    };
    read.ok().ok()?;
    let end = letters.iter().position(|letter| *letter == 0)?;
    Some(String::from_utf16_lossy(&letters[..end]))
}

/// `login.get`. The user may turn it off in Windows' own list, which then only they can undo:
/// the first byte of what is kept there is odd.
pub fn login() -> Value {
    let name = HSTRING::from(NAME);
    let off = kept(APPROVED, &name).is_some_and(|kept| kept.first().is_some_and(|b| b % 2 == 1));
    let on = text(RUN, &name).is_some();
    json!({"on": on, "needs_approval": on && off})
}

pub fn set_login(on: bool) -> Result<(), Wording> {
    let name = HSTRING::from(NAME);
    let done = match on {
        true => {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let line = HSTRING::from(format!("\"{}\" {AT_LOGIN}", program.display()));
            let bytes = (line.len() + 1) * 2;
            // SAFETY: the text ends with a zero, which its length counts.
            unsafe {
                let data = Some(line.as_ptr().cast());
                RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &name, REG_SZ.0, data, bytes as u32)
            }
        }
        false if text(RUN, &name).is_none() => return Ok(()),
        // SAFETY: it takes two names.
        false => unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name) },
    };
    let said = |error: windows::core::Error| say!("system.refused_windows", why = error.message());
    done.ok().map_err(said)
}

// The microphone's switch. Windows asks nobody before a desktop program may do the rest.

const CONSENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";

pub fn hears() -> bool {
    [CONSENT.to_string(), format!("{CONSENT}\\NonPackaged")]
        .iter()
        .all(|key| {
            let key = HSTRING::from(key);
            text(PCWSTR(key.as_ptr()), &HSTRING::from("Value")).as_deref() != Some("Deny")
        })
}

/// Whether the program of that path, with "#" for each "\", has let go of the microphone, as Windows
/// writes it down for its own sign; none for one that never had it.
pub fn microphone_stopped(program: &str) -> Option<bool> {
    let key = HSTRING::from(format!("{CONSENT}\\NonPackaged\\{program}"));
    // The time it stopped, 0 while it is open.
    let stopped = kept(PCWSTR(key.as_ptr()), &HSTRING::from("LastUsedTimeStop"))?;
    Some(stopped.iter().any(|byte| *byte != 0))
}

// Files, apps and languages.

/// Shows a file in its folder, or a folder.
pub fn reveal(path: &Path) -> Result<(), String> {
    let what = match path.is_dir() {
        true => format!("\"{}\"", path.display()),
        false => format!("/select,\"{}\"", path.display()),
    };
    // Explorer reads its arguments in a way of its own.
    let started = Command::new("explorer.exe").raw_arg(what).spawn();
    started.map(drop).map_err(|error| error.to_string())
}

/// The system's own picker, called `title` and set up by `with`; none when the user cancelled.
fn pick(
    over: Option<Window>,
    title: Wording,
    with: impl FnOnce(&IFileOpenDialog) -> windows::core::Result<()>,
) -> Result<Option<String>, Wording> {
    // SAFETY: the dialog is made, used and freed on this thread, and the owner is only a number
    // to it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let picked = (|| -> windows::core::Result<Option<String>> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(title.shown()))?;
            with(&dialog)?;
            match dialog.Show(over.map(Window::handle)) {
                Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
                shown => shown?,
            }
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let text = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            Ok(text.ok())
        })();
        CoUninitialize();
        picked.map_err(|error| error.message().into())
    }
}

/// On the Start menu's folder.
pub fn choose_app(over: Option<Window>) -> Result<Value, Wording> {
    let apps = HSTRING::from(say!("choose.apps").shown());
    // SAFETY: the texts live until the dialog is gone.
    let path = pick(over, say!("choose.title"), |dialog| unsafe {
        dialog.SetOptions(FOS_FILEMUSTEXIST)?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: PCWSTR(apps.as_ptr()),
            pszSpec: w!("*.exe;*.lnk"),
        }])?;
        let start: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_CommonPrograms, KF_FLAG_DEFAULT, None)?;
        dialog.SetDefaultFolder(&start)
    })?;
    let Some(path) = path else {
        return Ok(json!({"app": null}));
    };
    let id = desktop::id_of(&path).ok_or_else(|| say!("choose.no_program"))?;
    let name = desktop::name_of(&path);
    Ok(json!({"app": {"id": id, "name": name}}))
}

/// Open at `from`, where that is there.
pub fn choose_folder(over: Option<Window>, from: &Path) -> Result<Option<PathBuf>, Wording> {
    let from = HSTRING::from(from.as_os_str());
    // SAFETY: the text lives until the dialog is gone.
    let path = pick(over, say!("choose.folder"), |dialog| unsafe {
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        match SHCreateItemFromParsingName::<_, _, IShellItem>(&from, None) {
            Ok(from) => dialog.SetFolder(&from),
            Err(_) => Ok(()),
        }
    })?;
    Ok(path.map(PathBuf::from))
}

/// The user's languages, the one they like best first.
pub fn languages() -> Vec<String> {
    let all = GlobalizationPreferences::Languages();
    let all = all.map(|all| all.into_iter().map(|one| one.to_string_lossy()).collect());
    all.unwrap_or_default()
}

// The app runs once.

/// Held for as long as the app runs: whoever starts it again wakes this one in its place.
pub struct Only {
    mutex: HANDLE,
}

impl Only {
    /// None when the app runs already, which then opens Settings. With `after`, the one that runs
    /// is ending, and is waited for.
    /// `woken` is told what the start asks for, which is nothing in particular here.
    pub fn new(after: bool, woken: impl Fn(Option<Choice>) + Send + 'static) -> Option<Self> {
        // SAFETY: both have names of this user's session, and are kept until the program ends.
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\RealtimeAgent")).ok()?;
            let event = CreateEventW(None, false, false, w!("Local\\RealtimeAgentShow")).ok()?;
            let wait = if after { HANDOVER } else { Duration::ZERO };
            let got = WaitForSingleObject(mutex, wait.as_millis() as u32);
            if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
                let _ = CloseHandle(mutex);
                return None;
            }
            let event = event.0 as usize;
            std::thread::spawn(move || {
                while WaitForSingleObject(HANDLE(event as *mut _), INFINITE) == WAIT_OBJECT_0 {
                    woken(None);
                }
            });
            Some(Self { mutex })
        }
    }
}

impl Drop for Only {
    fn drop(&mut self) {
        // SAFETY: it is this program's, on the thread that took it.
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.mutex);
            let _ = CloseHandle(self.mutex);
        }
    }
}

/// Tells the user why the app cannot go on, where none of its own windows can.
pub fn tell(why: &Wording) {
    let why = HSTRING::from(why.shown());
    // SAFETY: the texts outlive the call, which returns once the user has read them.
    unsafe { MessageBoxW(None, &why, w!("Lighten"), MB_ICONWARNING | MB_OK) };
}
