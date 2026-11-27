//! Which processes run: the one behind a loopback connection and its
//! ancestors, and (for calls) the name of a process and of those above it.

use std::collections::HashMap;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Further up than any shell chain goes.
const DEPTH: usize = 12;

#[derive(Clone, Debug)]
pub struct Process {
    pub parent: u32,
    /// The executable's file name.
    pub name: String,
}

/// Every process by its id.
pub fn snapshot() -> HashMap<u32, Process> {
    let mut found = HashMap::new();
    // SAFETY: the snapshot handle is closed before return; the entry has its
    // size set and is only read after a successful call.
    unsafe {
        let Ok(handle) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(handle, &mut entry);
        while more.is_ok() {
            let length = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            found.insert(
                entry.th32ProcessID,
                Process {
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..length]),
                },
            );
            more = Process32NextW(handle, &mut entry);
        }
        let _ = CloseHandle(handle);
    }
    found
}

/// `process` and its ancestors, nearest first, up to the shell, which is not
/// anybody's terminal.
pub fn lineage(all: &HashMap<u32, Process>, process: u32) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut next = process;
    while chain.len() < DEPTH && next != 0 && !chain.contains(&next) {
        let Some(found) = all.get(&next) else { break };
        if found.name.eq_ignore_ascii_case("explorer.exe") {
            break;
        }
        chain.push(next);
        next = found.parent;
    }
    chain
}

/// The process whose loopback connection goes from `client_port` to
/// `server_port`.
fn owner(client_port: u16, server_port: u16) -> Option<u32> {
    let family = u32::from(AF_INET.0);
    let mut size = 0u32;
    // SAFETY: the first call asks for the size; the second gets a buffer of
    // at least that many bytes, aligned for the table's `u32` fields.
    let buffer = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        );
        // Room for connections made meanwhile.
        size += 4096;
        let mut buffer = vec![0u32; size as usize / 4 + 1];
        let status = GetExtendedTcpTable(
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        );
        if status != 0 {
            return None;
        }
        buffer
    };
    let count = buffer.first().copied()? as usize;
    // The rows follow the count; ports are in network order in the low word.
    let port = |value: u32| u16::from_be(value as u16);
    let words = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
    (0..count).find_map(|index| {
        let at = 1 + index * words;
        let row = buffer.get(at..at + words)?;
        // dwState, dwLocalAddr, dwLocalPort, dwRemoteAddr, dwRemotePort, dwOwningPid.
        (port(row[2]) == client_port && port(row[4]) == server_port).then_some(row[5])
    })
}

/// The processes behind a connection to `server_port`, nearest first.
pub fn of_connection(client_port: u16, server_port: u16) -> Vec<u32> {
    owner(client_port, server_port)
        .map(|process| lineage(&snapshot(), process))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    #[test]
    fn finds_the_process_behind_a_loopback_connection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _served = listener.accept().unwrap();
        let chain = of_connection(
            client.local_addr().unwrap().port(),
            listener.local_addr().unwrap().port(),
        );
        assert_eq!(chain.first(), Some(&std::process::id()));
    }

    #[test]
    fn a_lineage_stops_at_the_shell_and_at_loops() {
        let process = |parent, name: &str| Process {
            parent,
            name: name.to_owned(),
        };
        let all = HashMap::from([
            (1, process(2, "curl.exe")),
            (2, process(3, "bash.exe")),
            (3, process(9, "WindowsTerminal.exe")),
            (9, process(0, "Explorer.EXE")),
            (5, process(6, "a")),
            (6, process(5, "b")),
        ]);
        assert_eq!(lineage(&all, 1), [1, 2, 3]);
        assert_eq!(lineage(&all, 5), [5, 6]);
    }
}
