//! What the system knows about sotyware's own processes and the computer:
//! `/proc` on Linux, the tool help and process status APIs on Windows,
//! `getrusage` and libproc on macOS. Reads only.

#[cfg(any(windows, target_os = "linux", test))]
use super::Kind;
use super::{Computer, Process};

/// Whether the browser engine's processes can be told from other programs'.
/// macOS starts them on its own behalf, not as sotyware's children, and has
/// no public way to ask whose they are.
pub const ENGINE_COUNTED: bool = cfg!(any(windows, target_os = "linux"));

/// One entry of the system's process list.
#[cfg(any(windows, target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    pid: u32,
    parent: u32,
    name: String,
}

/// `me` and the browser engine's processes among what it started, directly
/// or not. Other descendants (a browser opened from a link) are not
/// sotyware's.
#[cfg(any(windows, target_os = "linux", test))]
fn own(list: &[Listed], me: u32) -> Vec<(u32, Kind, String)> {
    let mut family = vec![me];
    let mut next = 0;
    while let Some(&parent) = family.get(next) {
        next += 1;
        for p in list {
            if p.parent == parent && !family.contains(&p.pid) {
                family.push(p.pid);
            }
        }
    }
    let mut out: Vec<_> = list
        .iter()
        .filter(|p| family.contains(&p.pid))
        .filter_map(|p| {
            let kind = if p.pid == me {
                Kind::App
            } else {
                engine_kind(&p.name)?
            };
            Some((p.pid, kind, p.name.clone()))
        })
        .collect();
    out.sort_by_key(|(pid, kind, _)| (*kind != Kind::App, *pid));
    out
}

/// The browser engine's processes by name. Linux cuts names at 15 bytes;
/// WebView2's all have the same one.
#[cfg(any(windows, target_os = "linux", test))]
fn engine_kind(name: &str) -> Option<Kind> {
    if name.starts_with("WebKitWeb") {
        Some(Kind::Page)
    } else if name.starts_with("WebKitNetwork") {
        Some(Kind::Network)
    } else if name.starts_with("WebKitGPU") {
        Some(Kind::Graphics)
    } else if name.eq_ignore_ascii_case("msedgewebview2.exe") {
        Some(Kind::Engine)
    } else {
        None
    }
}

pub fn processes() -> Vec<Process> {
    native::processes()
}

pub fn computer() -> Computer {
    Computer {
        processors: std::thread::available_parallelism()
            .map_or(1, |n| u32::try_from(n.get()).unwrap_or(1)),
        ..native::computer()
    }
}

#[cfg(target_os = "linux")]
mod native {
    use std::fs::read_to_string;

    use super::super::{Computer, CpuTime, Process};
    use super::{Listed, own};

    /// `/proc` counts processor time in hundredths of a second for programs
    /// (`USER_HZ`), whatever the kernel's own tick.
    const TICK_MS: u64 = 10;

    /// The fields of `/proc/<pid>/stat` after the command, which may itself
    /// hold spaces and parentheses: the first is the state, field 3.
    pub(super) fn stat_fields(stat: &str) -> Option<(&str, Vec<&str>)> {
        let (head, rest) = stat.rsplit_once(')')?;
        let name = head.split_once('(')?.1;
        Some((name, rest.split_ascii_whitespace().collect()))
    }

    fn number<T: std::str::FromStr>(fields: &[&str], index: usize) -> Option<T> {
        fields.get(index)?.parse().ok()
    }

    /// `<name>: <n> kB` in a file like `/proc/meminfo`, in bytes.
    pub(super) fn kilobytes(text: &str, name: &str) -> Option<u64> {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        let n: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
        Some(n * 1024)
    }

    pub fn processes() -> Vec<Process> {
        let list: Vec<Listed> = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let pid = e.ok()?.file_name().to_str()?.parse().ok()?;
                let stat = read_to_string(format!("/proc/{pid}/stat")).ok()?;
                let (name, fields) = stat_fields(&stat)?;
                Some(Listed {
                    pid,
                    parent: number(&fields, 1)?,
                    name: name.to_owned(),
                })
            })
            .collect();
        own(&list, std::process::id())
            .into_iter()
            .filter_map(|(pid, kind, name)| {
                let stat = read_to_string(format!("/proc/{pid}/stat")).ok()?;
                let (_, fields) = stat_fields(&stat)?;
                // Memory several processes share is divided among them, so
                // the sum is what sotyware takes.
                let memory = read_to_string(format!("/proc/{pid}/smaps_rollup"))
                    .ok()
                    .and_then(|t| kilobytes(&t, "Pss"));
                Some(Process {
                    pid,
                    kind,
                    name,
                    cpu_ms: (number::<u64>(&fields, 11)? + number::<u64>(&fields, 12)?) * TICK_MS,
                    memory,
                    threads: number(&fields, 17),
                })
            })
            .collect()
    }

    /// The first line of `/proc/stat`: user, nice, system, idle, iowait,
    /// irq, softirq, steal.
    pub(super) fn cpu_time(stat: &str) -> Option<CpuTime> {
        let times: Vec<u64> = stat
            .lines()
            .next()?
            .strip_prefix("cpu ")?
            .split_ascii_whitespace()
            .take(8)
            .map_while(|n| n.parse().ok())
            .collect();
        let total: u64 = times.iter().sum();
        let idle = times.get(3)? + times.get(4)?;
        Some(CpuTime {
            busy_ms: (total - idle) * TICK_MS,
            total_ms: total * TICK_MS,
        })
    }

    pub fn computer() -> Computer {
        let info = read_to_string("/proc/meminfo").unwrap_or_default();
        let memory = kilobytes(&info, "MemTotal");
        Computer {
            processors: 0,
            memory,
            memory_used: memory
                .zip(kilobytes(&info, "MemAvailable"))
                .map(|(all, free)| all.saturating_sub(free)),
            cpu: read_to_string("/proc/stat")
                .ok()
                .as_deref()
                .and_then(cpu_time),
        }
    }
}

#[cfg(windows)]
mod native {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::super::{Computer, CpuTime, Kind, Process};
    use super::{Listed, own};

    /// A handle closed when dropped.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: opened by this module, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// In units of 100 ns.
    fn ticks(t: FILETIME) -> u64 {
        u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
    }

    /// Every process, with its number of threads.
    fn list() -> Vec<(Listed, u32)> {
        let mut out = Vec::new();
        // SAFETY: the entry is plain data whose size is set as documented;
        // the snapshot is closed by `Handle`.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return out;
            }
            let snapshot = Handle(snapshot);
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot.0, &mut entry);
            while more != 0 {
                let name = &entry.szExeFile;
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                out.push((
                    Listed {
                        pid: entry.th32ProcessID,
                        parent: entry.th32ParentProcessID,
                        name: String::from_utf16_lossy(&name[..end]),
                    },
                    entry.cntThreads,
                ));
                more = Process32NextW(snapshot.0, &mut entry);
            }
        }
        out
    }

    /// When a process started, the processor time it used (both in 100 ns)
    /// and the memory only it uses, in bytes.
    fn measure(pid: u32) -> Option<(u64, u64, Option<u64>)> {
        // SAFETY: the structures are plain data the calls fill in, with
        // their sizes passed along; the handle is closed by `Handle`.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let process = Handle(process);
            let mut t: [FILETIME; 4] = std::mem::zeroed();
            let [created, exited, kernel, user] = &mut t;
            if GetProcessTimes(process.0, created, exited, kernel, user) == 0 {
                return None;
            }
            // What Task Manager shows; Windows before 11 22H2 does not know
            // it (it refuses the size or leaves the field 0) and gives the
            // committed private memory, which is higher.
            let mut now: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
            let memory = if K32GetProcessMemoryInfo(process.0, (&raw mut now).cast(), size) != 0 {
                Some(match now.PrivateWorkingSetSize {
                    0 => now.PrivateUsage as u64,
                    n => n as u64,
                })
            } else {
                let mut old: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
                let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
                (K32GetProcessMemoryInfo(process.0, (&raw mut old).cast(), size) != 0)
                    .then_some(old.PrivateUsage as u64)
            };
            Some((ticks(t[0]), ticks(t[2]) + ticks(t[3]), memory))
        }
    }

    pub fn processes() -> Vec<Process> {
        let (list, threads): (Vec<Listed>, Vec<u32>) = list().into_iter().unzip();
        let me = std::process::id();
        let started = measure(me).map_or(0, |m| m.0);
        own(&list, me)
            .into_iter()
            .filter_map(|(pid, kind, name)| {
                let (created, cpu, memory) = measure(pid)?;
                // Windows keeps a parent's id after it ended and gives the
                // id out again: what is older than sotyware is not its child.
                if kind != Kind::App && created < started {
                    return None;
                }
                Some(Process {
                    pid,
                    kind,
                    name,
                    cpu_ms: cpu / 10_000,
                    memory,
                    threads: list.iter().position(|p| p.pid == pid).map(|i| threads[i]),
                })
            })
            .collect()
    }

    pub fn computer() -> Computer {
        // SAFETY: plain data the calls fill in, the size set as documented.
        unsafe {
            let mut memory: MEMORYSTATUSEX = std::mem::zeroed();
            memory.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            let known = GlobalMemoryStatusEx(&mut memory) != 0;
            let mut t: [FILETIME; 3] = std::mem::zeroed();
            let [idle, kernel, user] = &mut t;
            let timed = GetSystemTimes(idle, kernel, user) != 0;
            // The kernel's time includes the idle time.
            let (idle, total) = (ticks(t[0]), ticks(t[1]) + ticks(t[2]));
            Computer {
                processors: 0,
                memory: known.then_some(memory.ullTotalPhys),
                memory_used: known.then(|| memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys)),
                cpu: timed.then(|| CpuTime {
                    busy_ms: total.saturating_sub(idle) / 10_000,
                    total_ms: total / 10_000,
                }),
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::super::{Computer, Kind, Process};

    fn milliseconds(t: libc::timeval) -> u64 {
        u64::try_from(t.tv_sec).unwrap_or(0) * 1000 + u64::try_from(t.tv_usec).unwrap_or(0) / 1000
    }

    /// The memory Activity Monitor shows.
    fn footprint(pid: libc::pid_t) -> Option<u64> {
        // SAFETY: plain data the call fills in, of the version asked for.
        unsafe {
            let mut info: libc::rusage_info_v2 = std::mem::zeroed();
            (libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) == 0)
                .then_some(info.ri_phys_footprint)
        }
    }

    pub fn processes() -> Vec<Process> {
        // SAFETY: plain data the call fills in.
        let used = unsafe {
            let mut used: libc::rusage = std::mem::zeroed();
            (libc::getrusage(libc::RUSAGE_SELF, &mut used) == 0).then_some(used)
        };
        let pid = std::process::id();
        used.map(|u| Process {
            pid,
            kind: Kind::App,
            name: "sotyware".to_owned(),
            cpu_ms: milliseconds(u.ru_utime) + milliseconds(u.ru_stime),
            memory: libc::pid_t::try_from(pid).ok().and_then(footprint),
            threads: None,
        })
        .into_iter()
        .collect()
    }

    pub fn computer() -> Computer {
        let mut memory = 0u64;
        let mut size = size_of::<u64>();
        // SAFETY: the name ends with a null byte; the value is 8 bytes.
        let known = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut memory).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            ) == 0
        };
        Computer {
            memory: known.then_some(memory),
            ..Computer::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(pid: u32, parent: u32, name: &str) -> Listed {
        Listed {
            pid,
            parent,
            name: name.to_owned(),
        }
    }

    #[test]
    fn only_sotyware_and_its_browser_engine_count() {
        let list = [
            listed(1, 0, "init"),
            listed(9, 10, "WebKitWebProces"),
            listed(10, 1, "sotyware"),
            // Through a sandbox's own process, listed before its parent.
            listed(12, 14, "WebKitNetworkPr"),
            listed(14, 10, "bwrap"),
            listed(15, 10, "msedgewebview2.exe"),
            listed(16, 15, "MSEDGEWEBVIEW2.EXE"),
            // A link opened in the user's browser, and other programs' views.
            listed(20, 10, "firefox"),
            listed(21, 1, "WebKitWebProces"),
            listed(22, 1, "sotyware"),
        ];
        let kinds: Vec<_> = own(&list, 10).into_iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(
            kinds,
            [
                (10, Kind::App),
                (9, Kind::Page),
                (12, Kind::Network),
                (15, Kind::Engine),
                (16, Kind::Engine),
            ]
        );
    }

    #[test]
    fn a_process_that_is_its_own_parent_ends_the_search() {
        assert_eq!(own(&[listed(0, 0, "idle")], 0).len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_files_are_read() {
        let (name, fields) = native::stat_fields("7 (a) b (c) S 3 7 7").unwrap();
        assert_eq!((name, fields[1]), ("a) b (c", "3"));
        let text = "Rss:  9 kB\nPss:       1234 kB\nPss_Anon: 1 kB\n";
        assert_eq!(native::kilobytes(text, "Pss"), Some(1234 * 1024));
        assert_eq!(native::kilobytes(text, "Swap"), None);
        let time = native::cpu_time("cpu  10 0 5 80 5 0 0 0 7 7\ncpu0 1 1").unwrap();
        assert_eq!((time.busy_ms, time.total_ms), (150, 1000));
    }

    /// The real system, read only: this test's own process is found and
    /// its numbers are plausible.
    #[test]
    fn the_system_answers() {
        let spin = std::time::Instant::now();
        while spin.elapsed().as_millis() < 60 {
            std::hint::black_box(0);
        }
        let all = processes();
        let me = all.iter().find(|p| p.kind == Kind::App).unwrap();
        assert_eq!(me.pid, std::process::id());
        assert!(me.cpu_ms > 0, "{me:?}");
        assert!(me.memory.unwrap() > 100_000, "{me:?}");
        let computer = computer();
        assert!(computer.processors > 0);
        assert!(computer.memory.unwrap() > me.memory.unwrap());
        if ENGINE_COUNTED {
            assert!(me.threads.unwrap() > 0);
            assert!(computer.memory_used.unwrap() <= computer.memory.unwrap());
            let cpu = computer.cpu.unwrap();
            assert!(cpu.busy_ms > 0 && cpu.busy_ms <= cpu.total_ms);
        }
    }
}
