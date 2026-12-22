//! Pure rules of the Network page (ADR-076): what an interface, a counter,
//! a connection and an hour of traffic are, how counters become traffic,
//! and how the system's texts and the test server's answers are read.

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::Serialize;

/// An hour, in milliseconds: the width of a history bucket.
pub const HOUR_MS: i64 = 3_600_000;
/// How long the history is kept.
pub const KEEP_MS: i64 = 400 * 24 * HOUR_MS;
/// The most connections returned at once; the rest are only counted.
pub const MAX_CONNECTIONS: usize = 1000;

/// One address of an interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub ip: String,
    pub prefix: u8,
}

/// One network interface as the system describes it now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    /// The system's name: the key of its counters and its history.
    pub id: String,
    /// What people call it ("Wi-Fi" on Windows), else the system's name.
    pub name: String,
    pub description: Option<String>,
    /// The kind in words ("Ethernet", "Wi-Fi", "Tunnel").
    pub kind: String,
    /// Up and able to pass traffic.
    pub up: bool,
    /// The one the default route uses.
    pub is_default: bool,
    /// A network card, not a bridge, tunnel or loopback.
    pub physical: bool,
    /// Its traffic counts towards the computer's total ([`mark_counted`]).
    pub counted: bool,
    pub mac: Option<String>,
    pub ipv4: Vec<Address>,
    pub ipv6: Vec<Address>,
    pub gateways: Vec<String>,
    pub gateway_mac: Option<String>,
    pub dns: Vec<String>,
    pub mtu: Option<u32>,
    /// Link speeds in bits per second.
    pub receive_speed: Option<u64>,
    pub transmit_speed: Option<u64>,
    pub dhcp: Option<bool>,
}

/// Chooses the interfaces whose traffic adds up to the computer's: the
/// network cards. A VPN's or a bridge's traffic also passes through a card,
/// so counting both would count it twice. Without any card (a container),
/// the default route's interface.
pub fn mark_counted(interfaces: &mut [Interface]) {
    let any = interfaces.iter().any(|i| i.physical);
    for i in interfaces {
        i.counted = if any { i.physical } else { i.is_default };
    }
}

/// An interface's counters since the system started it. What a platform
/// does not count is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: Option<u64>,
    pub tx_packets: Option<u64>,
    pub rx_errors: Option<u64>,
    pub tx_errors: Option<u64>,
    pub rx_dropped: Option<u64>,
    pub tx_dropped: Option<u64>,
}

/// What passed between two readings of one counter. A counter that went
/// down started again (the interface was reset, the computer slept): then
/// what it counted since. Where counters have 32 bits (macOS), going down
/// means they wrapped.
pub fn counter_delta(before: u64, now: u64, wraps_at_32_bits: bool) -> u64 {
    if now >= before {
        now - before
    } else if wraps_at_32_bits && before <= u64::from(u32::MAX) {
        now + (1 << 32) - before
    } else {
        now
    }
}

/// The start of the hour `ms` is in.
pub fn hour_of(ms: i64) -> i64 {
    ms.div_euclid(HOUR_MS) * HOUR_MS
}

/// Bytes received and sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub rx: u64,
    pub tx: u64,
}

impl Traffic {
    pub fn add(&mut self, other: Traffic) {
        self.rx = self.rx.saturating_add(other.rx);
        self.tx = self.tx.saturating_add(other.tx);
    }
}

/// Turns counter readings into traffic per hour and interface, kept until
/// it is saved.
#[derive(Default)]
pub struct Recorder {
    last: BTreeMap<String, (u64, u64)>,
    pending: BTreeMap<(i64, String), Traffic>,
}

impl Recorder {
    /// Takes a reading of the counted interfaces: (id, name, counters). The
    /// first reading of an interface is only where counting starts.
    pub fn record<'a>(
        &mut self,
        now_ms: i64,
        wraps_at_32_bits: bool,
        readings: impl IntoIterator<Item = (&'a str, &'a str, &'a Counters)>,
    ) {
        for (id, name, c) in readings {
            let before = self.last.insert(id.to_owned(), (c.rx_bytes, c.tx_bytes));
            let Some((rx, tx)) = before else { continue };
            let t = Traffic {
                rx: counter_delta(rx, c.rx_bytes, wraps_at_32_bits),
                tx: counter_delta(tx, c.tx_bytes, wraps_at_32_bits),
            };
            if t != Traffic::default() {
                self.pending
                    .entry((hour_of(now_ms), name.to_owned()))
                    .or_default()
                    .add(t);
            }
        }
    }

    /// Forgets where counting was: traffic until the next reading does not
    /// count (the feature was off, the history was cleared).
    pub fn restart(&mut self) {
        self.last.clear();
        self.pending.clear();
    }

    pub fn pending(&self) -> Vec<HourRow> {
        self.pending
            .iter()
            .map(|((hour, name), t)| HourRow {
                hour_ms: *hour,
                interface: name.clone(),
                traffic: *t,
            })
            .collect()
    }

    pub fn saved(&mut self) {
        self.pending.clear();
    }
}

/// One interface's traffic in one hour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourRow {
    pub hour_ms: i64,
    pub interface: String,
    pub traffic: Traffic,
}

/// One hour of the computer's traffic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hour {
    pub start_ms: i64,
    pub rx: u64,
    pub tx: u64,
}

/// One interface's share of a period.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub name: String,
    pub rx: u64,
    pub tx: u64,
}

/// Adds rows up by hour (oldest first) and by interface (most first).
pub fn summarize(rows: &[HourRow]) -> (Vec<Hour>, Vec<Share>) {
    let mut hours: BTreeMap<i64, Traffic> = BTreeMap::new();
    let mut shares: BTreeMap<&str, Traffic> = BTreeMap::new();
    for r in rows {
        hours.entry(r.hour_ms).or_default().add(r.traffic);
        shares.entry(&r.interface).or_default().add(r.traffic);
    }
    let hours = hours
        .into_iter()
        .map(|(start_ms, t)| Hour {
            start_ms,
            rx: t.rx,
            tx: t.tx,
        })
        .collect();
    let mut shares: Vec<Share> = shares
        .into_iter()
        .map(|(name, t)| Share {
            name: name.to_owned(),
            rx: t.rx,
            tx: t.tx,
        })
        .collect();
    shares.sort_by_key(|s| std::cmp::Reverse(s.rx.saturating_add(s.tx)));
    (hours, shares)
}

/// A TCP connection or a UDP socket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// `tcp` or `udp`.
    pub protocol: &'static str,
    pub local_ip: String,
    pub local_port: u16,
    /// `None` when it has no other end (listening, most UDP sockets).
    pub remote_ip: Option<String>,
    pub remote_port: Option<u16>,
    pub state: &'static str,
    /// The program's file name; `None` when the system does not tell
    /// (another user's program).
    pub program: Option<String>,
    pub pid: Option<u32>,
}

/// The state's name from its number in Linux' `/proc/net/tcp`.
#[cfg(any(target_os = "linux", test))]
pub fn linux_tcp_state(state: u8) -> &'static str {
    match state {
        1 => "established",
        2 => "syn-sent",
        3 | 12 => "syn-received",
        4 => "fin-wait-1",
        5 => "fin-wait-2",
        6 => "time-wait",
        7 => "closed",
        8 => "close-wait",
        9 => "last-ack",
        10 => "listening",
        11 => "closing",
        _ => "unknown",
    }
}

/// The state's name from its number in Windows' TCP table
/// (`MIB_TCP_STATE`).
#[cfg(any(windows, test))]
pub fn windows_tcp_state(state: u32) -> &'static str {
    match state {
        1 | 12 => "closed",
        2 => "listening",
        3 => "syn-sent",
        4 => "syn-received",
        5 => "established",
        6 => "fin-wait-1",
        7 => "fin-wait-2",
        8 => "close-wait",
        9 => "closing",
        10 => "last-ack",
        11 => "time-wait",
        _ => "unknown",
    }
}

/// An address as people write it: an IPv4 one inside IPv6 as IPv4.
#[cfg(any(windows, target_os = "linux", test))]
pub fn shown_ip(ip: IpAddr) -> String {
    ip.to_canonical().to_string()
}

/// One line of `/proc/net/{tcp,tcp6,udp,udp6}`: the connection and its
/// socket's inode, by which the program is found.
#[cfg(any(target_os = "linux", test))]
pub fn parse_proc_socket(protocol: &'static str, line: &str) -> Option<(Connection, u64)> {
    let mut f = line.split_whitespace();
    let (_, local, remote, state) = (f.next()?, f.next()?, f.next()?, f.next()?);
    // Queues, timer, retransmissions, user, timeout; then the inode.
    let inode = f.nth(5)?.parse().ok()?;
    let (local_ip, local_port) = parse_proc_address(local)?;
    let (remote_ip, remote_port) = parse_proc_address(remote)?;
    let state = u8::from_str_radix(state, 16).ok()?;
    let connected = !(remote_ip.is_unspecified() && remote_port == 0);
    Some((
        Connection {
            protocol,
            local_ip: shown_ip(local_ip),
            local_port,
            remote_ip: connected.then(|| shown_ip(remote_ip)),
            remote_port: connected.then_some(remote_port),
            state: match (protocol, connected) {
                ("udp", true) => "connected",
                ("udp", false) => "open",
                _ => linux_tcp_state(state),
            },
            program: None,
            pid: None,
        },
        inode,
    ))
}

/// `0100007F:0050`: the address as 32-bit words in the machine's own byte
/// order, the port as a number.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_address(text: &str) -> Option<(IpAddr, u16)> {
    let (ip, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    if !ip.is_ascii() || !ip.len().is_multiple_of(8) {
        return None;
    }
    let mut bytes = Vec::with_capacity(16);
    for i in (0..ip.len()).step_by(8) {
        let word = u32::from_str_radix(&ip[i..i + 8], 16).ok()?;
        bytes.extend(word.to_ne_bytes());
    }
    let ip = match bytes.len() {
        4 => IpAddr::from(<[u8; 4]>::try_from(bytes).ok()?),
        16 => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?),
        _ => return None,
    };
    Some((ip, port))
}

/// `/proc/net/dev`: every interface's counters.
#[cfg(any(target_os = "linux", test))]
pub fn parse_proc_net_dev(text: &str) -> BTreeMap<String, Counters> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, rest) = line.rsplit_once(':')?;
            let n: Vec<u64> = rest
                .split_whitespace()
                .map(|v| v.parse().ok())
                .collect::<Option<_>>()?;
            if n.len() < 12 {
                return None;
            }
            Some((
                name.trim().to_owned(),
                Counters {
                    rx_bytes: n[0],
                    rx_packets: Some(n[1]),
                    rx_errors: Some(n[2]),
                    rx_dropped: Some(n[3]),
                    tx_bytes: n[8],
                    tx_packets: Some(n[9]),
                    tx_errors: Some(n[10]),
                    tx_dropped: Some(n[11]),
                },
            ))
        })
        .collect()
}

/// What Cloudflare's `/cdn-cgi/trace` says about who asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAddress {
    pub ip: String,
    /// Two-letter country code the address is registered in.
    pub country: Option<String>,
    /// The answering data centre (an airport code).
    pub server: Option<String>,
}

/// Reads `/cdn-cgi/trace` (`key=value` lines). Only a real address counts,
/// so a captive portal's page is not taken for one.
pub fn parse_trace(text: &str) -> Option<PublicAddress> {
    let get = |key: &str| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.trim())
    };
    let code = |v: &str, len: usize| {
        (v.len() == len && v.bytes().all(|b| b.is_ascii_uppercase())).then(|| v.to_owned())
    };
    let ip: IpAddr = get("ip")?.parse().ok()?;
    Some(PublicAddress {
        ip: ip.to_string(),
        country: get("loc").and_then(|v| code(v, 2)),
        server: get("colo").and_then(|v| code(v, 3)),
    })
}

/// The middle of the response times and how much they vary (the mean
/// difference between one and the next), in milliseconds.
pub fn latency(times_ms: &[f64]) -> Option<(f64, f64)> {
    let mut sorted = times_ms.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = *sorted.get(sorted.len() / 2)?;
    let steps = times_ms.windows(2).map(|w| (w[1] - w[0]).abs());
    let jitter = steps.sum::<f64>() / (times_ms.len().max(2) - 1) as f64;
    Some((median, jitter))
}

/// Bits per second for `bytes` in `seconds`.
pub fn bits_per_second(bytes: u64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        bytes as f64 * 8.0 / seconds
    } else {
        0.0
    }
}

/// One finished speed test.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTest {
    pub at_ms: i64,
    /// Bits per second.
    pub download: f64,
    pub upload: f64,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    /// Data the test itself used.
    pub bytes: u64,
    pub server: Option<String>,
    pub interface: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counters(rx: u64, tx: u64) -> Counters {
        Counters {
            rx_bytes: rx,
            tx_bytes: tx,
            ..Counters::default()
        }
    }

    #[test]
    fn a_counter_that_goes_down_started_again_or_wrapped() {
        assert_eq!(counter_delta(100, 150, false), 50);
        assert_eq!(counter_delta(100, 30, false), 30);
        let near = u64::from(u32::MAX) - 9;
        assert_eq!(counter_delta(near, 5, true), 15);
        assert_eq!(counter_delta(near, 5, false), 5);
    }

    #[test]
    fn readings_become_traffic_per_hour_and_interface() {
        let mut r = Recorder::default();
        let (a, b, c) = (counters(1000, 10), counters(1500, 30), counters(1600, 30));
        r.record(HOUR_MS + 5, false, [("eth0", "Ethernet", &a)]);
        assert!(r.pending().is_empty(), "the first reading is the start");
        r.record(HOUR_MS + 9, false, [("eth0", "Ethernet", &b)]);
        r.record(2 * HOUR_MS, false, [("eth0", "Ethernet", &c)]);
        let row = |hour_ms, rx, tx| HourRow {
            hour_ms,
            interface: "Ethernet".into(),
            traffic: Traffic { rx, tx },
        };
        assert_eq!(
            r.pending(),
            [row(HOUR_MS, 500, 20), row(2 * HOUR_MS, 100, 0)]
        );
        r.saved();
        r.record(2 * HOUR_MS + 1, false, [("eth0", "Ethernet", &c)]);
        assert!(r.pending().is_empty(), "nothing passed");
        r.restart();
        r.record(
            2 * HOUR_MS + 2,
            false,
            [("eth0", "Ethernet", &counters(9999, 9999))],
        );
        assert!(r.pending().is_empty(), "traffic while off does not count");
    }

    #[test]
    fn rows_add_up_by_hour_and_by_interface() {
        let row = |hour_ms, interface: &str, rx, tx| HourRow {
            hour_ms,
            interface: interface.into(),
            traffic: Traffic { rx, tx },
        };
        let (hours, shares) = summarize(&[
            row(0, "Ethernet", 1, 2),
            row(HOUR_MS, "Wi-Fi", 100, 5),
            row(0, "Wi-Fi", 10, 20),
        ]);
        assert_eq!(
            hours,
            [
                Hour {
                    start_ms: 0,
                    rx: 11,
                    tx: 22
                },
                Hour {
                    start_ms: HOUR_MS,
                    rx: 100,
                    tx: 5
                }
            ]
        );
        assert_eq!(shares[0].name, "Wi-Fi");
        assert_eq!((shares[0].rx, shares[0].tx), (110, 25));
        assert_eq!(hour_of(-1), -HOUR_MS);
    }

    #[test]
    fn only_cards_count_and_the_default_route_without_one() {
        let i = |physical, is_default| Interface {
            physical,
            is_default,
            ..Interface::default()
        };
        // A VPN is the default route: the card still carries its traffic.
        let mut list = [i(true, false), i(false, true)];
        mark_counted(&mut list);
        assert_eq!(list.map(|i| i.counted), [true, false]);
        let mut list = [i(false, false), i(false, true)];
        mark_counted(&mut list);
        assert_eq!(list.map(|i| i.counted), [false, true]);
    }

    #[test]
    fn reads_the_kernels_counters() {
        let text = "Inter-|   Receive  |  Transmit\n face |bytes ...\n    lo: 568113 6611 0 0 0 0 0 0 568113 6611 0 0 0 0 0 0\nwlp0s20f3:724068087 562720 1 2 0 0 0 0 20560837 83442 3 4 0 0 0 0\n  bad: 1 2\n";
        let all = parse_proc_net_dev(text);
        assert_eq!(all.len(), 2);
        assert_eq!(
            all["wlp0s20f3"],
            Counters {
                rx_bytes: 724_068_087,
                tx_bytes: 20_560_837,
                rx_packets: Some(562_720),
                tx_packets: Some(83_442),
                rx_errors: Some(1),
                tx_errors: Some(3),
                rx_dropped: Some(2),
                tx_dropped: Some(4),
            }
        );
    }

    #[cfg(target_endian = "little")]
    #[test]
    fn reads_the_kernels_sockets() {
        let (c, inode) = parse_proc_socket(
            "tcp",
            "   1: 0100007F:1F90 0200A8C0:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 31337 1 0 20 4 30 10 -1",
        )
        .unwrap();
        assert_eq!(inode, 31337);
        assert_eq!((c.local_ip.as_str(), c.local_port), ("127.0.0.1", 8080));
        assert_eq!(
            (c.remote_ip.as_deref(), c.remote_port, c.state),
            (Some("192.168.0.2"), Some(443), "established")
        );
        let (c, _) = parse_proc_socket(
            "tcp",
            "0: 0000000000000000FFFF00000100007F:0016 00000000000000000000000000000000:0000 0A 0:0 00:0 0 0 0 7 1",
        )
        .unwrap();
        assert_eq!(c.local_ip, "127.0.0.1", "IPv4 inside IPv6 is IPv4");
        assert_eq!((c.remote_ip, c.state), (None, "listening"));
        let (c, _) = parse_proc_socket(
            "udp",
            "0: 00000000:14E9 00000000:0000 07 0:0 00:0 0 0 0 7 1",
        )
        .unwrap();
        assert_eq!(c.state, "open");
        assert!(parse_proc_socket("tcp", "  sl  local_address rem_address   st").is_none());
        assert!(parse_proc_address("é234567:0016").is_none());
    }

    #[test]
    fn both_systems_states_have_the_same_names() {
        assert_eq!(windows_tcp_state(5), linux_tcp_state(1));
        assert_eq!(windows_tcp_state(2), linux_tcp_state(10));
        assert_eq!(windows_tcp_state(11), linux_tcp_state(6));
        assert_eq!(windows_tcp_state(8), linux_tcp_state(8));
        assert_eq!(
            (windows_tcp_state(99), linux_tcp_state(0)),
            ("unknown", "unknown")
        );
    }

    #[test]
    fn a_public_address_is_only_taken_from_a_real_answer() {
        let a = parse_trace("fl=1\nh=x\nip=203.0.113.7\ncolo=CDG\nloc=FR\n").unwrap();
        assert_eq!(a.ip, "203.0.113.7");
        assert_eq!(
            (a.country.as_deref(), a.server.as_deref()),
            (Some("FR"), Some("CDG"))
        );
        assert_eq!(
            parse_trace("ip=2001:db8::1\nloc=<b>").unwrap().country,
            None
        );
        assert_eq!(parse_trace("<html>ip=login</html>"), None);
        assert_eq!(parse_trace("ip=<script>"), None);
    }

    #[test]
    fn latency_is_the_middle_and_jitter_the_mean_step() {
        assert_eq!(latency(&[10.0, 30.0, 12.0]), Some((12.0, 19.0)));
        assert_eq!(latency(&[8.0]), Some((8.0, 0.0)));
        assert_eq!(latency(&[]), None);
        assert_eq!(bits_per_second(1_000_000, 2.0), 4_000_000.0);
        assert_eq!(bits_per_second(1, 0.0), 0.0);
    }
}
