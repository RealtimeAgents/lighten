//! Windows: a process cannot take rights from its own token once it runs, so the process that
//! was started by name starts itself a second time with a token that opens nothing, and only
//! waits for that one. The way is Chromium's for the processes that run a page's JavaScript
//! (docs/design/sandbox.md of its source): the second process starts under a token that still reads the
//! system's libraries, and lets go of it before it reads a policy. A job holds it to its
//! memory, to one process and to the life of the one that waits.

use std::ffi::c_void;
use std::hash::{BuildHasher, RandomState};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Networking::WinSock::WSAStartup;
use windows_sys::Win32::Security::{
    AllocateAndInitializeSid, CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx,
    FreeSid, GetTokenInformation, IsTokenRestricted, PSID, RevertToSelf,
    SECURITY_MANDATORY_LABEL_AUTHORITY, SECURITY_NULL_SID_AUTHORITY, SID_AND_ATTRIBUTES,
    SID_IDENTIFIER_AUTHORITY, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TOKEN_USER, TokenGroups, TokenImpersonation, TokenIntegrityLevel, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, OPEN_EXISTING};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::SystemServices::{SE_GROUP_INTEGRITY, SE_GROUP_LOGON_ID};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS,
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOW, SetThreadToken, TerminateProcess,
    WaitForSingleObject,
};

use crate::js::{Host, Limits, QuickJs};

/// A file and a program every Windows has, which a restricted process may neither read nor
/// start (`super::check`).
pub(super) fn system_file() -> PathBuf {
    system_folder().join(r"drivers\etc\hosts")
}

pub(super) fn system_program() -> (PathBuf, [&'static str; 2]) {
    (system_folder().join("cmd.exe"), ["/c", "exit"])
}

/// Whether Windows' sockets can be used at all.
pub(super) fn sockets_start() -> Result<(), String> {
    // SAFETY: a plain structure the call fills.
    let mut about = unsafe { std::mem::zeroed() };
    match unsafe { WSAStartup(0x202, &mut about) } {
        0 => Ok(()),
        code => Err(format!("Windows' sockets do not start: {code}")),
    }
}

/// In the second process, gives up what is left to give up. In the first, starts the second and
/// ends as it ends, without coming back.
pub(super) fn apply(memory_bytes: u64) -> Result<(), String> {
    let own = own_token()?;
    // SAFETY: the handle is an open token of this process's.
    if unsafe { IsTokenRestricted(own.0) } == 0 {
        std::process::exit(restricted_again(&own, memory_bytes)?);
    }
    // What the hash maps' seeds come from, and what the engine takes from the system when it
    // first starts, is opened at its first use, and cannot be later.
    RandomState::new().hash_one(0);
    QuickJs::<Nobody>::load("", "", Limits::default())?;
    let untrusted = Sid::of(SECURITY_MANDATORY_LABEL_AUTHORITY, 0)?;
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: untrusted.0,
            Attributes: SE_GROUP_INTEGRITY as u32,
        },
    };
    // SAFETY: `label` and the identifier it points at live through the call.
    done("the lowest integrity", unsafe {
        SetTokenInformation(
            own.0,
            TokenIntegrityLevel,
            (&raw const label).cast(),
            size_of_val(&label) as u32,
        )
    })?;
    // SAFETY: it only drops the token this thread was started with.
    done("the token it started under", unsafe { RevertToSelf() })?;
    match reads_a_library() {
        false => Ok(()),
        true => Err("it can still read the system's files".into()),
    }
}

/// Of a policy that asks nothing.
struct Nobody;

impl Host for Nobody {
    fn query(&mut self, _name: &str, _args: &str) -> Result<String, String> {
        Err("nobody answers".into())
    }
}

/// Whether this thread can open a file that every user of the machine may read.
fn reads_a_library() -> bool {
    let file = wide(system_folder().join("ntdll.dll").as_os_str());
    // SAFETY: the name is a zero-ended string that lives through the call.
    let opened = unsafe {
        CreateFileW(
            file.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    let opened = Owned(opened);
    opened.0 != INVALID_HANDLE_VALUE
}

/// Starts this program again, restricted, and waits for its end. The code it ended with.
fn restricted_again(own: &Owned, memory_bytes: u64) -> Result<i32, String> {
    let user = Information::of(own, TokenUser)?;
    let groups = Information::of(own, TokenGroups)?;
    // SAFETY: the system filled both with what was asked for, and the groups are as many as it
    // says, in the same memory.
    let (user, groups) = unsafe {
        let groups = groups.0.as_ptr().cast::<TOKEN_GROUPS>();
        let many = (*groups).GroupCount as usize;
        (
            (*user.0.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            std::slice::from_raw_parts((&raw const (*groups).Groups).cast(), many),
        )
    };
    let plain = |sid| SID_AND_ATTRIBUTES {
        Sid: sid,
        Attributes: 0,
    };
    let everyone: Vec<SID_AND_ATTRIBUTES> = std::iter::once(plain(user))
        .chain(
            groups
                .iter()
                .filter(|group: &&SID_AND_ATTRIBUTES| {
                    group.Attributes & SE_GROUP_INTEGRITY as u32 == 0
                })
                .map(|group| plain(group.Sid)),
        )
        .collect();
    // The logon session's group cannot be taken away; the null identifier shuts it out too.
    let deniable: Vec<SID_AND_ATTRIBUTES> = std::iter::once(plain(user))
        .chain(
            groups
                .iter()
                .filter(|group| {
                    group.Attributes & (SE_GROUP_INTEGRITY | SE_GROUP_LOGON_ID) as u32 == 0
                })
                .map(|group| plain(group.Sid)),
        )
        .collect();
    let nobody = Sid::of(SECURITY_NULL_SID_AUTHORITY, 0)?;
    // Opens nothing: every right has to be given to one of `nobody` too.
    let shut = restricted(own, &deniable, &[plain(nobody.0)])?;
    // Opens what this process does, and is of the kind a restricted process may start under.
    let first = restricted(own, &[], &everyone)?;
    let mut starts_under = Owned(null_mut());
    // SAFETY: `first` is an open token, and the new handle is written to `starts_under`.
    done("the token to start under", unsafe {
        DuplicateTokenEx(
            first.0,
            TOKEN_IMPERSONATE | TOKEN_QUERY,
            null(),
            SecurityImpersonation,
            TokenImpersonation,
            &mut starts_under.0,
        )
    })?;

    let job = job(memory_bytes)?;
    let (process, thread) = suspended(&shut)?;
    // SAFETY: the handles are of the process just made, whose thread has not run yet.
    let started = done("its job", unsafe {
        AssignProcessToJobObject(job.0, process.0)
    })
    .and_then(|()| {
        done("its first token", unsafe {
            SetThreadToken(&thread.0, starts_under.0)
        })
    })
    .and_then(|()| {
        done(
            "its start",
            (unsafe { ResumeThread(thread.0) } != u32::MAX) as i32,
        )
    });
    if let Err(why) = started {
        // SAFETY: as above.
        unsafe { TerminateProcess(process.0, 70) };
        return Err(why);
    }
    let mut code = 0;
    // SAFETY: as above; the code is written to `code`.
    done("its end", unsafe {
        (WaitForSingleObject(process.0, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(process.0, &mut code) != 0) as i32
    })?;
    Ok(code as i32)
}

/// This program with this process's arguments and its three pipes, under `token`, not running
/// yet: the process and its thread.
fn suspended(token: &Owned) -> Result<(Owned, Owned), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let program = wide(program.as_os_str());
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut line: Vec<u16> = format!("ra-policy-engine {}\0", arguments.join(" "))
        .encode_utf16()
        .collect();
    let streams = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
        // SAFETY: both only take a handle's number; one that is not there is refused.
        unsafe {
            let stream = GetStdHandle(which);
            SetHandleInformation(stream, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            stream
        }
    });
    let start = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: streams[0],
        hStdOutput: streams[1],
        hStdError: streams[2],
        // SAFETY: the rest of this plain structure is numbers and pointers that may be zero.
        ..unsafe { std::mem::zeroed() }
    };
    let nothing = [0u16; 2];
    // SAFETY: as above.
    let mut made: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is to a value that lives through the call; the command line may be
    // written to.
    done("the restricted process", unsafe {
        CreateProcessAsUserW(
            token.0,
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS,
            nothing.as_ptr().cast(),
            null(),
            &start,
            &mut made,
        )
    })?;
    Ok((Owned(made.hProcess), Owned(made.hThread)))
}

fn job(memory_bytes: u64) -> Result<Owned, String> {
    // SAFETY: a job without a name or rights of its own.
    let job = Owned(unsafe { CreateJobObjectW(null(), null()) });
    done("a job", !job.0.is_null() as i32)?;
    // SAFETY: a plain structure of numbers, whose zero is no limit.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.ProcessMemoryLimit = memory_bytes as usize;
    // SAFETY: `limits` is what this kind of information is, whole.
    done("the job's limits", unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    })?;
    Ok(job)
}

fn restricted(
    token: &Owned,
    denied: &[SID_AND_ATTRIBUTES],
    only: &[SID_AND_ATTRIBUTES],
) -> Result<Owned, String> {
    let mut made = Owned(null_mut());
    // SAFETY: both lists are as long as is said, and what they point at is the caller's.
    done("a restricted token", unsafe {
        CreateRestrictedToken(
            token.0,
            DISABLE_MAX_PRIVILEGE,
            denied.len() as u32,
            denied.as_ptr(),
            0,
            null(),
            only.len() as u32,
            only.as_ptr(),
            &mut made.0,
        )
    })?;
    Ok(made)
}

fn own_token() -> Result<Owned, String> {
    let mut token = Owned(null_mut());
    // SAFETY: the handle is written to `token`.
    done("this process's token", unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &mut token.0,
        )
    })?;
    Ok(token)
}

/// What the system says of a token, in memory aligned for its structures.
struct Information(Vec<u64>);

impl Information {
    fn of(token: &Owned, what: i32) -> Result<Self, String> {
        let mut long = 0;
        // SAFETY: with no room given, the call only writes how much it needs.
        unsafe { GetTokenInformation(token.0, what, null_mut(), 0, &mut long) };
        let mut room = vec![0u64; (long as usize).div_ceil(8)];
        // SAFETY: the room is as large as is said.
        done("what the token holds", unsafe {
            GetTokenInformation(token.0, what, room.as_mut_ptr().cast(), long, &mut long)
        })?;
        Ok(Self(room))
    }
}

struct Sid(PSID);

impl Sid {
    fn of(authority: SID_IDENTIFIER_AUTHORITY, id: u32) -> Result<Self, String> {
        let mut sid: *mut c_void = null_mut();
        // SAFETY: the identifier is written to `sid`, and freed below with its own function.
        done("an identifier", unsafe {
            AllocateAndInitializeSid(&authority, 1, id, 0, 0, 0, 0, 0, 0, 0, &mut sid)
        })?;
        Ok(Self(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by the function this one belongs to.
        unsafe { FreeSid(self.0) };
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this owns the handle; one that was never made is refused.
        unsafe { CloseHandle(self.0) };
    }
}

fn system_folder() -> PathBuf {
    let mut room = [0u16; 260];
    // SAFETY: the room is as long as is said.
    let long = unsafe { GetSystemDirectoryW(room.as_mut_ptr(), room.len() as u32) };
    String::from_utf16_lossy(&room[..long as usize]).into()
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// A call that answers zero has failed, and the system says why.
fn done(what: &str, answer: i32) -> Result<(), String> {
    match answer {
        0 => Err(format!("{what}: {}", std::io::Error::last_os_error())),
        _ => Ok(()),
    }
}
