//! What one update check leaves behind in the process that makes it: private
//! memory after `winget upgrade`, and after asking the Windows Update agent
//! in this process. Changes nothing on the computer.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess};
use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};
use windows::core::{BSTR, Result};

fn report(what: &str) {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the structure is passed with its size.
    let read = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&memory) as u32,
        )
    };
    match read {
        Ok(()) => println!(
            "{what:<34} {:>7.2} MiB private",
            memory.PrivateUsage as f64 / 1_048_576.0
        ),
        Err(err) => println!("{what}: {err}"),
    }
}

fn winget() {
    let output = Command::new("cmd.exe")
        .args(["/d", "/c"])
        .raw_arg("winget upgrade --include-unknown --disable-interactivity")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .output();
    match output {
        Ok(output) => println!("  (winget printed {} bytes)", output.stdout.len()),
        Err(err) => println!("  (winget: {err})"),
    }
}

fn windows_update() -> Result<()> {
    // SAFETY: plain COM calls on a thread that initialized COM.
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
        let searcher = session.CreateUpdateSearcher()?;
        let result = searcher.Search(&BSTR::from("IsInstalled=0 and Type='Software'"))?;
        println!("  ({} updates)", result.Updates()?.Count()?);
    }
    Ok(())
}

fn main() -> Result<()> {
    // SAFETY: balanced by the call at the end.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    report("start");
    for round in 1..=2 {
        winget();
        report(&format!("after winget {round}"));
    }
    for round in 1..=3 {
        let began = Instant::now();
        windows_update()?;
        println!("  (took {:.1} s)", began.elapsed().as_secs_f32());
        report(&format!("after Windows Update {round}"));
    }
    sleep(Duration::from_secs(20));
    report("20 s later");
    // SAFETY: every COM object of this thread is released.
    unsafe { CoUninitialize() };
    sleep(Duration::from_secs(5));
    report("after closing COM");
    Ok(())
}
