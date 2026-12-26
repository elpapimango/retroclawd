//! The priority of the thread that runs the machine.
//!
//! A frame has to be ready on time, but at the normal priority another busy program can take the processor away in the middle of one: Windows then
//! leaves the thread waiting for some milliseconds, now and then also when another core is free (issue 276, `docs/bench/amiga-cd32.md`).
//! One step above normal ends that. The thread sleeps between frames, so other programs keep nearly all of the processor.

/// Puts the calling thread one step above the normal priority. Only on Windows; elsewhere it does nothing. A refusal is not an error: the
/// machine then runs as before.
pub fn raise_this_thread() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        // SAFETY: the pseudo handle of the calling thread is always valid.
        if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
            tracing::debug!(
                "the emulation thread keeps the normal priority: {}",
                std::io::Error::last_os_error()
            );
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};

    #[test]
    fn only_the_calling_thread_is_raised() {
        // SAFETY: the pseudo handle of the calling thread is always valid.
        let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = priority();
        let raised = std::thread::spawn(move || {
            super::raise_this_thread();
            (priority(), std::thread::spawn(priority).join().unwrap())
        });
        assert_eq!(
            raised.join().unwrap(),
            (1, 0),
            "the raised thread, and one it starts"
        );
        assert_eq!(priority(), before);
    }
}
