//! Whose program is calling: a process that this engine or its sign-in helper started (an agent's
//! CLI, or anything such a CLI runs) is not the user's. Known on Windows, where the system says which
//! process has a connection; elsewhere nothing is refused for this. It keeps an agent from acting as
//! the user by accident (a CLI that reads the user's own MCP settings by itself), not one that is out
//! to: agents run with the user's rights.

use std::sync::Arc;

use crate::client_tokens::transport::Connection;
use crate::engine::Engine;

#[nolog]
pub async fn is_an_agents(engine: &Arc<Engine>, connection: &Arc<Connection>) -> bool {
    #[cfg(windows)]
    {
        use crate::credential_bridge::process_stamp;
        let me = std::process::id();
        let mut starters: Vec<(u32, u64)> = process_stamp(me).map(|born| (me, born)).into_iter().collect();
        starters.extend(engine.credential_bridge.helpers().into_iter().map(|(_, helper)| helper));
        let (peer, here) = (connection.peer.port(), connection.local_port());
        tokio::task::spawn_blocking(move || {
            let Some(caller) = here.and_then(|here| owner_of(peer, here)) else { return false };
            descends(caller, &starters, &parents(), process_stamp)
        }).await.unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = (engine, connection);
        false
    }
}

/// Was `pid` started, directly or through others, by one of `starters` (pid and creation time)? A
/// starter itself is not: the engine is no agent.
///
/// A process keeps the pid of its parent after that one has ended, and Windows gives the pid out again:
/// Explorer's own parent ends right after sign-in. So a parent counts only when it is not younger than
/// its child, and a time that cannot be read ends the chain: a wrong refusal is worse here than a miss.
#[cfg(any(windows, test))]
#[nolog]
pub(super) fn descends(pid: u32, starters: &[(u32, u64)], parents: &std::collections::HashMap<u32, u32>, born: impl Fn(u32) -> Option<u64>) -> bool {
    let Some(mut child) = born(pid).map(|at| (pid, at)) else { return false };
    if starters.contains(&child) {
        return false;
    }
    for _ in 0..64 {
        let Some(parent) = parents.get(&child.0).copied().filter(|parent| *parent != 0 && *parent != child.0) else { return false };
        let Some(at) = born(parent).filter(|at| *at <= child.1) else { return false };
        child = (parent, at);
        if starters.contains(&child) {
            return true;
        }
    }
    false
}

/// The process at the other end of a loopback connection: the one whose own port is `from` and
/// whose peer is `to`.
#[cfg(windows)]
#[nolog]
fn owner_of(from: u16, to: u16) -> Option<u32> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS};
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    let mut size = 0u32;
    unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
    for _ in 0..4 {
        size = size.saturating_add(16 * 1024);
        // u32s: the table is made of them
        let mut table = vec![0u32; size as usize / 4 + 1];
        size = (table.len() * 4) as u32;
        let failed = unsafe { GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
        if failed != 0 {
            continue; // it grew meanwhile
        }
        let width = std::mem::size_of::<MIB_TCPROW_OWNER_PID>() / 4;
        let port = |raw: u32| u16::from_be(raw as u16);
        return table[1..].chunks_exact(width).take(table[0] as usize)
            .map(|row| unsafe { std::ptr::read_unaligned(row.as_ptr().cast::<MIB_TCPROW_OWNER_PID>()) })
            .find(|row| port(row.dwLocalPort) == from && port(row.dwRemotePort) == to).map(|row| row.dwOwningPid);
    }
    None
}

#[cfg(windows)]
#[nolog]
fn parents() -> std::collections::HashMap<u32, u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut found = std::collections::HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            found.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    found
}
