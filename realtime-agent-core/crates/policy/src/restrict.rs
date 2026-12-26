//! What the process of a policy's JavaScript gives up before it reads a policy: the network,
//! the file system and other programs, by the system's own means, so that nothing a policy
//! finds in the JavaScript engine gives it more than the two pipes it was started with.
//!
//! macOS: a sandbox profile that denies everything, which leaves the process its open pipes and
//! its memory. Linux: a seccomp filter that lets through only the system calls a process needs
//! to read, write, allocate and end, and a limit on the memory it may map. Windows: a token that
//! opens nothing, and a job (`restrict_windows.rs`). On any other system the process does not run.

use serde_json::{Value, json};

/// Applies the restriction to this process, for good. `memory_bytes` is the most it may map,
/// where the system counts that.
pub(crate) fn apply(memory_bytes: u64) -> Result<(), String> {
    os::apply(memory_bytes)
}

/// Tries what a restricted process must not be able to do. `restricted` is true when the
/// system refused every one of them.
pub(crate) fn check() -> Value {
    use std::io::ErrorKind::PermissionDenied;
    let refused = |result: std::io::Result<()>| match result {
        Ok(()) => json!({"refused": false, "what": "it worked"}),
        Err(error) => {
            json!({"refused": error.kind() == PermissionDenied, "what": error.to_string()})
        }
    };
    let network = |tries: &dyn Fn() -> std::io::Result<()>| {
        // The standard library takes for granted that Windows' sockets start.
        #[cfg(windows)]
        if let Err(why) = os::sockets_start() {
            return json!({"refused": true, "what": why});
        }
        refused(tries())
    };
    let written = std::env::temp_dir().join("ra-policy-engine-check");
    #[cfg(not(windows))]
    let (file, (program, nothing)) = ("/etc/hosts", ("/bin/sh", ["-c", "true"]));
    #[cfg(windows)]
    let (file, (program, nothing)) = (os::system_file(), os::system_program());
    let tried = json!({
        "file_read": refused(std::fs::read(file).map(drop)),
        "file_write": refused(std::fs::write(&written, b"x")),
        // Asking for an address of this machine is network enough: nothing leaves it.
        "network": network(&|| std::net::UdpSocket::bind("127.0.0.1:0").map(drop)),
        "connect": network(&|| {
            std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], 9)),
                std::time::Duration::from_millis(200),
            )
            .map(drop)
        }),
        // A sandbox may hide the program instead of refusing it by name: not started is refused.
        "process": match std::process::Command::new(program).args(nothing).status() {
            Ok(_) => json!({"refused": false, "what": "it worked"}),
            Err(error) => json!({"refused": true, "what": error.to_string()}),
        },
    });
    let all = tried
        .as_object()
        .is_some_and(|tried| tried.values().all(|one| one["refused"] == json!(true)));
    let mut tried = tried;
    tried["restricted"] = json!(all);
    tried
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::{CStr, CString, c_char, c_int};

    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }

    /// Everything is denied. A process keeps what it already has open, its pipes, and its own
    /// memory; opening, connecting, looking a service up and starting a program are all refused.
    const PROFILE: &str = "(version 1)\n(deny default)\n";

    pub(super) fn apply(_memory_bytes: u64) -> Result<(), String> {
        // macOS does not hold a process to a limit on its address space; the core watches how
        // much this process holds and stops it (`crate::apart`).
        let profile = CString::new(PROFILE).expect("the profile holds no zero byte");
        let mut error: *mut c_char = std::ptr::null_mut();
        // SAFETY: the profile is a C string that lives through the call; `error` is written
        // only with a string the system allocated, freed below with its own function.
        let status = unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) };
        if status == 0 {
            return Ok(());
        }
        let why = if error.is_null() {
            "sandbox_init failed".to_string()
        } else {
            // SAFETY: on failure the system set `error` to a zero-ended string.
            let text = unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned();
            unsafe { sandbox_free_error(error) };
            text
        };
        Err(why)
    }
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod os {
    use libc::{c_long, sock_filter, sock_fprog};

    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xC000_00B7;

    /// What the process may ask the kernel for: reading and writing what is open, memory, its
    /// own signals, the time, and ending. No call that opens, connects, names a path or starts
    /// a process is among them.
    const ALLOWED: [c_long; 24] = [
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_close,
        libc::SYS_mmap,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_mprotect,
        libc::SYS_brk,
        libc::SYS_madvise,
        libc::SYS_futex,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_rt_sigreturn,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_sigaltstack,
        libc::SYS_clock_gettime,
        libc::SYS_clock_nanosleep,
        libc::SYS_getrandom,
        libc::SYS_gettid,
        libc::SYS_getpid,
        libc::SYS_tgkill,
        libc::SYS_sched_yield,
        libc::SYS_restart_syscall,
    ];

    // The classic BPF a seccomp filter is written in (linux/filter.h, linux/seccomp.h).
    const LOAD_WORD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JUMP_IF_EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const RETURN: u16 = 0x06; // BPF_RET | BPF_K
    /// Where `seccomp_data` holds the call's number and the architecture.
    const NUMBER_AT: u32 = 0;
    const ARCH_AT: u32 = 4;

    pub(super) fn apply(memory_bytes: u64) -> Result<(), String> {
        let failed = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
        let limit = |resource, most: u64| {
            let limit = libc::rlimit {
                rlim_cur: most,
                rlim_max: most,
            };
            // SAFETY: `limit` is a whole rlimit that lives through the call.
            unsafe { libc::setrlimit(resource, &limit) }
        };
        if limit(libc::RLIMIT_AS, memory_bytes) != 0 {
            return Err(failed("the memory limit"));
        }
        if limit(libc::RLIMIT_CORE, 0) != 0 {
            return Err(failed("the core-file limit"));
        }
        let stmt = |code, jt, jf, k| sock_filter { code, jt, jf, k };
        let allowed = ALLOWED.len() as u8;
        let mut filter = vec![
            stmt(LOAD_WORD, 0, 0, ARCH_AT),
            // Another architecture's calls have other numbers: none is let through.
            stmt(JUMP_IF_EQUAL, 1, 0, ARCH),
            stmt(RETURN, 0, 0, libc::SECCOMP_RET_KILL_PROCESS),
            stmt(LOAD_WORD, 0, 0, NUMBER_AT),
        ];
        for (i, number) in ALLOWED.iter().enumerate() {
            // To the last statement, which allows; the one before it refuses.
            filter.push(stmt(JUMP_IF_EQUAL, allowed - i as u8, 0, *number as u32));
        }
        filter.push(stmt(
            RETURN,
            0,
            0,
            libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        ));
        filter.push(stmt(RETURN, 0, 0, libc::SECCOMP_RET_ALLOW));
        let program = sock_fprog {
            len: filter.len() as u16,
            filter: filter.as_mut_ptr(),
        };
        // SAFETY: both calls only read their arguments; `program` points at `filter`, which
        // lives through the call, and the kernel copies it.
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(failed("no new privileges"));
            }
            if libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program) != 0 {
                return Err(failed("the system call filter"));
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
#[path = "restrict_windows.rs"]
mod os;

#[cfg(not(any(
    target_os = "macos",
    windows,
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
mod os {
    pub(super) fn apply(_memory_bytes: u64) -> Result<(), String> {
        Err("this system has no restriction this program knows".into())
    }
}
