//! The Network page (ADR-076): what this computer's network looks like
//! (interfaces, addresses, gateway, DNS), how much passes through it now
//! and passed before, which programs hold connections, and, when the user
//! asks, the public addresses and a speed test.
//!
//! Everything stays on this computer: the history and the speed tests are
//! in `network.sqlite3`, no part of it has a source in
//! `account::settings`, and the feature's own switch is left out of the
//! sync too (`features::LOCAL_ONLY`). While the `network` feature runs, one
//! timer reads the counters once a minute for the history; everything else
//! is read when the page asks. Only the public addresses, the speed test
//! (`cloudflare`), the route to the internet (`route`, ADR-077) and the
//! download of the location data (`location`, ADR-078) contact anyone, each
//! only on the user's click.

pub mod cloudflare;
pub mod location;
pub mod model;
pub mod route;
pub mod system;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::Duration;

use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use crate::cloud::dashboard::{CommandError, ErrorKind};
use crate::features::StoreError;
use crate::journal::now_ms;
use cloudflare::{Progress, PublicAddresses};
use location::{LocationStatus, Locations, Place, Transfer};
use model::{Connection, Counters, Hour, HourRow, Interface, Recorder, Share, SpeedTest};
use route::Route;
use system::System;

/// How often the counters are read for the history.
const RECORD_EVERY: Duration = Duration::from_secs(60);
/// How many readings pass between two writes to the disk.
const SAVE_EVERY: u32 = 5;
/// The speed tests kept and shown.
pub const MAX_SPEED_TESTS: usize = 100;
/// The addresses located at once: a route's and this computer's.
const MAX_LOCATED: usize = 64;

/// Where the history and the speed tests are kept.
pub trait NetworkStore: Send {
    /// Adds traffic to its hours and forgets hours before `keep_from_ms`.
    fn add_hours(&mut self, rows: &[HourRow], keep_from_ms: i64) -> Result<(), StoreError>;
    /// The hours from `from_ms` on, oldest first.
    fn hours(&mut self, from_ms: i64) -> Result<Vec<HourRow>, StoreError>;
    fn add_speed_test(&mut self, test: &SpeedTest) -> Result<(), StoreError>;
    /// Newest first.
    fn speed_tests(&mut self) -> Result<Vec<SpeedTest>, StoreError>;
    fn clear(&mut self) -> Result<(), StoreError>;
}

/// What `network_status` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    pub enabled: bool,
    pub host_name: Option<String>,
    pub interfaces: Vec<Interface>,
}

/// One interface's counters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub id: String,
    #[serde(flatten)]
    pub counters: Counters,
}

/// What `network_traffic` returns: every interface's counters at one time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficReading {
    pub at_ms: i64,
    /// The counters start again at 4 GiB (macOS).
    pub wraps_at32_bits: bool,
    pub interfaces: Vec<Reading>,
}

/// What `network_connections` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    /// Why there is no list on this system.
    pub unavailable: Option<String>,
    /// How many there are, those left out of the list included.
    pub total: usize,
    pub connections: Vec<Connection>,
}

/// What `network_history` returns.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub hours: Vec<Hour>,
    pub interfaces: Vec<Share>,
    pub speed_tests: Vec<SpeedTest>,
    /// Why the history could not be read or is not being kept.
    pub storage_error: Option<String>,
}

type Store = Result<Box<dyn NetworkStore>, String>;

/// The network, managed state.
pub struct Network {
    enabled: AtomicBool,
    system: Box<dyn System>,
    /// The interfaces as last read: whose counters are read.
    known: Mutex<Vec<Interface>>,
    recorder: Mutex<Recorder>,
    store: Mutex<Store>,
    timer: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// The running speed test, to cancel it.
    test: Mutex<Option<tokio::task::AbortHandle>>,
    service: (String, bool),
    plan: cloudflare::Plan,
    prober: Box<dyn route::Prober>,
    /// Held while a route is traced.
    tracing: Mutex<()>,
    /// The target's web server, and whether it must be HTTPS.
    edge: (String, bool),
    locations: Locations,
    location_service: (String, bool),
    /// The running download of the location data.
    transfer: Mutex<Option<Arc<Transfer>>>,
}

/// The link the `network` feature turns this on and off through; set once
/// in `run()`.
pub static LINK: OnceLock<Arc<Network>> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn other(message: impl Into<String>) -> CommandError {
    CommandError::new(ErrorKind::Other, message)
}

impl Network {
    /// `folder`: where the location data is kept.
    pub fn load(
        store: Result<Box<dyn NetworkStore>, StoreError>,
        folder: Result<PathBuf, String>,
    ) -> Arc<Self> {
        Arc::new(Self::new(Box::new(system::Native), store, folder))
    }

    fn new(
        system: Box<dyn System>,
        store: Result<Box<dyn NetworkStore>, StoreError>,
        folder: Result<PathBuf, String>,
    ) -> Self {
        let store = store.map_err(|e| {
            eprintln!("sotyware: the network history is not kept: {e}");
            e.to_string()
        });
        Self {
            enabled: AtomicBool::new(false),
            system,
            known: Mutex::default(),
            recorder: Mutex::default(),
            store: Mutex::new(store),
            timer: Mutex::default(),
            test: Mutex::default(),
            service: (cloudflare::SERVICE.to_owned(), true),
            plan: cloudflare::PLAN,
            prober: Box::new(route::Native),
            tracing: Mutex::default(),
            edge: (route::EDGE.to_owned(), true),
            locations: Locations::new(folder),
            location_service: (location::SERVICE.to_owned(), true),
            transfer: Mutex::default(),
        }
    }

    /// The feature starts: the history counts from now on.
    pub fn start(self: &Arc<Self>) {
        self.enabled.store(true, Ordering::SeqCst);
        lock(&self.recorder).restart();
        let this = Arc::clone(self);
        let task = tauri::async_runtime::spawn(async move {
            let mut readings = 0u32;
            loop {
                let network = Arc::clone(&this);
                let save = readings % SAVE_EVERY == SAVE_EVERY - 1;
                let _ = tokio::task::spawn_blocking(move || {
                    network.record();
                    if save {
                        network.save();
                    }
                })
                .await;
                readings = readings.wrapping_add(1);
                tokio::time::sleep(RECORD_EVERY).await;
            }
        });
        if let Some(old) = lock(&self.timer).replace(task) {
            old.abort();
        }
    }

    /// The feature stops (or sotyware quits): what was counted is saved and
    /// nothing is read any more.
    pub fn stop(&self) {
        if let Some(t) = lock(&self.timer).take() {
            t.abort();
        }
        self.cancel_test();
        self.cancel_location_download();
        if self.enabled.load(Ordering::SeqCst) {
            self.record();
            self.save();
        }
        self.enabled.store(false, Ordering::SeqCst);
        lock(&self.recorder).restart();
    }

    fn require_enabled(&self) -> Result<(), CommandError> {
        if self.enabled.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(CommandError::new(
                ErrorKind::InvalidInput,
                "the Network page is turned off in Settings › Features",
            ))
        }
    }

    fn read_interfaces(&self) -> Vec<Interface> {
        let mut list = self.system.interfaces();
        model::mark_counted(&mut list);
        *lock(&self.known) = list.clone();
        list
    }

    /// One reading of the counted interfaces for the history.
    fn record(&self) {
        // Read again each time: a card may have been plugged in.
        let mut list = self.read_interfaces();
        list.retain(|i| i.counted);
        let counters = self.system.counters(&list);
        let mut recorder = lock(&self.recorder);
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        recorder.record(
            now_ms(),
            system::WRAPS_AT_32_BITS,
            list.iter()
                .filter_map(|i| Some((i.id.as_str(), i.name.as_str(), counters.get(&i.id)?))),
        );
    }

    /// Writes what was counted since the last save. What cannot be written
    /// stays for the next one.
    fn save(&self) {
        let mut recorder = lock(&self.recorder);
        let rows = recorder.pending();
        if rows.is_empty() {
            return;
        }
        if let Ok(store) = lock(&self.store).as_mut() {
            match store.add_hours(&rows, now_ms() - model::KEEP_MS) {
                Ok(()) => recorder.saved(),
                Err(e) => eprintln!("sotyware: failed to save the network history: {e}"),
            }
        }
    }

    /// The interfaces now. Turned off, nothing is read.
    pub fn status(&self) -> NetworkStatus {
        if !self.enabled.load(Ordering::SeqCst) {
            return NetworkStatus {
                enabled: false,
                host_name: None,
                interfaces: Vec::new(),
            };
        }
        NetworkStatus {
            enabled: true,
            host_name: self.system.host_name(),
            interfaces: self.read_interfaces(),
        }
    }

    /// The counters of the interfaces last returned.
    pub fn traffic(&self) -> Result<TrafficReading, CommandError> {
        self.require_enabled()?;
        let known = lock(&self.known).clone();
        let counters = self.system.counters(&known);
        Ok(TrafficReading {
            at_ms: now_ms(),
            wraps_at32_bits: system::WRAPS_AT_32_BITS,
            interfaces: counters
                .into_iter()
                .map(|(id, counters)| Reading { id, counters })
                .collect(),
        })
    }

    pub fn connections(&self) -> Result<Connections, CommandError> {
        self.require_enabled()?;
        Ok(match self.system.connections() {
            Ok(mut list) => {
                let total = list.len();
                // What talks to someone first, if the list is cut.
                list.sort_by_key(|c| (c.state != "established", c.remote_ip.is_none()));
                list.truncate(model::MAX_CONNECTIONS);
                Connections {
                    unavailable: None,
                    total,
                    connections: list,
                }
            }
            Err(why) => Connections {
                unavailable: Some(why),
                total: 0,
                connections: Vec::new(),
            },
        })
    }

    /// Traces the route to the internet, one at a time. Takes seconds;
    /// nothing of it is kept.
    pub fn trace_route(&self) -> Result<Route, CommandError> {
        self.require_enabled()?;
        let _tracing = match self.tracing.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return Err(CommandError::new(
                    ErrorKind::Busy,
                    "the route is already being traced",
                ));
            }
        };
        let own: Vec<_> = self
            .read_interfaces()
            .iter()
            .flat_map(|i| &i.ipv4)
            .filter_map(|a| a.ip.parse().ok())
            .collect();
        route::trace(self.prober.as_ref(), &own, || {
            self.enabled.load(Ordering::SeqCst)
        })
        .map_err(|e| CommandError::new(ErrorKind::Network, e))
    }

    /// The traced route with the target's site, once it was reached. A site
    /// that does not tell is only missing.
    pub async fn route(self: &Arc<Self>) -> Result<Route, CommandError> {
        let this = Arc::clone(self);
        let mut route = blocking(move || this.trace_route()).await?;
        if route.reached
            && let Ok(seen) = cloudflare::edge(&self.edge.0, self.edge.1).await
        {
            route.public_ip = Some(seen.ip);
            route.site = seen.server;
        }
        Ok(route)
    }

    pub fn location_status(&self) -> Result<LocationStatus, CommandError> {
        self.require_enabled()?;
        Ok(LocationStatus {
            installed: self
                .locations
                .installed(now_ms())
                .map_err(|e| CommandError::new(ErrorKind::Storage, e))?,
            downloading: lock(&self.transfer).as_ref().map(|t| t.progress()),
        })
    }

    /// Downloads the location data, one download at a time.
    pub async fn download_locations(&self) -> Result<(), CommandError> {
        self.require_enabled()?;
        let transfer = Arc::new(Transfer::default());
        {
            let mut slot = lock(&self.transfer);
            if slot.is_some() {
                return Err(CommandError::new(
                    ErrorKind::Busy,
                    "the location data is already being downloaded",
                ));
            }
            *slot = Some(Arc::clone(&transfer));
        }
        let (base, https_only) = &self.location_service;
        let done = self
            .locations
            .download(base, *https_only, now_ms(), &transfer)
            .await;
        *lock(&self.transfer) = None;
        done.map_err(|e| CommandError::new(ErrorKind::Network, e))
    }

    pub fn cancel_location_download(&self) {
        if let Some(t) = lock(&self.transfer).as_ref() {
            t.cancel();
        }
    }

    pub fn delete_locations(&self) -> Result<(), CommandError> {
        self.require_enabled()?;
        if lock(&self.transfer).is_some() {
            return Err(CommandError::new(
                ErrorKind::Busy,
                "the location data is being downloaded",
            ));
        }
        self.locations
            .delete()
            .map_err(|e| CommandError::new(ErrorKind::Storage, e))
    }

    pub fn locate(&self, addresses: &[String]) -> Result<Vec<Option<Place>>, CommandError> {
        self.require_enabled()?;
        if addresses.len() > MAX_LOCATED {
            return Err(CommandError::new(
                ErrorKind::InvalidInput,
                "too many addresses at once",
            ));
        }
        self.locations
            .locate(addresses)
            .map_err(|e| CommandError::new(ErrorKind::Storage, e))
    }

    /// The history from `from_ms` on, up to now.
    pub fn history(&self, from_ms: i64) -> Result<History, CommandError> {
        self.require_enabled()?;
        self.record();
        self.save();
        let mut store = lock(&self.store);
        let read = match store.as_mut() {
            Ok(s) => s
                .hours(model::hour_of(from_ms))
                .and_then(|h| Ok((h, s.speed_tests()?)))
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.clone()),
        };
        let (rows, speed_tests, storage_error) = match read {
            Ok((rows, tests)) => (rows, tests, None),
            Err(e) => (Vec::new(), Vec::new(), Some(e)),
        };
        let (hours, interfaces) = model::summarize(&rows);
        Ok(History {
            hours,
            interfaces,
            speed_tests,
            storage_error,
        })
    }

    /// Deletes the history and the speed tests; counting starts again now.
    pub fn clear(&self) -> Result<(), CommandError> {
        self.require_enabled()?;
        {
            let mut recorder = lock(&self.recorder);
            match lock(&self.store).as_mut() {
                Ok(s) => s
                    .clear()
                    .map_err(|e| CommandError::new(ErrorKind::Storage, e.to_string()))?,
                Err(e) => return Err(CommandError::new(ErrorKind::Storage, e.clone())),
            }
            recorder.restart();
        }
        self.record();
        Ok(())
    }

    /// Runs a speed test, one at a time, and keeps its result. A result
    /// that could not be saved is still returned.
    pub async fn speed_test(
        self: &Arc<Self>,
        report: impl Fn(Progress) + Send + Sync + 'static,
    ) -> Result<SpeedTest, CommandError> {
        self.require_enabled()?;
        let task = {
            let mut slot = lock(&self.test);
            if slot.as_ref().is_some_and(|t| !t.is_finished()) {
                return Err(CommandError::new(
                    ErrorKind::Busy,
                    "a speed test is already running",
                ));
            }
            let (base, https_only) = self.service.clone();
            let plan = self.plan;
            let task = tokio::spawn(async move {
                cloudflare::speed_test(&base, https_only, plan, &report).await
            });
            *slot = Some(task.abort_handle());
            task
        };
        let m = match task.await {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => return Err(CommandError::new(ErrorKind::Network, e)),
            Err(e) if e.is_cancelled() => {
                return Err(other("the speed test was cancelled"));
            }
            Err(_) => return Err(other("the speed test ended unexpectedly")),
        };
        let test = SpeedTest {
            at_ms: now_ms(),
            download: m.download,
            upload: m.upload,
            latency_ms: m.latency_ms,
            jitter_ms: m.jitter_ms,
            bytes: m.bytes,
            server: m.server,
            interface: lock(&self.known)
                .iter()
                .find(|i| i.is_default)
                .map(|i| i.name.clone()),
        };
        let this = Arc::clone(self);
        let kept = test.clone();
        blocking(move || {
            if let Ok(s) = lock(&this.store).as_mut()
                && let Err(e) = s.add_speed_test(&kept)
            {
                eprintln!("sotyware: failed to save the speed test: {e}");
            }
            Ok(())
        })
        .await?;
        Ok(test)
    }

    pub fn cancel_test(&self) {
        if let Some(t) = lock(&self.test).take() {
            t.abort();
        }
    }
}

type Networks<'a> = State<'a, Arc<Network>>;

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| other(e.to_string()))?
}

/// Allowed by `allow-network-status`.
#[tauri::command]
pub async fn network_status(state: Networks<'_>) -> Result<NetworkStatus, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || Ok(network.status())).await
}

/// Allowed by `allow-network-traffic`.
#[tauri::command]
pub async fn network_traffic(state: Networks<'_>) -> Result<TrafficReading, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.traffic()).await
}

/// Allowed by `allow-network-connections`.
#[tauri::command]
pub async fn network_connections(state: Networks<'_>) -> Result<Connections, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.connections()).await
}

/// Allowed by `allow-network-history`.
#[tauri::command]
pub async fn network_history(state: Networks<'_>, from_ms: i64) -> Result<History, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.history(from_ms)).await
}

/// Allowed by `allow-clear-network-history`.
#[tauri::command]
pub async fn clear_network_history(state: Networks<'_>) -> Result<(), CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.clear()).await
}

/// Asks Cloudflare which addresses this computer is seen under; only on
/// the user's click, and nothing of the answer is kept. Allowed by
/// `allow-find-public-addresses`.
#[tauri::command]
pub async fn find_public_addresses(state: Networks<'_>) -> Result<PublicAddresses, CommandError> {
    state.require_enabled()?;
    let (base, https_only) = &state.service;
    cloudflare::public_addresses(base, *https_only)
        .await
        .map_err(|e| CommandError::new(ErrorKind::Network, e))
}

/// Pings the routers on the way to Cloudflare and asks which of its sites
/// answered; only on the user's click. Allowed by
/// `allow-trace-network-route`.
#[tauri::command]
pub async fn trace_network_route(state: Networks<'_>) -> Result<Route, CommandError> {
    Arc::clone(&state).route().await
}

/// Allowed by `allow-location-data-status`.
#[tauri::command]
pub async fn location_data_status(state: Networks<'_>) -> Result<LocationStatus, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.location_status()).await
}

/// Downloads DB-IP's city database (ADR-078); only on the user's click.
/// Allowed by `allow-download-location-data`.
#[tauri::command]
pub async fn download_location_data(state: Networks<'_>) -> Result<(), CommandError> {
    // A task of its own: it ends properly when the page is gone.
    let network = Arc::clone(&state);
    tokio::spawn(async move { network.download_locations().await })
        .await
        .map_err(|e| other(e.to_string()))?
}

/// Allowed by `allow-cancel-location-download`.
#[tauri::command]
pub fn cancel_location_download(state: Networks<'_>) {
    state.cancel_location_download();
}

/// Allowed by `allow-delete-location-data`.
#[tauri::command]
pub async fn delete_location_data(state: Networks<'_>) -> Result<(), CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.delete_locations()).await
}

/// Opens DB-IP's site in the browser: its licence asks for a link where its
/// data is shown. Allowed by `allow-open-location-source`.
#[tauri::command]
pub async fn open_location_source() -> Result<(), CommandError> {
    crate::github_page::open_in_browser(location::SOURCE).map_err(other)
}

/// Looks addresses up in the data on this computer; asks nobody. Allowed by
/// `allow-locate-addresses`.
#[tauri::command]
pub async fn locate_addresses(
    state: Networks<'_>,
    addresses: Vec<String>,
) -> Result<Vec<Option<Place>>, CommandError> {
    let network = Arc::clone(&state);
    blocking(move || network.locate(&addresses)).await
}

/// Allowed by `allow-run-speed-test`.
#[tauri::command]
pub async fn run_speed_test(
    state: Networks<'_>,
    on_event: Channel<Progress>,
) -> Result<SpeedTest, CommandError> {
    let network = Arc::clone(&state);
    network
        .speed_test(move |p| {
            let _ = on_event.send(p);
        })
        .await
}

/// Allowed by `allow-cancel-speed-test`.
#[tauri::command]
pub fn cancel_speed_test(state: Networks<'_>) {
    state.cancel_test();
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;

    use super::*;

    /// A computer with a card and a VPN over it; both count `bytes`.
    #[derive(Clone, Default)]
    struct Fake {
        bytes: Arc<Mutex<u64>>,
        reads: Arc<Mutex<usize>>,
    }

    impl System for Fake {
        fn interfaces(&self) -> Vec<Interface> {
            *lock(&self.reads) += 1;
            let i = |id: &str, physical| Interface {
                id: id.into(),
                name: id.to_uppercase(),
                physical,
                is_default: physical,
                up: true,
                ..Interface::default()
            };
            vec![i("eth0", true), i("tun0", false)]
        }
        fn counters(&self, list: &[Interface]) -> BTreeMap<String, Counters> {
            let c = Counters {
                rx_bytes: *lock(&self.bytes),
                ..Counters::default()
            };
            list.iter().map(|i| (i.id.clone(), c.clone())).collect()
        }
        fn connections(&self) -> Result<Vec<Connection>, String> {
            let c = |state, port| Connection {
                protocol: "tcp",
                local_ip: "127.0.0.1".into(),
                local_port: port,
                remote_ip: None,
                remote_port: None,
                state,
                program: None,
                pid: None,
            };
            let mut all = vec![c("listening", 1); model::MAX_CONNECTIONS];
            all.push(c("established", 2));
            Ok(all)
        }
        fn host_name(&self) -> Option<String> {
            Some("desk".into())
        }
    }

    #[derive(Default)]
    struct Memory {
        rows: Vec<HourRow>,
        tests: Vec<SpeedTest>,
    }

    impl NetworkStore for Memory {
        fn add_hours(&mut self, rows: &[HourRow], _: i64) -> Result<(), StoreError> {
            self.rows.extend_from_slice(rows);
            Ok(())
        }
        fn hours(&mut self, from: i64) -> Result<Vec<HourRow>, StoreError> {
            let rows = self.rows.iter().filter(|r| r.hour_ms >= from);
            Ok(rows.cloned().collect())
        }
        fn add_speed_test(&mut self, t: &SpeedTest) -> Result<(), StoreError> {
            self.tests.insert(0, t.clone());
            Ok(())
        }
        fn speed_tests(&mut self) -> Result<Vec<SpeedTest>, StoreError> {
            Ok(self.tests.clone())
        }
        fn clear(&mut self) -> Result<(), StoreError> {
            *self = Self::default();
            Ok(())
        }
    }

    fn network(fake: &Fake) -> Network {
        Network::new(
            Box::new(fake.clone()),
            Ok(Box::new(Memory::default())),
            Err("no folder".to_owned()),
        )
    }

    #[test]
    fn turned_off_nothing_is_read() {
        let fake = Fake::default();
        let n = network(&fake);
        let status = n.status();
        assert!(!status.enabled && status.interfaces.is_empty() && status.host_name.is_none());
        assert_eq!(n.traffic().unwrap_err().kind, ErrorKind::InvalidInput);
        assert!(n.connections().is_err() && n.history(0).is_err() && n.clear().is_err());
        assert_eq!(n.trace_route().unwrap_err().kind, ErrorKind::InvalidInput);
        assert!(n.location_status().is_err() && n.delete_locations().is_err());
        assert!(n.locate(&[]).is_err());
        n.stop();
        assert_eq!(*lock(&fake.reads), 0);
    }

    #[test]
    fn the_history_counts_cards_only_and_starts_again_when_cleared() {
        let fake = Fake::default();
        let n = network(&fake);
        n.enabled.store(true, Ordering::SeqCst);
        *lock(&fake.bytes) = 1000;
        assert!(n.history(0).unwrap().hours.is_empty());
        *lock(&fake.bytes) = 1700;
        let h = n.history(0).unwrap();
        // Two rows if the hour just changed.
        assert_eq!(h.hours.iter().map(|x| x.rx).sum::<u64>(), 700);
        assert_eq!(h.interfaces.len(), 1);
        assert_eq!(
            (h.interfaces[0].name.as_str(), h.interfaces[0].rx),
            ("ETH0", 700)
        );
        assert_eq!(h.storage_error, None);
        *lock(&fake.bytes) = 1800;
        n.clear().unwrap();
        *lock(&fake.bytes) = 1805;
        let h = n.history(0).unwrap();
        assert_eq!(h.hours.iter().map(|x| x.rx).sum::<u64>(), 5);
    }

    #[test]
    fn without_a_database_the_rest_still_works() {
        let n = Network::new(
            Box::new(Fake::default()),
            Err(StoreError::new("disk on fire")),
            Err("no folder".to_owned()),
        );
        n.enabled.store(true, Ordering::SeqCst);
        assert_eq!(n.status().interfaces.len(), 2);
        assert_eq!(n.traffic().unwrap().interfaces.len(), 2);
        let h = n.history(0).unwrap();
        assert!(h.storage_error.unwrap().contains("disk on fire"));
        assert_eq!(n.clear().unwrap_err().kind, ErrorKind::Storage);
    }

    #[test]
    fn a_long_list_of_connections_keeps_those_in_use() {
        let n = network(&Fake::default());
        n.enabled.store(true, Ordering::SeqCst);
        let c = n.connections().unwrap();
        assert_eq!(c.total, model::MAX_CONNECTIONS + 1);
        assert_eq!(c.connections.len(), model::MAX_CONNECTIONS);
        assert_eq!(c.connections[0].state, "established");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reached_route_names_the_site_and_its_addresses_are_located() {
        let folder = location::tests::Folder::new("network");
        let mut n = network(&Fake::default());
        n.locations = Locations::new(Ok(folder.0.clone()));
        let month = "2026-11";
        n.location_service = (
            location::tests::server(month, "DBIP-City-Lite").await,
            false,
        );
        n.edge = (cloudflare::tests::server(StatusCode::OK).await, false);
        let way = [Some((route::tests::ROUTER, route::Kind::Reached))];
        n.prober = Box::new(route::tests::Fake::new(&way));
        n.enabled.store(true, Ordering::SeqCst);
        let n = Arc::new(n);
        let r = n.route().await.unwrap();
        assert_eq!(r.site.as_deref(), Some("CDG"));
        assert_eq!(r.public_ip.as_deref(), Some("203.0.113.7"));

        // The clock decides the month asked for, so the data is put there.
        let (base, _) = &n.location_service;
        let now = location::tests::NOW;
        n.locations
            .download(base, false, now, &Transfer::default())
            .await
            .unwrap();
        assert!(n.location_status().unwrap().installed.is_some());
        let found = n.locate(&["203.0.113.7".to_owned()]).unwrap();
        assert!(found[0].is_some());
        let many = vec![String::new(); MAX_LOCATED + 1];
        assert_eq!(n.locate(&many).unwrap_err().kind, ErrorKind::InvalidInput);

        *lock(&n.transfer) = Some(Arc::default());
        let busy = n.download_locations().await.unwrap_err();
        assert_eq!(busy.kind, ErrorKind::Busy);
        assert_eq!(n.delete_locations().unwrap_err().kind, ErrorKind::Busy);
        assert!(n.location_status().unwrap().downloading.is_some());
        *lock(&n.transfer) = None;
        n.delete_locations().unwrap();
        assert!(n.location_status().unwrap().installed.is_none());
    }

    #[test]
    fn one_route_is_traced_at_a_time() {
        let mut n = network(&Fake::default());
        let way = [Some((route::tests::ROUTER, route::Kind::Reached))];
        n.prober = Box::new(route::tests::Fake::new(&way));
        n.enabled.store(true, Ordering::SeqCst);
        let held = lock(&n.tracing);
        assert_eq!(n.trace_route().unwrap_err().kind, ErrorKind::Busy);
        drop(held);
        let r = n.trace_route().unwrap();
        assert!(r.reached);
        assert_eq!(r.hops.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_speed_test_at_a_time_kept_or_cancelled() {
        let mut n = network(&Fake::default());
        n.service = (cloudflare::tests::server(StatusCode::OK).await, false);
        n.plan = cloudflare::tests::SHORT;
        let n = Arc::new(n);
        n.enabled.store(true, Ordering::SeqCst);
        n.status();

        let (started, mut running) = tokio::sync::mpsc::unbounded_channel();
        let first = {
            let n = Arc::clone(&n);
            tokio::spawn(async move {
                n.speed_test(move |p| {
                    let _ = started.send(p);
                })
                .await
            })
        };
        running.recv().await.unwrap();
        let busy = n.speed_test(|_| {}).await.unwrap_err();
        assert_eq!(busy.kind, ErrorKind::Busy);
        n.cancel_test();
        let e = first.await.unwrap().unwrap_err();
        assert!(e.message.contains("cancelled"), "{}", e.message);
        assert!(n.history(0).unwrap().speed_tests.is_empty());

        let done = n.speed_test(|_| {}).await.unwrap();
        assert_eq!(done.interface.as_deref(), Some("ETH0"));
        assert_eq!(n.history(0).unwrap().speed_tests, [done]);
    }

    /// `src/network.ts` parses exactly these shapes.
    #[test]
    fn the_page_receives_these_shapes() {
        let r = TrafficReading {
            at_ms: 5,
            wraps_at32_bits: false,
            interfaces: vec![Reading {
                id: "eth0".into(),
                counters: Counters {
                    rx_bytes: 1,
                    ..Counters::default()
                },
            }],
        };
        assert_eq!(
            serde_json::to_value(r).unwrap(),
            serde_json::json!({
                "atMs": 5, "wrapsAt32Bits": false,
                "interfaces": [{
                    "id": "eth0", "rxBytes": 1, "txBytes": 0,
                    "rxPackets": null, "txPackets": null, "rxErrors": null,
                    "txErrors": null, "rxDropped": null, "txDropped": null,
                }],
            })
        );
        assert_eq!(
            serde_json::to_value(Progress::Download {
                speed: 1.0,
                done: 0.5
            })
            .unwrap(),
            serde_json::json!({ "phase": "download", "speed": 1.0, "done": 0.5 })
        );
        assert_eq!(
            serde_json::to_value(Progress::Latency).unwrap(),
            serde_json::json!({ "phase": "latency" })
        );
    }

    /// The real service, only when asked for by hand: uses the internet.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "contacts Cloudflare"]
    async fn the_real_service_answers() {
        let a = cloudflare::public_addresses(cloudflare::SERVICE, true)
            .await
            .unwrap();
        assert!(a.ipv4.is_some() || a.ipv6.is_some());
        let plan = cloudflare::Plan {
            phase: Duration::from_secs(4),
            warm_up: Duration::from_secs(1),
            ..cloudflare::PLAN
        };
        let m = cloudflare::speed_test(cloudflare::SERVICE, true, plan, &|_| {})
            .await
            .unwrap();
        println!("{m:?}");
        assert!(m.download > 0.0 && m.upload > 0.0);
    }
}
