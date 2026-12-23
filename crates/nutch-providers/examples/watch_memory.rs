//! Follows the memory of a running process without touching it, one line a
//! sample: private bytes, private working set, how much of it is thread
//! stacks, threads and handles. Says which libraries came and went, and which
//! blocks grew whenever private bytes moved by half a megabyte.
//!
//! `watch_memory <process id> <minutes> <seconds between samples>`

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, VirtualQueryEx,
};
use windows::Win32::System::ProcessStatus::{
    GetModuleBaseNameW, GetProcessMemoryInfo, K32EnumProcessModules, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    GetProcessHandleCount, GetThreadDescription, OpenProcess, OpenThread,
    PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_READ,
    THREAD_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};
use windows::core::Result;

const MIB: f64 = 1_048_576.0;

/// One reservation of private memory.
#[derive(Clone, Copy, Default)]
struct Block {
    reserved: usize,
    committed: usize,
    stack: bool,
}

fn time() -> String {
    // SAFETY: no arguments.
    let now = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
}

fn memory(process: HANDLE) -> Result<(usize, usize)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    // SAFETY: the structure is passed with its size.
    unsafe {
        GetProcessMemoryInfo(
            process,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&counters) as u32,
        )?;
    }
    Ok((counters.PrivateUsage, counters.PrivateWorkingSetSize))
}

fn blocks(process: HANDLE) -> BTreeMap<usize, Block> {
    let mut blocks: BTreeMap<usize, Block> = BTreeMap::new();
    let mut address = 0usize;
    loop {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: only asks about the address; the size matches.
        let read = unsafe {
            VirtualQueryEx(
                process,
                Some(address as *const _),
                &mut region,
                size_of_val(&region),
            )
        };
        if read == 0 || region.RegionSize == 0 {
            return blocks;
        }
        if region.State != MEM_FREE && region.Type == MEM_PRIVATE {
            let block = blocks.entry(region.AllocationBase as usize).or_default();
            block.reserved += region.RegionSize;
            if region.State == MEM_COMMIT {
                block.committed += region.RegionSize;
                block.stack |= region.Protect.contains(PAGE_GUARD);
            }
        }
        address = region.BaseAddress as usize + region.RegionSize;
    }
}

fn modules(process: HANDLE) -> BTreeSet<String> {
    let mut handles = vec![HMODULE::default(); 1024];
    let mut needed = 0;
    // SAFETY: the buffer is passed with its size in bytes.
    let read = unsafe {
        K32EnumProcessModules(
            process,
            handles.as_mut_ptr(),
            size_of_val(handles.as_slice()) as u32,
            &mut needed,
        )
    };
    if !read.as_bool() {
        return BTreeSet::new();
    }
    handles.truncate(needed as usize / size_of::<HMODULE>());
    handles
        .into_iter()
        .map(|module| {
            let mut name = [0u16; 260];
            // SAFETY: a buffer of its own length.
            let length = unsafe { GetModuleBaseNameW(process, Some(module), &mut name) };
            String::from_utf16_lossy(&name[..length as usize]).to_lowercase()
        })
        .collect()
}

/// The names of the threads, each with how many bear it.
fn threads(id: u32) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    // SAFETY: the snapshot and every thread handle are closed here.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
            return found;
        };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == id {
                let mut name = String::new();
                if let Ok(thread) =
                    OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, entry.th32ThreadID)
                {
                    if let Ok(text) = GetThreadDescription(thread) {
                        name = text.to_string().unwrap_or_default();
                        windows::Win32::Foundation::LocalFree(Some(
                            windows::Win32::Foundation::HLOCAL(text.0.cast()),
                        ));
                    }
                    let _ = CloseHandle(thread);
                }
                *found.entry(name).or_default() += 1;
            }
            more = Thread32Next(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

fn main() -> Result<()> {
    let mut numbers = std::env::args().skip(1).filter_map(|n| n.parse().ok());
    let id: u32 = numbers.next().expect("a process id");
    let minutes = numbers.next().unwrap_or(1);
    let every = Duration::from_secs(u64::from(numbers.next().unwrap_or(15).max(5)));
    // SAFETY: only for reading; closed when this process ends.
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SYNCHRONIZE,
            false,
            id,
        )?
    };
    let mut out = std::io::stdout();
    let until = Instant::now() + Duration::from_secs(u64::from(minutes) * 60);
    let (mut known, mut names) = (BTreeSet::new(), BTreeMap::new());
    let mut before = BTreeMap::<usize, Block>::new();
    let mut last = 0usize;
    // SAFETY: the handle is open.
    while unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT {
        let (private, resident) = memory(process)?;
        let now = blocks(process);
        let stacks: usize = now.values().filter(|b| b.stack).map(|b| b.committed).sum();
        let mut handles = 0;
        // SAFETY: a valid out pointer.
        let _ = unsafe { GetProcessHandleCount(process, &mut handles) };
        let named = threads(id);
        println!(
            "{} private {:.2} resident {:.2} stacks {:.2} threads {} handles {handles}",
            time(),
            private as f64 / MIB,
            resident as f64 / MIB,
            stacks as f64 / MIB,
            named.values().sum::<usize>(),
        );
        let loaded = modules(process);
        if known.is_empty() {
            println!("  libraries: {loaded:?}");
        } else if loaded != known {
            println!(
                "  libraries: came {:?}, went {:?}",
                loaded.difference(&known).collect::<Vec<_>>(),
                known.difference(&loaded).collect::<Vec<_>>()
            );
        }
        known = loaded;
        if named != names {
            println!("  threads: {named:?}");
            names = named;
        }
        if private.abs_diff(last) > 512 * 1024 {
            let mut moved: Vec<(isize, usize, Block)> = now
                .iter()
                .map(|(base, block)| (*base, *block))
                .chain(
                    before
                        .iter()
                        .filter(|(base, _)| !now.contains_key(base))
                        .map(|(base, block)| {
                            (
                                *base,
                                Block {
                                    committed: 0,
                                    ..*block
                                },
                            )
                        }),
                )
                .map(|(base, block)| {
                    let was = before.get(&base).map_or(0, |b| b.committed);
                    (block.committed as isize - was as isize, base, block)
                })
                .filter(|(change, ..)| change.unsigned_abs() >= 64 * 1024)
                .collect();
            moved.sort_by_key(|(change, ..)| std::cmp::Reverse(change.unsigned_abs()));
            for (change, base, block) in moved.into_iter().take(25) {
                println!(
                    "  {:+8} KiB at {base:#x}: {} of {} KiB committed{}",
                    change / 1024,
                    block.committed / 1024,
                    block.reserved / 1024,
                    if block.stack { ", stack" } else { "" }
                );
            }
            last = private;
            before = now;
        }
        let _ = out.flush();
        if Instant::now() + every > until {
            break;
        }
        sleep(every);
    }
    Ok(())
}
