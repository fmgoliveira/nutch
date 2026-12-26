//! What happens when the island crashes: the log says where, and a new island
//! takes its place.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

/// Passed with the process id of the crashed island.
const RESTARTED_ARG: &str = "--restarted-after";

/// How long an island must have run for another to replace it, so that one that
/// crashes at its start does not go on for ever; longer for a replacement.
const LASTED: Duration = Duration::from_secs(60);
const LASTED_AGAIN: Duration = Duration::from_secs(10 * 60);

/// How long a new island waits for the crashed one to be gone.
const PATIENCE_MS: u32 = 15_000;

static STARTED: OnceLock<Instant> = OnceLock::new();
static CRASHED: AtomicBool = AtomicBool::new(false);

/// The process id after [`RESTARTED_ARG`].
fn crashed(args: impl Iterator<Item = String>) -> Option<u32> {
    args.skip_while(|arg| arg != RESTARTED_ARG)
        .nth(1)?
        .parse()
        .ok()
}

/// In a new island that replaces a crashed one: waits until that one has let go
/// of what only one island can hold.
pub fn wait_for_crashed() {
    let Some(process) = crashed(std::env::args()) else {
        return;
    };
    // SAFETY: the handle is closed after its one use. No process means it is
    // gone already.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
            WaitForSingleObject(handle, PATIENCE_MS);
            let _ = CloseHandle(handle);
        }
    }
}

/// Logs crashes from here on, and in a release build restarts the island.
pub fn watch() {
    let _ = STARTED.set(Instant::now());
    if let Some(process) = crashed(std::env::args()) {
        log::warn!("this island replaces process {process}, which crashed");
    }
    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map_or_else(|| "an unknown place".to_owned(), ToString::to_string);
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_owned();
        let message = info.payload_as_str().unwrap_or("no message");
        log::error!("crash in thread {name} at {place}: {}", brief(message));
        // Elsewhere a panic ends its thread, not the process.
        if cfg!(panic = "abort") {
            restart();
        }
    }));
    // SAFETY: a function that lives as long as the process.
    unsafe { SetUnhandledExceptionFilter(Some(unhandled)) };
}

/// A panic message fit for the log: without the text a string operation failed
/// on, which can be anything the island shows, and not long.
fn brief(message: &str) -> String {
    let message = message.split(" of `").next().unwrap_or_default();
    message.chars().take(300).collect()
}

/// A crash outside Rust, such as in a driver's library.
unsafe extern "system" fn unhandled(info: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes valid pointers for the time of the call.
    let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
    if let Some(record) = record {
        log::error!(
            "crash: exception {:#010x} at {:p}",
            record.ExceptionCode.0,
            record.ExceptionAddress
        );
    }
    restart();
    // Windows' own error report still sees it.
    EXCEPTION_CONTINUE_SEARCH
}

/// Starts a new island, which waits for this one to end.
pub fn restart() {
    if CRASHED.swap(true, Ordering::SeqCst) {
        return;
    }
    let replacement = crashed(std::env::args()).is_some();
    let ran = STARTED.get().map_or(Duration::ZERO, Instant::elapsed);
    if !worth_it(replacement, ran) {
        log::error!(
            "not restarting: this island ran for only {} s",
            ran.as_secs()
        );
        return;
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(at) = args.iter().position(|arg| arg == RESTARTED_ARG) {
        args.drain(at..args.len().min(at + 2));
    }
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(args)
            .arg(RESTARTED_ARG)
            .arg(std::process::id().to_string())
            .spawn()
    });
    match started {
        Ok(_) => log::info!("starting a new island"),
        Err(err) => log::error!("cannot start a new island: {err}"),
    }
}

fn worth_it(replacement: bool, ran: Duration) -> bool {
    ran >= if replacement { LASTED_AGAIN } else { LASTED }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_crashed_process() {
        let args = |list: &[&str]| crashed(list.iter().map(ToString::to_string));
        assert_eq!(args(&["nutch.exe"]), None);
        assert_eq!(args(&["nutch.exe", RESTARTED_ARG]), None);
        assert_eq!(args(&["nutch.exe", RESTARTED_ARG, "42"]), Some(42));
    }

    #[test]
    fn an_island_that_keeps_crashing_is_left_alone() {
        assert!(!worth_it(false, Duration::from_secs(5)));
        assert!(worth_it(false, Duration::from_secs(120)));
        assert!(!worth_it(true, Duration::from_secs(120)));
        assert!(worth_it(true, Duration::from_secs(3600)));
    }

    #[test]
    fn the_text_a_panic_was_about_stays_out_of_the_log() {
        assert_eq!(
            brief("end byte index 9 is out of bounds of `my code is 123`"),
            "end byte index 9 is out of bounds"
        );
    }
}
