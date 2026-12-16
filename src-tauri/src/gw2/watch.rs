//! A Guild Wars 2 backup when the game closes (ADR-065), Windows only.
//!
//! While the `backup-scheduler` feature runs and a Guild Wars 2 backup asks
//! for it, a platform input backend of its own reports the window in front
//! (`Backend::watch_front`: a WinEvent hook, no polling). When a
//! `Gw2-64.exe` window comes to the front, a thread waits for that process
//! to end (`WaitForSingleObject`). Once no game process is left and none
//! started for [`SETTLE`], each Guild Wars 2 backup that asks for it runs,
//! one after another, as if "Back up now" had been clicked with no page
//! open. The pause lets the game and its add-ons finish writing their
//! settings, and lets a launcher that hands over to a new process do so.

use std::time::Duration;

/// How long after the last game process ended the backup starts.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SETTLE: Duration = Duration::from_secs(30);

/// Why a backup cannot run when the game closes here; `None` where it can.
pub fn unavailable() -> Option<String> {
    if cfg!(windows) {
        None
    } else {
        Some("Backing up when the game closes works on Windows only.".into())
    }
}

#[cfg(windows)]
pub use imp::{refresh, start, stop};

#[cfg(not(windows))]
pub fn start() {}
#[cfg(not(windows))]
pub fn stop() {}
#[cfg(not(windows))]
pub fn refresh() {}

#[cfg(windows)]
mod imp {
    use std::sync::{Arc, Mutex, MutexGuard};

    use super::SETTLE;
    use crate::automation::input::{Backend, FrontEvent, FrontSink};
    use crate::automation::native;
    use crate::backup::SCHEDULER_LINK;
    use crate::gw2::model;

    #[derive(Default)]
    struct State {
        /// The feature runs.
        running: bool,
        backend: Option<Arc<dyn Backend>>,
        /// Game processes being waited for.
        waiting: Vec<u32>,
        /// Counts game processes seen and stops: a pause that ends with
        /// another value was interrupted.
        generation: u64,
    }

    static STATE: Mutex<State> = Mutex::new(State {
        running: false,
        backend: None,
        waiting: Vec::new(),
        generation: 0,
    });

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The ids of the jobs that run when the game closes.
    fn wanted() -> Vec<String> {
        let Some((backups, _)) = SCHEDULER_LINK.get() else {
            return Vec::new();
        };
        backups
            .jobs()
            .map(|jobs| {
                jobs.into_iter()
                    .filter(|j| j.folders.as_ref().is_some_and(|f| f.after_game_closes()))
                    .map(|j| j.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The feature started: watch if a job asks for it.
    pub fn start() {
        state().running = true;
        refresh();
    }

    /// The feature stopped: stop watching; a pause under way ends with
    /// no backup.
    pub fn stop() {
        let backend = {
            let mut s = state();
            s.running = false;
            s.generation += 1;
            s.backend.take()
        };
        if let Some(b) = backend {
            b.shutdown();
        }
    }

    /// Jobs changed: watch only while the feature runs and a job asks.
    pub fn refresh() {
        let want = state().running && !wanted().is_empty();
        let has = state().backend.is_some();
        if want && !has {
            open();
        } else if !want && has {
            let backend = state().backend.take();
            if let Some(b) = backend {
                b.shutdown();
            }
        }
    }

    fn open() {
        let backend = match native::open(Arc::new(|_| {})) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("sotyware: cannot watch for guild wars 2 closing: {e}");
                return;
            }
        };
        let sink: FrontSink = Arc::new(|event| {
            if let FrontEvent::Front(w) = event
                && !w.own
                && model::is_game(&w.process)
            {
                seen(native::window_process(w.id));
            }
        });
        if let Err(e) = backend.watch_front(sink) {
            eprintln!("sotyware: cannot watch for guild wars 2 closing: {e}");
            backend.shutdown();
            return;
        }
        let old = {
            let mut s = state();
            if !s.running {
                drop(s);
                backend.shutdown();
                return;
            }
            s.backend.replace(backend)
        };
        if let Some(b) = old {
            b.shutdown();
        }
    }

    /// A game window of process `pid` came to the front: wait for the
    /// process to end, on a thread of its own (runs on the backend's
    /// thread, so it returns at once).
    fn seen(pid: u32) {
        if pid == 0 {
            return;
        }
        {
            let mut s = state();
            if s.waiting.contains(&pid) {
                return;
            }
            s.waiting.push(pid);
            s.generation += 1;
        }
        let spawned = std::thread::Builder::new()
            .name("sotyware-gw2-exit".into())
            .spawn(move || ended(pid, native::wait_for_exit(pid)));
        if let Err(e) = spawned {
            eprintln!("sotyware: cannot wait for guild wars 2 to close: {e}");
            state().waiting.retain(|p| *p != pid);
        }
    }

    fn ended(pid: u32, result: Result<(), String>) {
        let generation = {
            let mut s = state();
            s.waiting.retain(|p| *p != pid);
            if let Err(e) = result {
                eprintln!("sotyware: cannot wait for guild wars 2 to close: {e}");
                return;
            }
            if !s.waiting.is_empty() || !s.running {
                return;
            }
            s.generation
        };
        std::thread::sleep(SETTLE);
        {
            let s = state();
            if !s.running || s.generation != generation || !s.waiting.is_empty() {
                return;
            }
        }
        let Some((backups, accounts)) = SCHEDULER_LINK.get() else {
            return;
        };
        let jobs = wanted();
        if jobs.is_empty() {
            return;
        }
        let (backups, accounts) = (Arc::clone(backups), Arc::clone(accounts));
        tauri::async_runtime::spawn(async move {
            for job in jobs {
                backups.run_unattended(Arc::clone(&accounts), &job).await;
            }
        });
    }
}

#[cfg(all(test, windows))]
mod tests {
    use crate::automation::native;

    #[test]
    fn waiting_for_a_process_returns_once_it_ended() {
        let mut child = std::process::Command::new("ping")
            .args(["-n", "3", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        native::wait_for_exit(child.id()).unwrap();
        assert!(child.try_wait().unwrap().is_some(), "it has ended");
        assert!(started.elapsed() >= std::time::Duration::from_secs(1));
        assert!(
            native::wait_for_exit(u32::MAX - 2).is_err(),
            "no such process"
        );
    }
}
