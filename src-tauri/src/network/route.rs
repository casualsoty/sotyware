//! The route to the internet, step by step (ADR-077), only when the user
//! clicks: pings that may pass 1, 2, 3… routers, so that the router where
//! each one ends says so. Works without administrator rights: the IP Helper
//! API on Windows, an ICMP datagram socket on Linux.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Serialize;

/// Where the route leads: Cloudflare's public DNS server, near everyone,
/// at the company the rest of the page asks too (ADR-076).
pub const TARGET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
/// The target as a web server, which tells its site (`cloudflare::edge`).
pub const EDGE: &str = "https://1.1.1.1";
/// The longest route followed.
const MAX_STEPS: u8 = 32;
/// How many steps are asked at once.
const AT_ONCE: u8 = 8;
/// How often each step is asked; the fastest answer counts.
const PROBES: usize = 3;
const WAIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A router on the way.
    Passing,
    /// The target itself.
    Reached,
    /// A router that says there is no way on. Never seen where no route is
    /// traced (macOS).
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    Refused,
}

/// Who answered one ping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    pub ip: Ipv4Addr,
    pub ms: f64,
    pub kind: Kind,
}

/// Sends one ping that may pass `ttl` routers and waits for its answer.
/// Blocks. `Ok(None)`: nobody answered in time.
pub trait Prober: Send + Sync {
    fn probe(&self, ttl: u8, wait: Duration) -> Result<Option<Answer>, String>;
}

/// One step of the route.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hop {
    /// 1 is the first router.
    pub step: u8,
    /// `None`: it does not answer pings.
    pub ip: Option<String>,
    pub ms: Option<f64>,
}

/// What `trace_network_route` returns.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub target: String,
    /// The last hop is the target. Otherwise nobody answered after the
    /// last one.
    pub reached: bool,
    pub hops: Vec<Hop>,
    /// The address this computer is seen under (ADR-078).
    pub public_ip: Option<String>,
    /// The target's site: an airport's code, such as `CDG`.
    pub site: Option<String>,
}

/// Follows the route until the target answers, a router refuses, or
/// `AT_ONCE` steps in a row are silent. `own` are this computer's
/// addresses: the system itself answers when the first router is missing,
/// which is no step.
pub fn trace(
    prober: &dyn Prober,
    own: &[Ipv4Addr],
    go_on: impl Fn() -> bool,
) -> Result<Route, String> {
    let mut hops: Vec<Hop> = Vec::new();
    let mut reached = false;
    'route: for first in (1..=MAX_STEPS).step_by(AT_ONCE.into()) {
        if !go_on() {
            return Err("the Network page was turned off".to_owned());
        }
        let answers: Vec<_> = std::thread::scope(|s| {
            let asked: Vec<_> = (first..first + AT_ONCE)
                .map(|step| (step, s.spawn(move || ask(prober, step, own))))
                .collect();
            asked
                .into_iter()
                .map(|(step, t)| {
                    let answer = t
                        .join()
                        .unwrap_or_else(|_| Err("the trace ended unexpectedly".to_owned()));
                    (step, answer)
                })
                .collect()
        });
        let mut silent = true;
        for (step, answer) in answers {
            let answer = answer?;
            silent &= answer.is_none();
            hops.push(Hop {
                step,
                ip: answer.map(|a| a.ip.to_string()),
                ms: answer.map(|a| a.ms),
            });
            if let Some(a) = answer
                && a.kind != Kind::Passing
            {
                reached = a.kind == Kind::Reached;
                break 'route;
            }
        }
        if silent {
            break;
        }
    }
    let answered = hops.iter().rposition(|h| h.ip.is_some());
    hops.truncate(answered.map_or(0, |i| i + 1));
    Ok(Route {
        target: TARGET.to_string(),
        reached,
        hops,
        public_ip: None,
        site: None,
    })
}

/// Asks one step several times: who answered first, with the fastest time.
fn ask(prober: &dyn Prober, step: u8, own: &[Ipv4Addr]) -> Result<Option<Answer>, String> {
    let mut best: Option<Answer> = None;
    for _ in 0..PROBES {
        let Some(a) = prober.probe(step, WAIT)?.filter(|a| !own.contains(&a.ip)) else {
            continue;
        };
        match &mut best {
            // Another router of a route that is shared out is left out.
            Some(b) if b.ip == a.ip => b.ms = b.ms.min(a.ms),
            Some(_) => {}
            None => best = Some(a),
        }
    }
    Ok(best)
}

/// The system's pings.
pub struct Native;

#[cfg(any(windows, target_os = "linux"))]
const OFFLINE: &str = "there is no way to the internet; is this computer online?";

#[cfg(not(any(windows, target_os = "linux")))]
impl Prober for Native {
    fn probe(&self, _: u8, _: Duration) -> Result<Option<Answer>, String> {
        Err("the route is traced on Windows and Linux only".to_owned())
    }
}

#[cfg(windows)]
impl Prober for Native {
    fn probe(&self, ttl: u8, wait: Duration) -> Result<Option<Answer>, String> {
        use windows_sys::Win32::Foundation::{
            ERROR_HOST_UNREACHABLE, ERROR_NETWORK_UNREACHABLE, GetLastError, INVALID_HANDLE_VALUE,
        };
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            ICMP_ECHO_REPLY, IP_OPTION_INFORMATION, IP_STATUS_BASE, IP_SUCCESS,
            IP_TTL_EXPIRED_TRANSIT, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
        };

        let options = IP_OPTION_INFORMATION {
            Ttl: ttl,
            ..Default::default()
        };
        // Room for the reply, an ICMP error and an IO_STATUS_BLOCK, as the
        // API asks; `u64` for the reply's alignment.
        let mut buffer = [0u64; 32];
        // SAFETY: the handle is checked and closed once; the options and the
        // buffer outlive the call, which waits, and the buffer is as large
        // as said.
        let (count, error, ms) = unsafe {
            let handle = IcmpCreateFile();
            if handle == INVALID_HANDLE_VALUE {
                return Err(format!("Windows could not send pings ({})", GetLastError()));
            }
            let sent = std::time::Instant::now();
            let count = IcmpSendEcho(
                handle,
                u32::from_ne_bytes(TARGET.octets()),
                std::ptr::null(),
                0,
                &options,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer) as u32,
                wait.as_millis() as u32,
            );
            let error = GetLastError();
            let ms = sent.elapsed().as_secs_f64() * 1000.0;
            IcmpCloseHandle(handle);
            (count, error, ms)
        };
        if count == 0 {
            return match error {
                ERROR_NETWORK_UNREACHABLE | ERROR_HOST_UNREACHABLE => Err(OFFLINE.to_owned()),
                // The IP_STATUS codes: no answer in time and the like.
                e if e >= IP_STATUS_BASE => Ok(None),
                e => Err(format!("Windows could not send pings ({e})")),
            };
        }
        // SAFETY: a count above zero says a reply starts the buffer, which
        // is aligned for it.
        let reply = unsafe { &*buffer.as_ptr().cast::<ICMP_ECHO_REPLY>() };
        Ok(Some(Answer {
            ip: Ipv4Addr::from(reply.Address.to_ne_bytes()),
            ms,
            kind: match reply.Status {
                IP_SUCCESS => Kind::Reached,
                IP_TTL_EXPIRED_TRANSIT => Kind::Passing,
                _ => Kind::Refused,
            },
        }))
    }
}

#[cfg(target_os = "linux")]
impl Prober for Native {
    fn probe(&self, ttl: u8, wait: Duration) -> Result<Option<Answer>, String> {
        linux::probe(ttl, wait)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Error, ErrorKind};
    use std::net::Ipv4Addr;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    use super::{Answer, Kind, OFFLINE, TARGET};

    const ECHO_REPLY: u8 = 0;
    const ECHO_REQUEST: u8 = 8;
    const UNREACHABLE: u8 = 3;
    const TIME_EXCEEDED: u8 = 11;

    fn failed(e: &Error) -> String {
        match e.raw_os_error() {
            Some(libc::ENETUNREACH | libc::EHOSTUNREACH | libc::ENETDOWN) => OFFLINE.to_owned(),
            // `net.ipv4.ping_group_range` leaves this user out.
            Some(libc::EACCES | libc::EPERM) => {
                "this system lets only administrators send pings".to_owned()
            }
            _ => format!("pings could not be sent: {e}"),
        }
    }

    /// One socket per ping: the kernel gives each its own id, so no answer
    /// to another one arrives here.
    pub fn probe(ttl: u8, wait: Duration) -> Result<Option<Answer>, String> {
        let socket = open(ttl).map_err(|e| failed(&e))?;
        let sent = Instant::now();
        send(&socket).map_err(|e| failed(&e))?;
        loop {
            let left = wait.saturating_sub(sent.elapsed());
            if left.is_zero() || !readable(&socket, left).map_err(|e| failed(&e))? {
                return Ok(None);
            }
            let ms = sent.elapsed().as_secs_f64() * 1000.0;
            // The error first: reading an answer would report it instead.
            let answer = match router_error(&socket) {
                Some(found) => Some(found),
                None => echo_reply(&socket).then_some((TARGET, Kind::Reached)),
            };
            if let Some((ip, kind)) = answer {
                return Ok(Some(Answer { ip, ms, kind }));
            }
        }
    }

    fn check(result: libc::c_int) -> Result<libc::c_int, Error> {
        if result < 0 {
            Err(Error::last_os_error())
        } else {
            Ok(result)
        }
    }

    fn open(ttl: u8) -> Result<OwnedFd, Error> {
        // SAFETY: plain calls; the new descriptor is owned from here on, and
        // each option's value lives for its call.
        unsafe {
            let fd = check(libc::socket(
                libc::AF_INET,
                libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                libc::IPPROTO_ICMP,
            ))?;
            let socket = OwnedFd::from_raw_fd(fd);
            for (option, value) in [
                (libc::IP_TTL, libc::c_int::from(ttl)),
                // Routers' answers are kept for `router_error`.
                (libc::IP_RECVERR, 1),
            ] {
                check(libc::setsockopt(
                    fd,
                    libc::IPPROTO_IP,
                    option,
                    (&raw const value).cast(),
                    size_of_val(&value) as libc::socklen_t,
                ))?;
            }
            Ok(socket)
        }
    }

    fn send(socket: &OwnedFd) -> Result<(), Error> {
        // Type, code, checksum and id (the kernel's), sequence number 1.
        let request = [ECHO_REQUEST, 0, 0, 0, 0, 0, 0, 1];
        // SAFETY: a zeroed sockaddr_in is valid; both buffers live for the
        // call and their lengths are theirs.
        let sent = unsafe {
            let mut to: libc::sockaddr_in = std::mem::zeroed();
            to.sin_family = libc::AF_INET as libc::sa_family_t;
            to.sin_addr.s_addr = u32::from_ne_bytes(TARGET.octets());
            libc::sendto(
                socket.as_raw_fd(),
                request.as_ptr().cast(),
                request.len(),
                0,
                (&raw const to).cast(),
                size_of_val(&to) as libc::socklen_t,
            )
        };
        if sent < 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    fn readable(socket: &OwnedFd, wait: Duration) -> Result<bool, Error> {
        let mut poll = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // Rounded up, so that the last part of a millisecond does not spin.
        let ms = wait.as_millis() as libc::c_int + 1;
        // SAFETY: one valid pollfd that lives for the call.
        match check(unsafe { libc::poll(&mut poll, 1, ms) }) {
            Ok(n) => Ok(n > 0),
            // The caller looks at the clock and waits again.
            Err(e) if e.kind() == ErrorKind::Interrupted => Ok(true),
            Err(e) => Err(e),
        }
    }

    /// The ICMP error a router answered with, and which router.
    fn router_error(socket: &OwnedFd) -> Option<(Ipv4Addr, Kind)> {
        let mut data = [0u8; 64];
        // `u64`: aligned for the control messages.
        let mut control = [0u64; 64];
        // SAFETY: a zeroed msghdr is valid and gets buffers that outlive its
        // use, with their sizes. The CMSG macros walk what the kernel wrote;
        // an IP_RECVERR message holds a sock_extended_err with the
        // offender's address behind it, read only when it is long enough.
        unsafe {
            let mut part = libc::iovec {
                iov_base: data.as_mut_ptr().cast(),
                iov_len: data.len(),
            };
            let mut message: libc::msghdr = std::mem::zeroed();
            message.msg_iov = &mut part;
            message.msg_iovlen = 1;
            message.msg_control = control.as_mut_ptr().cast();
            message.msg_controllen = size_of_val(&control) as _;
            if libc::recvmsg(socket.as_raw_fd(), &mut message, libc::MSG_ERRQUEUE) < 0 {
                return None;
            }
            let needed = size_of::<libc::sock_extended_err>() + size_of::<libc::sockaddr_in>();
            let mut c = libc::CMSG_FIRSTHDR(&message);
            while !c.is_null() {
                if (*c).cmsg_level == libc::IPPROTO_IP
                    && (*c).cmsg_type == libc::IP_RECVERR
                    && (*c).cmsg_len as usize >= libc::CMSG_LEN(needed as u32) as usize
                {
                    let error = libc::CMSG_DATA(c).cast::<libc::sock_extended_err>();
                    let e = error.read_unaligned();
                    let from = error.add(1).cast::<libc::sockaddr_in>().read_unaligned();
                    let ip = Ipv4Addr::from(from.sin_addr.s_addr.to_ne_bytes());
                    return match (e.ee_origin, e.ee_type) {
                        (libc::SO_EE_ORIGIN_ICMP, TIME_EXCEEDED) => Some((ip, Kind::Passing)),
                        (libc::SO_EE_ORIGIN_ICMP, UNREACHABLE) => Some((ip, Kind::Refused)),
                        _ => None,
                    };
                }
                c = libc::CMSG_NXTHDR(&message, c);
            }
        }
        None
    }

    fn echo_reply(socket: &OwnedFd) -> bool {
        let mut data = [0u8; 64];
        // SAFETY: the buffer lives for the call and its length is its own.
        let n = unsafe { libc::recv(socket.as_raw_fd(), data.as_mut_ptr().cast(), data.len(), 0) };
        n >= 8 && data[0] == ECHO_REPLY
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Routers by step; the last answers for every step after it, as a
    /// target does.
    pub struct Fake {
        pub way: Vec<Option<(Ipv4Addr, Kind)>>,
        pub asked: AtomicUsize,
    }

    impl Fake {
        pub fn new(way: &[Option<(Ipv4Addr, Kind)>]) -> Self {
            Self {
                way: way.to_vec(),
                asked: AtomicUsize::new(0),
            }
        }
    }

    impl Prober for Fake {
        fn probe(&self, ttl: u8, _: Duration) -> Result<Option<Answer>, String> {
            let n = self.asked.fetch_add(1, Ordering::SeqCst);
            let i = usize::from(ttl - 1).min(self.way.len() - 1);
            Ok(self.way[i].map(|(ip, kind)| Answer {
                ip,
                ms: 5.0 + n as f64,
                kind,
            }))
        }
    }

    pub const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
    const PROVIDER: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 1);

    fn ips(r: &Route) -> Vec<Option<&str>> {
        r.hops.iter().map(|h| h.ip.as_deref()).collect()
    }

    #[test]
    fn the_route_ends_at_the_target_with_silent_steps_kept() {
        let fake = Fake::new(&[
            Some((ROUTER, Kind::Passing)),
            None,
            Some((PROVIDER, Kind::Passing)),
            Some((TARGET, Kind::Reached)),
        ]);
        let r = trace(&fake, &[], || true).unwrap();
        assert!(r.reached);
        assert_eq!(
            ips(&r),
            [
                Some("192.168.1.1"),
                None,
                Some("203.0.113.1"),
                Some("1.1.1.1")
            ]
        );
        assert_eq!(
            r.hops.iter().map(|h| h.step).collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
        assert!(r.hops[1].ms.is_none() && r.hops[0].ms.is_some());
        // One round of steps was enough.
        assert_eq!(fake.asked.into_inner(), usize::from(AT_ONCE) * PROBES);
    }

    #[test]
    fn a_long_route_is_followed_in_rounds() {
        let mut way = vec![Some((PROVIDER, Kind::Passing)); 11];
        way.push(Some((TARGET, Kind::Reached)));
        let r = trace(&Fake::new(&way), &[], || true).unwrap();
        assert!(r.reached);
        assert_eq!(r.hops.len(), 12);
    }

    #[test]
    fn silence_or_a_refusal_ends_the_route() {
        let silent = Fake::new(&[Some((ROUTER, Kind::Passing)), None]);
        let r = trace(&silent, &[], || true).unwrap();
        assert!(!r.reached);
        assert_eq!(ips(&r), [Some("192.168.1.1")]);
        // The second round was all silent: no third one.
        assert_eq!(silent.asked.into_inner(), 2 * usize::from(AT_ONCE) * PROBES);

        let refused = Fake::new(&[
            Some((ROUTER, Kind::Passing)),
            Some((PROVIDER, Kind::Refused)),
        ]);
        let r = trace(&refused, &[], || true).unwrap();
        assert!(!r.reached);
        assert_eq!(ips(&r), [Some("192.168.1.1"), Some("203.0.113.1")]);
    }

    #[test]
    fn this_computers_own_answer_is_no_step() {
        let own = Ipv4Addr::new(192, 168, 1, 20);
        let r = trace(&Fake::new(&[Some((own, Kind::Refused))]), &[own], || true).unwrap();
        assert_eq!((r.reached, r.hops.len()), (false, 0));
    }

    #[test]
    fn turned_off_it_stops() {
        let fake = Fake::new(&[None]);
        assert!(trace(&fake, &[], || false).is_err());
        assert_eq!(fake.asked.into_inner(), 0);
    }

    /// `src/network.ts` parses exactly this shape.
    #[test]
    fn the_page_receives_this_shape() {
        let r = Route {
            target: "1.1.1.1".into(),
            reached: false,
            hops: vec![Hop {
                step: 1,
                ip: None,
                ms: None,
            }],
            public_ip: None,
            site: Some("CDG".into()),
        };
        assert_eq!(
            serde_json::to_value(r).unwrap(),
            serde_json::json!({
                "target": "1.1.1.1", "reached": false,
                "hops": [{ "step": 1, "ip": null, "ms": null }],
                "publicIp": null, "site": "CDG",
            })
        );
    }

    /// The real route, only when asked for by hand: uses the internet.
    #[test]
    #[ignore = "pings Cloudflare"]
    fn the_real_route_is_traced() {
        let started = std::time::Instant::now();
        let r = trace(&Native, &[], || true).unwrap();
        println!("{} steps in {:?}", r.hops.len(), started.elapsed());
        for h in &r.hops {
            println!("{h:?}");
        }
        assert!(r.reached);
    }
}
