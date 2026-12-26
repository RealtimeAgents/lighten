//! A process and what it started, on Windows: from a picture of all processes and their parents,
//! as `ps` gives it elsewhere.

use std::collections::HashMap;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
};

/// Its processes, each held open: Windows gives an ended process's number to another at once,
/// but not while somebody holds it.
#[derive(Default)]
pub(crate) struct Family(HashMap<u32, Held>);

struct Held {
    process: HANDLE,
    /// In the system's hundreds of nanoseconds.
    started: u64,
}

// SAFETY: a process's handle may be used and closed from any thread.
unsafe impl Send for Held {}

impl Family {
    pub(crate) async fn of(root: u32) -> Self {
        let listed = parents();
        let mut family = Self::default();
        let Some(root_held) = Held::open(root) else {
            return family;
        };
        family.0.insert(root, root_held);
        loop {
            let before = family.0.len();
            for (id, parent) in &listed {
                if family.0.contains_key(id) {
                    continue;
                }
                let Some(parent) = family.0.get(parent) else {
                    continue;
                };
                // A parent's number may be that of a program long gone, taken by another since:
                // what is older than its parent is not its child.
                if let Some(held) = Held::open(*id)
                    && held.started >= parent.started
                {
                    family.0.insert(*id, held);
                }
            }
            if family.0.len() == before {
                return family;
            }
        }
    }

    pub(crate) fn kill(&self) {
        for held in self.0.values() {
            // SAFETY: the handle is open and was opened for this.
            unsafe { TerminateProcess(held.process, 1) };
        }
    }
}

impl Held {
    fn open(id: u32) -> Option<Self> {
        // SAFETY: the times are written to whole structures, and the handle, when there is one,
        // is closed once, on drop.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            if process.is_null() {
                return None;
            }
            let mut held = Self {
                process,
                started: 0,
            };
            let [mut started, mut ended, mut kernel, mut user]: [FILETIME; 4] = zeroed();
            if GetProcessTimes(process, &mut started, &mut ended, &mut kernel, &mut user) == 0 {
                return None;
            }
            held.started =
                u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime);
            Some(held)
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: this owns the handle.
        unsafe { CloseHandle(self.process) };
    }
}

/// Every process with its parent's number.
pub fn parents() -> Vec<(u32, u32)> {
    let mut all = Vec::new();
    // SAFETY: the entry is a whole structure that says its size, and the snapshot is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return all;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            all.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    all
}
