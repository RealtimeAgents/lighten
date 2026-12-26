//! Work that gives way: what looks into a recording runs beside the policy that plays, and on a computer
//! with little to spare that one's actions would land later for it.

use std::cell::Cell;
use std::process::Child;

/// How far it steps back, as `nice` counts: it still gets on where nothing else wants the processor.
#[cfg(unix)]
const NICE: libc::c_int = 10;

thread_local! {
    static GIVES_WAY: Cell<bool> = const { Cell::new(false) };
}

/// This thread gives way to others from here on, and so does every process of a policy it starts. For a
/// thread that is there for such work alone. What the system does not let it do is left as it is.
pub fn give_way() {
    GIVES_WAY.set(true);
    // SAFETY: each call names this very thread and a priority the system knows.
    #[cfg(target_os = "macos")]
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    // SAFETY: as above.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, NICE);
    }
    // SAFETY: as above.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading as threads;
        threads::SetThreadPriority(
            threads::GetCurrentThread(),
            threads::THREAD_PRIORITY_BELOW_NORMAL,
        );
    }
}

/// A process that this thread has just started: it gives way as the thread does.
pub(crate) fn started(child: &Child) {
    if !GIVES_WAY.get() {
        return;
    }
    // SAFETY: the process is this one's own child and has not been waited for.
    #[cfg(unix)]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, child.id() as libc::id_t, NICE);
    }
    // SAFETY: the handle is the child's, which lives through the call.
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Threading as threads;
        threads::SetPriorityClass(child.as_raw_handle(), threads::BELOW_NORMAL_PRIORITY_CLASS);
    }
}
