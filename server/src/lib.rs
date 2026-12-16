//! sotyware's account and end-to-end encrypted sync service (ADR-032).
//!
//! The service authenticates users and devices and stores, per account:
//! an Argon2id password hash, devices with their public keys, hashed
//! session tokens, the recovery wrap and device wraps of the account key,
//! the encrypted vault and the sync items it refers to (ADR-056). The last
//! four are client-side
//! ciphertext: the service never holds a key that decrypts them and has no
//! access to any storage provider. Design and API contract:
//! docs/architecture/accounts.md; operations: docs/development/server.md.

pub mod api;
pub mod db;
pub mod mail;
pub mod security;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Largest request body (a vault plus JSON overhead).
pub const MAX_BODY: usize = 2 * 1024 * 1024;
/// Largest vault envelope accepted.
pub const MAX_VAULT: usize = 1024 * 1024;
/// Largest item envelope accepted (ADR-056): a 1 MiB chunk of plaintext,
/// encrypted and base64-encoded, fits.
pub const MAX_ITEM: usize = 1_500_000;
/// What one account may keep in items, in envelope bytes (ADR-056).
pub const MAX_ITEM_BYTES: i64 = 64 * 1024 * 1024;
/// How many items one account may keep (ADR-056).
pub const MAX_ITEMS: i64 = 20_000;

/// Settings of one running service.
#[derive(Clone, Debug)]
pub struct Config {
    pub cost: security::Cost,
    pub access_ttl_ms: i64,
    pub refresh_ttl_ms: i64,
    pub code_ttl_ms: i64,
    pub enrollment_ttl_ms: i64,
    /// Take the client address from `X-Forwarded-For` (only behind a proxy
    /// that overwrites it).
    pub trust_proxy: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cost: security::Cost::PRODUCTION,
            access_ttl_ms: 15 * 60_000,
            refresh_ttl_ms: 30 * 24 * 3_600_000,
            code_ttl_ms: 15 * 60_000,
            enrollment_ttl_ms: 15 * 60_000,
            trust_proxy: false,
        }
    }
}

/// Shared state of the handlers.
pub struct AppState {
    pub db: Mutex<rusqlite::Connection>,
    pub config: Config,
    pub limits: security::Limits,
    /// Verified against for unknown emails, so they take as long as known
    /// ones.
    pub dummy_hash: String,
    /// Failed sign-ins for addresses without an account, kept in memory so
    /// lockouts look the same for them: `(failures, locked until)`.
    unknown: Mutex<HashMap<String, (i64, i64)>>,
    /// Wakes the mail delivery task (`mail::run`) after a mail was queued.
    pub mail_queued: tokio::sync::Notify,
    /// Milliseconds since the epoch (replaceable in tests).
    pub clock: Box<dyn Fn() -> i64 + Send + Sync>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl AppState {
    pub fn new(conn: rusqlite::Connection, config: Config) -> Arc<Self> {
        Arc::new(Self {
            dummy_hash: security::hash_password("not-a-real-password-for-timing", config.cost),
            db: Mutex::new(conn),
            config,
            limits: security::Limits::default(),
            unknown: Mutex::new(HashMap::new()),
            mail_queued: tokio::sync::Notify::new(),
            clock: Box::new(now_ms),
        })
    }

    pub fn with_clock(
        mut self: Arc<Self>,
        clock: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::get_mut(&mut self).expect("not shared yet").clock = Box::new(clock);
        self
    }

    fn unknown_lock(&self, email: &str) -> i64 {
        self.unknown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(email)
            .map_or(0, |(_, until)| *until)
    }

    fn unknown_failure(&self, email: &str, now: i64) {
        let mut map = self.unknown.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 100_000 {
            map.retain(|_, (_, until)| *until > now);
        }
        let e = map.entry(email.to_owned()).or_insert((0, 0));
        e.0 += 1;
        e.1 = now + security::lockout_ms(e.0);
    }
}

/// How often the service applies its retention rules (`db::purge`).
pub const PURGE_EVERY: std::time::Duration = std::time::Duration::from_secs(3_600);

/// Applies the retention rules once (ADR-048).
pub async fn purge_now(state: &Arc<AppState>) -> Result<db::Purged, String> {
    let state = Arc::clone(state);
    tokio::task::spawn_blocking(move || {
        let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
        db::purge(&conn, (state.clock)()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The retention task: purges at start, then every `PURGE_EVERY`, until the
/// runtime stops. Logs counts only, never an address or an id.
pub async fn run_purge(state: Arc<AppState>) {
    loop {
        match purge_now(&state).await {
            Ok(p) if !p.is_empty() => {
                eprintln!(
                    "sotyware-server: purged {} sessions, {} codes, {} unverified accounts, {} audit events, {} accounts due for deletion",
                    p.sessions, p.codes, p.unverified_accounts, p.audit_events, p.deleted_accounts
                );
                if p.deleted_accounts > 0 {
                    state.mail_queued.notify_one();
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("sotyware-server: cannot purge: {e}"),
        }
        tokio::time::sleep(PURGE_EVERY).await;
    }
}
