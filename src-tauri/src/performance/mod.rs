//! The Performance page (ADR-083): the processor time and memory sotyware
//! itself uses, the browser engine that draws its windows included.
//!
//! Measuring must not cost what it measures: there is no timer and no
//! history here. The system's counters are read when the open page asks,
//! and once when the dashboard goes out of sight and once when it is back,
//! whose difference is what sotyware used in the background
//! ([`Performance::visibility_changed`]). Nothing is stored or synced.

pub mod system;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::State;

use crate::journal::now_ms;

/// What one of sotyware's processes does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub enum Kind {
    /// sotyware itself: every feature runs here.
    App,
    /// WebKitGTK: a window's page.
    Page,
    /// WebKitGTK: loads the pages.
    Network,
    /// WebKitGTK: draws the pages, where it uses a process for that.
    Graphics,
    /// WebView2, whose processes all have the same name.
    Engine,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub kind: Kind,
    pub name: String,
    /// Processor time used since it started, all cores added up.
    pub cpu_ms: u64,
    /// Bytes.
    pub memory: Option<u64>,
    pub threads: Option<u32>,
}

/// Processor time of the whole computer, all cores added up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuTime {
    pub busy_ms: u64,
    pub total_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    pub processors: u32,
    pub memory: Option<u64>,
    pub memory_used: Option<u64>,
    pub cpu: Option<CpuTime>,
}

/// The last time the dashboard was out of sight: hidden or minimized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Background {
    pub ended_ms: i64,
    pub lasted_ms: u64,
    pub cpu_ms: u64,
    /// At its end.
    pub memory: Option<u64>,
}

/// What `performance_reading` returns. Counters only grow: the page
/// computes the use from two readings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub at_ms: i64,
    /// Since sotyware started, on a clock nobody sets.
    pub uptime_ms: u64,
    pub processes: Vec<Process>,
    /// The browser engine's processes are among them.
    pub engine_counted: bool,
    pub computer: Computer,
    pub background: Option<Background>,
}

/// Processor time used between two readings: a process that ended or
/// started meanwhile counts what is known of it.
fn cpu_between(before: &[Process], after: &[Process]) -> u64 {
    after
        .iter()
        .map(|p| {
            let had = before.iter().find(|b| b.pid == p.pid);
            p.cpu_ms.saturating_sub(had.map_or(0, |b| b.cpu_ms))
        })
        .sum()
}

/// `None` if one of them is not known.
fn memory_of(processes: &[Process]) -> Option<u64> {
    processes.iter().map(|p| p.memory).sum()
}

#[derive(Default)]
struct Periods {
    /// When the dashboard went out of sight, and the counters then.
    since: Option<(Instant, Vec<Process>)>,
    last: Option<Background>,
}

/// Managed state.
pub struct Performance {
    started: Instant,
    periods: Mutex<Periods>,
}

impl Performance {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            started: Instant::now(),
            periods: Mutex::default(),
        })
    }

    /// The dashboard came into or went out of sight. Reads the counters:
    /// not for the event loop.
    pub fn visibility_changed(&self, visible: bool) {
        self.period(visible, Instant::now(), now_ms(), system::processes());
    }

    fn period(&self, visible: bool, now: Instant, at_ms: i64, processes: Vec<Process>) {
        let mut periods = self.periods.lock().unwrap_or_else(|e| e.into_inner());
        if !visible {
            periods.since = Some((now, processes));
        } else if let Some((since, before)) = periods.since.take() {
            periods.last = Some(Background {
                ended_ms: at_ms,
                lasted_ms: millis(now.saturating_duration_since(since)),
                cpu_ms: cpu_between(&before, &processes),
                memory: memory_of(&processes),
            });
        }
    }

    fn read(&self) -> Reading {
        Reading {
            at_ms: now_ms(),
            uptime_ms: millis(self.started.elapsed()),
            processes: system::processes(),
            engine_counted: system::ENGINE_COUNTED,
            computer: system::computer(),
            background: self.periods.lock().unwrap_or_else(|e| e.into_inner()).last,
        }
    }
}

fn millis(d: std::time::Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Allowed by `allow-performance-reading`.
#[tauri::command]
pub async fn performance_reading(
    performance: State<'_, Arc<Performance>>,
) -> Result<Reading, String> {
    let performance = Arc::clone(&performance);
    tokio::task::spawn_blocking(move || performance.read())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn process(pid: u32, cpu_ms: u64, memory: Option<u64>) -> Process {
        Process {
            pid,
            kind: Kind::App,
            name: "x".to_owned(),
            cpu_ms,
            memory,
            threads: Some(1),
        }
    }

    #[test]
    fn the_background_is_what_was_used_out_of_sight() {
        let p = Performance::new();
        let start = Instant::now();
        // Shown for the first time: nothing was hidden before.
        p.period(true, start, 0, vec![process(1, 500, Some(9))]);
        assert_eq!(p.read().background, None);
        p.period(
            false,
            start,
            0,
            vec![process(1, 1000, Some(9)), process(2, 70, Some(9))],
        );
        // Process 2 ended, process 3 started.
        p.period(
            true,
            start + Duration::from_secs(60),
            99,
            vec![process(1, 1200, Some(5)), process(3, 30, Some(6))],
        );
        let last = Background {
            ended_ms: 99,
            lasted_ms: 60_000,
            cpu_ms: 230,
            memory: Some(11),
        };
        assert_eq!(p.read().background, Some(last));
        // Shown while shown: still that period.
        p.period(true, start + Duration::from_secs(90), 100, Vec::new());
        assert_eq!(p.read().background, Some(last));
    }

    #[test]
    fn memory_that_is_not_known_is_not_guessed() {
        assert_eq!(
            memory_of(&[process(1, 0, Some(3)), process(2, 0, None)]),
            None
        );
    }

    /// `src/performance.ts` parses exactly this shape.
    #[test]
    fn the_page_receives_this_shape() {
        let reading = Reading {
            at_ms: 1,
            uptime_ms: 2,
            processes: vec![process(3, 4, Some(5))],
            engine_counted: true,
            computer: Computer {
                processors: 8,
                memory: Some(6),
                memory_used: None,
                cpu: Some(CpuTime {
                    busy_ms: 7,
                    total_ms: 8,
                }),
            },
            background: Some(Background {
                ended_ms: 9,
                lasted_ms: 10,
                cpu_ms: 11,
                memory: None,
            }),
        };
        assert_eq!(
            serde_json::to_value(reading).unwrap(),
            serde_json::json!({
                "atMs": 1,
                "uptimeMs": 2,
                "processes": [
                    { "pid": 3, "kind": "app", "name": "x", "cpuMs": 4, "memory": 5, "threads": 1 }
                ],
                "engineCounted": true,
                "computer": {
                    "processors": 8, "memory": 6, "memoryUsed": null,
                    "cpu": { "busyMs": 7, "totalMs": 8 }
                },
                "background": { "endedMs": 9, "lastedMs": 10, "cpuMs": 11, "memory": null }
            })
        );
    }
}
