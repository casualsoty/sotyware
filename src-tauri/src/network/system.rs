//! What the system says about the network (ADR-076): the interfaces through
//! the `netdev` crate on every platform; the counters and the connections
//! through `/proc` (Linux) and the IP Helper API (Windows). macOS has byte
//! counters only (`netdev`) and no list of connections.

use std::collections::BTreeMap;

use super::model::{Address, Connection, Counters, Interface};

/// The counters have 32 bits here and start again at 4 GiB.
pub const WRAPS_AT_32_BITS: bool = cfg!(target_os = "macos");

/// The system's network, read on demand. Every call blocks briefly.
pub trait System: Send + Sync {
    fn interfaces(&self) -> Vec<Interface>;
    /// Counters by interface id, for the interfaces given.
    fn counters(&self, interfaces: &[Interface]) -> BTreeMap<String, Counters>;
    /// Every connection, or why they cannot be listed.
    fn connections(&self) -> Result<Vec<Connection>, String>;
    fn host_name(&self) -> Option<String>;
}

pub struct Native;

impl System for Native {
    fn interfaces(&self) -> Vec<Interface> {
        netdev::get_interfaces().into_iter().map(convert).collect()
    }

    fn counters(&self, interfaces: &[Interface]) -> BTreeMap<String, Counters> {
        counters(interfaces)
    }

    fn connections(&self) -> Result<Vec<Connection>, String> {
        connections()
    }

    fn host_name(&self) -> Option<String> {
        #[cfg(target_os = "linux")]
        let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
        #[cfg(windows)]
        let name = std::env::var("COMPUTERNAME").ok();
        #[cfg(not(any(windows, target_os = "linux")))]
        let name: Option<String> = None;
        name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
    }
}

fn convert(i: netdev::Interface) -> Interface {
    use netdev::interface::types::InterfaceType;
    let kind = match i.if_type {
        InterfaceType::Wireless80211 => "Wi-Fi".to_owned(),
        InterfaceType::Wwan | InterfaceType::Wwanpp | InterfaceType::Wwanpp2 => {
            "Mobile broadband".to_owned()
        }
        InterfaceType::GigabitEthernet
        | InterfaceType::FastEthernetT
        | InterfaceType::FastEthernetFx => "Ethernet".to_owned(),
        InterfaceType::Unknown | InterfaceType::UnknownWithValue(_) => "Other".to_owned(),
        other => other.name(),
    };
    // All zeros: the system does not know it.
    let mac = |m: netdev::MacAddr| (m.octets() != [0; 6]).then(|| m.to_string());
    let gateway = i.gateway.as_ref();
    Interface {
        name: i
            .friendly_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| i.name.clone()),
        description: i.description.clone().filter(|d| !d.is_empty()),
        kind,
        up: i.is_oper_up(),
        is_default: i.default,
        physical: i.is_physical(),
        counted: false,
        mac: i.mac_addr.and_then(mac),
        ipv4: i
            .ipv4
            .iter()
            .map(|n| Address {
                ip: n.addr().to_string(),
                prefix: n.prefix_len(),
            })
            .collect(),
        ipv6: i
            .ipv6
            .iter()
            .map(|n| Address {
                ip: n.addr().to_string(),
                prefix: n.prefix_len(),
            })
            .collect(),
        gateways: gateway
            .map(|g| {
                g.ipv4
                    .iter()
                    .map(ToString::to_string)
                    .chain(g.ipv6.iter().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        gateway_mac: gateway.and_then(|g| mac(g.mac_addr)),
        dns: i.dns_servers.iter().map(ToString::to_string).collect(),
        mtu: i.mtu,
        // Windows gives every bit set for "unknown".
        receive_speed: i.receive_speed.filter(|s| *s > 0 && *s != u64::MAX),
        transmit_speed: i.transmit_speed.filter(|s| *s > 0 && *s != u64::MAX),
        dhcp: i.dhcp_v4_enabled,
        id: i.name,
    }
}

#[cfg(target_os = "linux")]
fn counters(interfaces: &[Interface]) -> BTreeMap<String, Counters> {
    let mut all = std::fs::read_to_string("/proc/net/dev")
        .map(|t| super::model::parse_proc_net_dev(&t))
        .unwrap_or_default();
    all.retain(|id, _| interfaces.iter().any(|i| &i.id == id));
    all
}

#[cfg(windows)]
fn counters(interfaces: &[Interface]) -> BTreeMap<String, Counters> {
    windows::counters(interfaces)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn counters(interfaces: &[Interface]) -> BTreeMap<String, Counters> {
    netdev::get_interfaces()
        .into_iter()
        .filter(|n| interfaces.iter().any(|i| i.id == n.name))
        .filter_map(|n| {
            let s = n.stats?;
            Some((
                n.name,
                Counters {
                    rx_bytes: s.rx_bytes,
                    tx_bytes: s.tx_bytes,
                    ..Counters::default()
                },
            ))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn connections() -> Result<Vec<Connection>, String> {
    let mut found = Vec::new();
    let mut read = false;
    for (protocol, file) in [
        ("tcp", "tcp"),
        ("tcp", "tcp6"),
        ("udp", "udp"),
        ("udp", "udp6"),
    ] {
        // A kernel without IPv6 has no `tcp6`.
        if let Ok(text) = std::fs::read_to_string(format!("/proc/net/{file}")) {
            read = true;
            found.extend(
                text.lines()
                    .skip(1)
                    .filter_map(|l| super::model::parse_proc_socket(protocol, l)),
            );
        }
    }
    if !read {
        return Err("the system's list of connections could not be read".to_owned());
    }
    let owners = socket_owners();
    Ok(found
        .into_iter()
        .map(|(mut c, inode)| {
            if let Some((pid, name)) = owners.get(&inode) {
                c.pid = Some(*pid);
                c.program = Some(name.clone());
            }
            c
        })
        .collect())
}

/// Which process holds each socket, for the processes this user may look
/// into.
#[cfg(target_os = "linux")]
fn socket_owners() -> std::collections::HashMap<u64, (u32, String)> {
    let mut owners = std::collections::HashMap::new();
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return owners;
    };
    for p in processes.flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else {
            continue;
        };
        let mut name: Option<String> = None;
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = target
                .to_str()
                .and_then(|t| t.strip_prefix("socket:["))
                .and_then(|t| t.strip_suffix(']'))
                .and_then(|t| t.parse().ok())
            else {
                continue;
            };
            let name = name.get_or_insert_with(|| process_name(&p.path()));
            owners.entry(inode).or_insert_with(|| (pid, name.clone()));
        }
    }
    owners
}

/// The executable's file name, else the (shortened) name the kernel keeps.
#[cfg(target_os = "linux")]
fn process_name(process: &std::path::Path) -> String {
    std::fs::read_link(process.join("exe"))
        .ok()
        .and_then(|exe| Some(exe.file_name()?.to_string_lossy().into_owned()))
        .map(|n| n.trim_end_matches(" (deleted)").to_owned())
        .or_else(|| {
            let comm = std::fs::read_to_string(process.join("comm")).ok()?;
            Some(comm.trim().to_owned())
        })
        .unwrap_or_default()
}

#[cfg(windows)]
fn connections() -> Result<Vec<Connection>, String> {
    windows::connections()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn connections() -> Result<Vec<Connection>, String> {
    Err("connections are listed on Windows and Linux only".to_owned())
}

#[cfg(windows)]
mod windows {
    use std::collections::{BTreeMap, HashMap};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ConvertInterfaceGuidToLuid, GetExtendedTcpTable, GetExtendedUdpTable, GetIfEntry2,
        MIB_IF_ROW2, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
        MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::core::GUID;

    use super::super::model::{Connection, Counters, Interface, shown_ip, windows_tcp_state};

    pub fn counters(interfaces: &[Interface]) -> BTreeMap<String, Counters> {
        interfaces
            .iter()
            .filter_map(|i| Some((i.id.clone(), read_counters(&i.id)?)))
            .collect()
    }

    /// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, the adapter's name.
    fn parse_guid(text: &str) -> Option<GUID> {
        let hex: String = text
            .strip_prefix('{')?
            .strip_suffix('}')?
            .split('-')
            .collect();
        (hex.len() == 32)
            .then(|| u128::from_str_radix(&hex, 16).ok())
            .flatten()
            .map(GUID::from_u128)
    }

    fn read_counters(id: &str) -> Option<Counters> {
        let guid = parse_guid(id)?;
        // SAFETY: both structures are plain data the calls fill in; the
        // pointers live for the calls.
        let row = unsafe {
            let mut row: MIB_IF_ROW2 = std::mem::zeroed();
            if ConvertInterfaceGuidToLuid(&guid, &mut row.InterfaceLuid) != NO_ERROR
                || GetIfEntry2(&mut row) != NO_ERROR
            {
                return None;
            }
            row
        };
        Some(Counters {
            rx_bytes: row.InOctets,
            tx_bytes: row.OutOctets,
            rx_packets: Some(row.InUcastPkts + row.InNUcastPkts),
            tx_packets: Some(row.OutUcastPkts + row.OutNUcastPkts),
            rx_errors: Some(row.InErrors),
            tx_errors: Some(row.OutErrors),
            rx_dropped: Some(row.InDiscards),
            tx_dropped: Some(row.OutDiscards),
        })
    }

    /// Reads one of the owner tables: a row count, then the rows.
    ///
    /// # Safety
    /// `read` must fill the buffer with a `u32` count followed (at `Row`'s
    /// alignment) by that many `Row`s, or return an error.
    unsafe fn table<Row: Copy>(
        read: impl Fn(*mut core::ffi::c_void, *mut u32) -> u32,
    ) -> Result<Vec<Row>, String> {
        let mut size = 0u32;
        let mut buffer: Vec<u64> = Vec::new();
        // The table may grow between the two calls.
        for _ in 0..5 {
            let code = read(buffer.as_mut_ptr().cast(), &mut size);
            if code == ERROR_INSUFFICIENT_BUFFER {
                size += size / 4;
                buffer = vec![0; (size as usize).div_ceil(8)];
                continue;
            }
            if code != NO_ERROR {
                return Err(format!("Windows could not list the connections ({code})"));
            }
            if buffer.is_empty() {
                return Ok(Vec::new());
            }
            let start = size_of::<u32>().next_multiple_of(align_of::<Row>());
            let fits = (buffer.len() * 8 - start) / size_of::<Row>();
            // SAFETY: the buffer is 8-byte aligned and holds the count and
            // the rows (this function's contract); `fits` bounds the read.
            return Ok(unsafe {
                let base = buffer.as_ptr().cast::<u8>();
                let count = (*base.cast::<u32>()) as usize;
                std::slice::from_raw_parts(base.add(start).cast::<Row>(), count.min(fits)).to_vec()
            });
        }
        Err("the list of connections kept changing".to_owned())
    }

    unsafe fn tcp<Row: Copy>(family: u16) -> Result<Vec<Row>, String> {
        // SAFETY: the documented layout of the owner tables.
        unsafe {
            table(|buffer, size| {
                GetExtendedTcpTable(
                    buffer,
                    size,
                    0,
                    u32::from(family),
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            })
        }
    }

    unsafe fn udp<Row: Copy>(family: u16) -> Result<Vec<Row>, String> {
        // SAFETY: as above.
        unsafe {
            table(|buffer, size| {
                GetExtendedUdpTable(buffer, size, 0, u32::from(family), UDP_TABLE_OWNER_PID, 0)
            })
        }
    }

    pub fn connections() -> Result<Vec<Connection>, String> {
        let mut names = HashMap::new();
        let mut out = Vec::new();
        // Ports are in network byte order in the low 16 bits.
        let port = |p: u32| u16::from_be(p as u16);
        let v4 = |a: u32| IpAddr::V4(Ipv4Addr::from(a.to_ne_bytes()));
        let v6 = |a: [u8; 16]| IpAddr::V6(Ipv6Addr::from(a));
        let mut add =
            |protocol, local: (IpAddr, u16), remote: Option<(IpAddr, u16)>, state, pid: u32| {
                let program = names
                    .entry(pid)
                    .or_insert_with(|| match pid {
                        0 => String::new(),
                        4 => "System".to_owned(),
                        _ => crate::automation::process_name(pid),
                    })
                    .clone();
                out.push(Connection {
                    protocol,
                    local_ip: shown_ip(local.0),
                    local_port: local.1,
                    remote_ip: remote.map(|r| shown_ip(r.0)),
                    remote_port: remote.map(|r| r.1),
                    state,
                    program: (!program.is_empty()).then_some(program),
                    pid: (pid != 0).then_some(pid),
                });
            };
        let other_end =
            |ip: IpAddr, port: u16| (!(ip.is_unspecified() && port == 0)).then_some((ip, port));
        // SAFETY: each row type belongs to its family and table class.
        unsafe {
            for r in tcp::<MIB_TCPROW_OWNER_PID>(AF_INET)? {
                let state = windows_tcp_state(r.dwState);
                // A listening socket's other end is not meaningful.
                let remote = (state != "listening")
                    .then(|| other_end(v4(r.dwRemoteAddr), port(r.dwRemotePort)))
                    .flatten();
                let local = (v4(r.dwLocalAddr), port(r.dwLocalPort));
                add("tcp", local, remote, state, r.dwOwningPid);
            }
            for r in tcp::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)? {
                let state = windows_tcp_state(r.dwState);
                let remote = (state != "listening")
                    .then(|| other_end(v6(r.ucRemoteAddr), port(r.dwRemotePort)))
                    .flatten();
                let local = (v6(r.ucLocalAddr), port(r.dwLocalPort));
                add("tcp", local, remote, state, r.dwOwningPid);
            }
            for r in udp::<MIB_UDPROW_OWNER_PID>(AF_INET)? {
                let local = (v4(r.dwLocalAddr), port(r.dwLocalPort));
                add("udp", local, None, "open", r.dwOwningPid);
            }
            for r in udp::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)? {
                let local = (v6(r.ucLocalAddr), port(r.dwLocalPort));
                add("udp", local, None, "open", r.dwOwningPid);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real system, read only: whatever machine runs the tests, the
    /// calls answer and agree with each other.
    #[test]
    fn the_system_answers() {
        let list = Native.interfaces();
        let counters = Native.counters(&list);
        for id in counters.keys() {
            assert!(list.iter().any(|i| &i.id == id), "{id}");
        }
        if cfg!(any(windows, target_os = "linux")) {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let all = Native.connections().unwrap();
            let own = all
                .iter()
                .find(|c| c.protocol == "tcp" && c.local_port == port && c.state == "listening")
                .expect("this test's own listening socket");
            assert_eq!(own.local_ip, "127.0.0.1");
            assert_eq!(own.pid, Some(std::process::id()));
            assert!(own.program.as_deref().is_some_and(|p| !p.is_empty()));
            assert_eq!(own.remote_ip, None);
        } else {
            assert!(Native.connections().is_err());
        }
    }
}
