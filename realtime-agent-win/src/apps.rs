//! The apps that an `open` can name: those of the Start menu's own folder (`shell:AppsFolder`),
//! Store apps among them, and what runs besides.
//!
//! Windows shows their names in the user's language, and models write the English ones. So each goes
//! by the names it has in any language too: its shortcut's file name, which `desktop.ini` only
//! translates, its package's name, and its program's file name and description.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ra_shell::open_target::{App, names_in};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::Packaging::Appx::{AppxFactory, IAppxFactory};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs,
    IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHCreateStreamOnFileEx, SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, HSTRING, Interface, PWSTR, Result, w};

use crate::desktop::{self, Window};

pub(crate) fn taken(text: PWSTR) -> Option<String> {
    // SAFETY: the system handed the text over, zero at its end, to be freed this way.
    unsafe {
        let read = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        read
    }
}

/// An app of the Start menu as the shell has it.
struct Listed {
    app: App,
    /// The program that a shortcut leads to.
    target: Option<String>,
    /// The folder of a packaged app.
    package: Option<String>,
}

/// The names each app has whatever language Windows shows it in, by what it is started by: they
/// stay while this program runs.
static OWN: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);

/// Reads the names once ahead: the first time it takes a while, and an `open` would wait for it.
pub fn look_ahead() {
    std::thread::spawn(|| {
        let _ = apps();
    });
}

/// The Start menu's apps, and the programs that have a window and are not among them.
pub fn apps() -> Result<Vec<App>> {
    let mut listed = listed()?;
    let mut own = OWN.lock().expect("no holder panics");
    let own = own.get_or_insert_default();
    if listed.iter().any(|one| !own.contains_key(&one.app.start)) {
        let shortcuts = shortcuts();
        let mut leads: HashMap<String, usize> = HashMap::new();
        for target in listed.iter().filter_map(|one| one.target.as_ref()) {
            *leads.entry(target.to_lowercase()).or_default() += 1;
        }
        for one in &listed {
            if !own.contains_key(&one.app.start) {
                own.insert(one.app.start.clone(), names(one, &shortcuts, &leads));
            }
        }
    }
    for one in &mut listed {
        one.app.names.extend(own[&one.app.start].iter().cloned());
    }
    let besides = running(&listed);
    let menu = listed.into_iter().map(|one| one.app);
    Ok(menu.chain(besides).collect())
}

fn listed() -> Result<Vec<Listed>> {
    // SAFETY: each call gives an object or an error; the shell's objects are used on this thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut package = PROPERTYKEY::default();
        PSGetPropertyKeyFromName(w!("System.AppUserModel.PackageInstallPath"), &mut package)?;
        let mut listed = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0;
            all.Next(&mut one, Some(&mut got))?;
            let [Some(item)] = one else { break };
            if got == 0 {
                break;
            }
            let text = |form: SIGDN| item.GetDisplayName(form).ok().and_then(taken);
            let (Some(name), Some(start)) =
                (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let item = item.cast::<IShellItem2>().ok();
            let of = |key| item.as_ref()?.GetString(&key).ok().and_then(taken);
            let target = of(PKEY_Link_TargetParsingPath);
            listed.push(Listed {
                app: App {
                    start,
                    id: target.as_deref().and_then(desktop::id_of),
                    names: vec![name],
                },
                target,
                package: of(package),
            });
        }
        Ok(listed)
    }
}

/// `leads`: how many apps each program is started for. What several share, such as the one that shows
/// every page of the management console, names none of them.
fn names(
    one: &Listed,
    shortcuts: &HashMap<String, Vec<String>>,
    leads: &HashMap<String, usize>,
) -> Vec<String> {
    let of = |lead: &str| shortcuts.get(lead).into_iter().flatten().cloned();
    let mut names: Vec<String> = of(&one.app.start.to_lowercase()).collect();
    let target = one.target.as_ref().map(|target| target.to_lowercase());
    if let Some(target) = target.filter(|target| leads.get(target) == Some(&1)) {
        names.extend(of(&target));
        names.extend(of_program(Path::new(&target)));
    }
    if let Some(folder) = &one.package {
        // `Microsoft.WindowsCalculator_8wekyb3d8bbwe!App`
        let (package, app) = one
            .app
            .start
            .split_once('!')
            .unwrap_or((&one.app.start, ""));
        let package = package.split_once('_').map_or(package, |(name, _)| name);
        names.extend(names_in(package));
        names.extend(of_package(Path::new(folder), app).unwrap_or_default());
    }
    let mut seen = Vec::new();
    names.retain(|name| {
        let new = !seen.contains(name);
        seen.push(name.clone());
        new
    });
    names
}

/// By its file's name, and by what it calls itself.
fn of_program(program: &Path) -> Vec<String> {
    let stem = program.file_stem().and_then(|stem| stem.to_str());
    let mut names = stem.map(names_in).unwrap_or_default();
    names.extend(program.to_str().and_then(desktop::own_name_of));
    names
}

/// The file names of the Start menu's shortcuts, by what each leads to.
fn shortcuts() -> HashMap<String, Vec<String>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    let mut folders: Vec<PathBuf> = [FOLDERID_CommonPrograms, FOLDERID_Programs]
        .iter()
        .filter_map(known)
        .collect();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let is_link = path.extension().is_some_and(|ending| ending == "lnk");
            let name = path.file_stem().and_then(|name| name.to_str());
            let Some(name) = name.filter(|_| is_link) else {
                continue;
            };
            for lead in leads(&path) {
                let names = found.entry(lead.to_lowercase()).or_default();
                names.push(name.to_string());
            }
        }
    }
    found
}

pub(crate) fn known(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: it hands over a text.
    let path = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) };
    path.ok().and_then(taken).map(PathBuf::from)
}

/// The app's own id, where the shortcut has it, and the program.
fn leads(shortcut: &Path) -> Vec<String> {
    // SAFETY: the text outlives the call, and the object is used on this thread.
    unsafe {
        let item = SHCreateItemFromParsingName(&HSTRING::from(shortcut), None);
        let Ok::<IShellItem2, _>(item) = item else {
            return Vec::new();
        };
        let keys = [PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath];
        let read = keys.iter().filter_map(|key| item.GetString(key).ok());
        read.filter_map(taken).collect()
    }
}

/// By the program that a package's manifest gives the app, and by its name there where that is no
/// reference to a text in the user's language.
fn of_package(folder: &Path, app: &str) -> Option<Vec<String>> {
    let file = folder.join("AppxManifest.xml");
    // SAFETY: each call gives an object or an error, and they are used on this thread.
    unsafe {
        let factory: IAppxFactory =
            CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream =
            SHCreateStreamOnFileEx(&HSTRING::from(file.as_path()), STGM_READ.0, 0, false, None)
                .ok()?;
        let all = factory
            .CreateManifestReader(&stream)
            .ok()?
            .GetApplications()
            .ok()?;
        let mut more = all.GetHasCurrent().ok()?.as_bool();
        while more {
            let one = all.GetCurrent().ok()?;
            let said = |name| one.GetStringValue(name).ok().and_then(taken);
            if said(w!("Id")).as_deref() == Some(app) {
                let program = said(w!("Executable"));
                let program = program.map(|program| of_program(&folder.join(program)));
                let name = said(w!("DisplayName"));
                let name = name.filter(|name| !name.starts_with("ms-resource:"));
                return Some(program.into_iter().flatten().chain(name).collect());
            }
            more = all.MoveNext().ok()?.as_bool();
        }
        None
    }
}

/// The programs with a window that the menu does not have, each by its file.
fn running(listed: &[Listed]) -> Vec<App> {
    let known = |file: &str| {
        listed.iter().any(|one| {
            let is_target = one
                .target
                .as_ref()
                .is_some_and(|target| target.to_lowercase() == file);
            let in_package = one.package.as_ref();
            is_target || in_package.is_some_and(|folder| file.starts_with(&folder.to_lowercase()))
        })
    };
    let mut files: Vec<String> = Vec::new();
    for window in Window::all() {
        if window.is_system() || window.pid() == desktop::own() {
            continue;
        }
        if let Some(file) = desktop::file(window.pid())
            && !files.contains(&file)
            && !known(&file.to_lowercase())
        {
            files.push(file);
        }
    }
    let app = |file: String| {
        // What a frame says of it, first.
        let shown = desktop::name_of(&file);
        let names = shown.into_iter().chain(of_program(Path::new(&file)));
        let names = names.collect();
        App {
            id: desktop::id_of(&file),
            start: file,
            names,
        }
    };
    files.into_iter().map(app).collect()
}
