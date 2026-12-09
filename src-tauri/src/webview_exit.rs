//! Linux: the webviews are closed before the process ends.
//!
//! tao ends the process with `process::exit` while every webview is still
//! open. Each WebKit web process then sees its connection close and exits
//! on its own, running Mesa's static destructors while its rendering
//! threads still run; now and then glibc finds the heap corrupt and aborts
//! it (seen on Ubuntu 26.04 with Mesa 26). Closing the webviews first lets
//! WebKit end its web processes in order. The wait is bounded: the exit
//! goes ahead whatever the web processes do.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, pidfd_open};

use tauri::{AppHandle, Manager, Runtime};

/// How long the exit waits for the web processes to end.
const WAIT: Duration = Duration::from_secs(2);
/// WebKitGTK's web process, as `/proc/<pid>/comm` names it (15 bytes at most).
const WEB_PROCESS: &str = "WebKitWebProces";

static STARTED: AtomicBool = AtomicBool::new(false);

/// Whether the explicit exit with `code` is held back while the webviews
/// close. The first request is; it asks for the same exit again once the
/// web processes have ended (or after `WAIT`), and that one goes through.
/// A restart is never held back: it must stay a restart.
pub(crate) fn defer<R: Runtime>(app: &AppHandle<R>, code: i32) -> bool {
    if code == tauri::RESTART_EXIT_CODE || STARTED.swap(true, Ordering::SeqCst) {
        return false;
    }
    let helpers = web_processes(Path::new("/proc"), std::process::id());
    if helpers.is_empty() {
        return false;
    }
    // The overlay's service must not drive its window once it is gone.
    if let Some(notes) = app.try_state::<std::sync::Arc<crate::overlay::NotesOverlay>>() {
        notes.exiting();
    }
    for (label, window) in app.webview_windows() {
        if let Err(e) = window.destroy() {
            eprintln!("sotyware: failed to close the {label} webview before exiting: {e}");
        }
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("sotyware-webview-exit".into())
        .spawn(move || {
            wait_for_exit(&helpers, WAIT);
            app.exit(code);
        });
    if let Err(e) = spawned {
        eprintln!("sotyware: cannot wait for the webviews to close: {e}");
        return false;
    }
    true
}

/// Waits until every process in `pids` has ended, at most `limit`: in
/// `poll` on their pidfds, which become readable when a process ends. One
/// that cannot be opened has ended already (or is not ours to wait for).
fn wait_for_exit(pids: &[u32], limit: Duration) {
    let mut fds: Vec<_> = pids
        .iter()
        .filter_map(|&pid| Pid::from_raw(i32::try_from(pid).ok()?))
        .filter_map(|pid| pidfd_open(pid, PidfdFlags::empty()).ok())
        .collect();
    let end = Instant::now() + limit;
    while !fds.is_empty() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            eprintln!(
                "sotyware: {} web process(es) still running after {} ms; exiting anyway",
                fds.len(),
                limit.as_millis()
            );
            return;
        }
        let timeout = Timespec::try_from(left).unwrap_or(Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        });
        let mut polled: Vec<_> = fds
            .iter()
            .map(|fd| PollFd::new(fd, PollFlags::IN))
            .collect();
        match poll(&mut polled, Some(&timeout)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => {
                eprintln!("sotyware: cannot wait for the web processes: {e}");
                return;
            }
        }
        let ended: Vec<bool> = polled.iter().map(|p| !p.revents().is_empty()).collect();
        drop(polled);
        let mut ended = ended.into_iter();
        fds.retain(|_| !ended.next().unwrap_or(false));
    }
}

/// The ids of `parent`'s WebKit web processes, from `/proc`.
fn web_processes(proc: &Path, parent: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let dir = proc.join(pid.to_string());
            let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
            comm.trim_end() == WEB_PROCESS && parent_of(&dir) == Some(parent)
        })
        .collect()
}

/// The parent process id in `<dir>/stat` (the field after the command,
/// which may itself contain spaces and parentheses).
fn parent_of(dir: &Path) -> Option<u32> {
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(proc: &Path, pid: u32, comm: &str, stat: &str) {
        let dir = proc.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
        std::fs::write(dir.join("stat"), stat).unwrap();
    }

    #[test]
    fn finds_only_this_process_web_processes() {
        let tmp =
            std::env::temp_dir().join(format!("sotyware-webview-exit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        fake(
            &tmp,
            11,
            "WebKitWebProces",
            "11 (WebKitWebProces) S 7 11 11 0",
        );
        fake(
            &tmp,
            12,
            "WebKitNetworkPr",
            "12 (WebKitNetworkPr) S 7 12 12 0",
        );
        fake(
            &tmp,
            13,
            "WebKitWebProces",
            "13 (WebKitWebProces) S 8 13 13 0",
        );
        // A command name with a space and a parenthesis does not shift the fields.
        fake(&tmp, 14, "WebKitWebProces", "14 (a) b) S 7 14 14 0");
        std::fs::create_dir_all(tmp.join("self")).unwrap();
        let mut found = web_processes(&tmp, 7);
        found.sort_unstable();
        assert_eq!(found, vec![11, 14]);
        assert!(web_processes(&tmp.join("missing"), 7).is_empty());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn waits_until_the_processes_end_and_no_longer() {
        let mut short = std::process::Command::new("sleep")
            .arg("0.2")
            .spawn()
            .unwrap();
        let start = Instant::now();
        wait_for_exit(&[short.id()], Duration::from_secs(5));
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(150) && took < Duration::from_secs(3),
            "{took:?}"
        );
        short.wait().unwrap();

        let mut long = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        let start = Instant::now();
        wait_for_exit(&[long.id()], Duration::from_millis(300));
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(250) && took < Duration::from_secs(3),
            "{took:?}"
        );
        long.kill().unwrap();
        long.wait().unwrap();

        // A process that no longer exists is not waited for.
        let start = Instant::now();
        wait_for_exit(&[short.id()], Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn parent_of_unreadable_stat_is_none() {
        assert_eq!(parent_of(Path::new("/nonexistent-sotyware")), None);
    }
}
