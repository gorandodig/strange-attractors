//! Release builds use the Windows GUI subsystem, so starting the app opens no console window.
//! Started from a terminal, it attaches to that terminal so `--help`, `--screenshot` and error
//! messages still print there.
#![expect(
    unsafe_code,
    reason = "one Win32 call, which windows-sys exposes as unsafe"
)]

use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

pub fn attach_parent_console() {
    // SAFETY: AttachConsole takes a process id and has no other preconditions. It fails
    // harmlessly when there is no parent console (started from Explorer) or when the process
    // already has one (debug builds use the console subsystem).
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
