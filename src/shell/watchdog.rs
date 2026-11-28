//! Watchdog: a second, tiny copy of kiradock.exe whose only job is to put the taskbar back if
//! the dock dies in a way it can't clean up after itself (killed from Task Manager, a hard
//! crash, `taskkill /f`). The panic hook in app/mod.rs covers Rust panics; this covers the rest.
//!
//! The dock starts it as `kiradock.exe --watchdog <dock pid>`. The watchdog opens a handle to
//! the dock process and blocks in `WaitForSingleObject` — the OS wakes it when the dock exits,
//! so it uses no CPU meanwhile. Then it checks the saved-setting file: a clean exit deletes it,
//! so if it's still there (and was written by our dock) the dock died mid-run and the
//! watchdog restores from it.
//!
//! It creates no window and loads no graphics, so it stays around 1 MB.
//! Not covered: "End process tree" in Task Manager kills both; then the next Kiradock start
//! (which reads the leftover file) or `kiradock --restore-taskbar` fixes it.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// Process creation flag: don't give the child a console window (matters for debug builds,
/// which are console programs).
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Start the watchdog for this (dock) process. Not fatal if it fails; we just lose the
/// crash safety net, so say so.
pub fn spawn() {
    let result = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .arg("--watchdog")
            .arg(std::process::id().to_string())
            .creation_flags(CREATE_NO_WINDOW)
            // No inherited console handles: the watchdog may outlive our console.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    });
    // Dropping the `Child` handle doesn't stop the process; it keeps running on its own.
    if let Err(e) = result {
        eprintln!("watchdog didn't start ({e}); a hard crash would leave the taskbar auto-hidden");
    }
}

/// Watchdog side: wait for the dock to exit, then restore the taskbar if it didn't.
pub fn run(dock_pid: u32) {
    unsafe {
        // SYNCHRONIZE = "may wait on this process", the least access we can ask for.
        // If opening fails the dock is already gone, so skip straight to the check.
        // (A recycled PID is possible in theory, but the dock only just started us.)
        if let Ok(dock) = OpenProcess(PROCESS_SYNCHRONIZE, false, dock_pid) {
            WaitForSingleObject(dock, INFINITE);
            let _ = CloseHandle(dock);
        }
    }
    // Only a file our dock wrote: see `restore_leftover`.
    crate::shell::taskbar::restore_leftover(Some(dock_pid));
}
