//! The optional sotyware account and end-to-end encrypted sync (ADR-032).
//!
//! - [`crypto`]: keys, envelopes, wraps, recovery key format (RustCrypto).
//! - [`vault`]: the vault document and the three-way merge.
//! - [`client`]: HTTPS access to the account service.
//! - This module: [`AccountService`] (managed state) and the commands of
//!   the Account page.
//!
//! What stays where: the refresh token, this device's X25519 private key
//! and the account key are in the OS credential store ([`SecretStore`],
//! entries `sotyware-account/<name>`); the access token only in memory; the
//! account and device ids, the highest vault revision seen and the last
//! synced vault (ciphertext) in `account.sqlite3`. The service receives
//! the vault and key wraps as ciphertext only, and a key proof (one-way).
//! The page never receives a token or a key; it receives the recovery key
//! exactly once, to show it, and sends a typed recovery key when unlocking.
//!
//! Synced: storage accounts (configuration and credentials), backup jobs,
//! and, as sync items (ADR-056, [`items`]), the notes overlay's notes and
//! the autoclicker's macros. Not synced: local paths, journal entries,
//! running work, recent items, feature switches (per device).
//!
//! Without a configured service (a test-profile build whose run names
//! none) the Account page says so and nothing is sent.

pub mod client;
pub mod crypto;
pub mod items;
pub mod settings;
pub mod vault;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::State;
use zeroize::Zeroizing;

use crate::backup::Backups;
use crate::cloud::account::AccountConfig;
use crate::cloud::credentials::{Credentials, Secret};
use crate::cloud::dashboard::{CloudAccounts, CommandError, ErrorKind};
use crate::cloud::keyring::SecretStore;
use crate::features::StoreError;
use crate::journal::now_ms;
use crate::updates::{UpdateError, Updates};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use client::{Http, HttpError};
use crypto::{CryptoError, DeviceKey, SecretKey};
use items::{Blob, ItemSource, LocalItem, SyncedItem};
use settings::SettingSource;
use vault::{Doc, ITEM_KINDS, Record, TrustedDevice};

/// The production account service, deployed 2026-11-17
/// (`docs/development/server-setup.md`). Release
/// and development builds use it; test-profile builds never do.
pub const PRODUCTION_SERVER: Option<&str> = Some("https://accounts.sotyware.com");

/// How long after the last change to something synced a sync starts by
/// itself (ADR-057): long enough that typing a note (autosaved every few
/// seconds) is one sync, short enough that a computer switched off soon
/// after has sent it.
pub const CHANGE_DELAY: Duration = Duration::from_secs(30);

/// From when everything since ADR-056 (notes, macros, settings and each
/// computer's state) syncs for every account: 2027-01-02 00:00 UTC, the
/// date the privacy notice announced on 2026-12-03 (ADR-060). Before it,
/// only for an account whose user turned it on ([`SYNC_MORE_KEY`]).
pub const SYNC_MORE_FROM_MS: i64 = 1_798_848_000_000;

/// The vault record that says the account's user turned on syncing
/// everything before [`SYNC_MORE_FROM_MS`] (ADR-060). Never removed.
pub const SYNC_MORE_KEY: &str = "sync-more:account";

/// Secret names in the OS credential store.
const REFRESH: &str = "refresh-token";
const DEVICE_KEY: &str = "device-key";
const ACCOUNT_KEY: &str = "account-key";

/// The service URL of this build: in development and test-profile builds
/// `SOTYWARE_ACCOUNT_SERVER` if set; otherwise [`PRODUCTION_SERVER`],
/// except in a test-profile build, which has none: a desktop test reaches
/// only a service its run names, never the users' accounts (ADR-027).
pub fn configured_server() -> Option<String> {
    #[cfg(any(debug_assertions, feature = "test-profile"))]
    if let Ok(v) = std::env::var("SOTYWARE_ACCOUNT_SERVER")
        && !v.is_empty()
    {
        return Some(v);
    }
    if cfg!(feature = "test-profile") {
        None
    } else {
        PRODUCTION_SERVER.map(str::to_owned)
    }
}

/// Where the local, non-secret state lives (`storage::SqliteAccountState`).
pub trait StateStore: Send {
    fn load(&mut self) -> Result<Option<String>, StoreError>;
    fn save(&mut self, state: &str) -> Result<(), StoreError>;
    fn clear(&mut self) -> Result<(), StoreError>;
    /// The user's own server (ADR-080), as JSON; signing out keeps it.
    fn load_server(&mut self) -> Result<Option<String>, StoreError> {
        Ok(None)
    }
    fn save_server(&mut self, _server: Option<&str>) -> Result<(), StoreError> {
        Err(StoreError::new("this store keeps no server"))
    }
}

/// The account server the user chose instead of sotyware's own service
/// (ADR-080).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnServer {
    pub url: String,
    /// The certificate's SHA-256; none for one the system trusts.
    pub fingerprint: Option<[u8; 32]>,
}

/// The server in use.
#[derive(Clone, Default)]
struct Endpoint {
    http: Option<Arc<Http>>,
    error: Option<String>,
    own: bool,
}

impl Endpoint {
    fn new(http: Option<Result<Http, String>>, own: bool) -> Self {
        let (http, error) = match http {
            Some(Ok(h)) => (Some(Arc::new(h)), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, None),
        };
        Self { http, error, own }
    }
}

/// What the server says about itself, and the update there is for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub version: String,
    /// Whether this account may update it from here.
    pub can_update: bool,
    /// A newer version of the server in sotyware's latest release.
    pub available: Option<String>,
    /// Why that could not be checked.
    pub check_error: Option<String>,
}

/// How long the server may take to come back after an update: it lets
/// requests finish, tries the new version for a minute and, if that fails,
/// starts the previous one.
const UPDATE_WAIT: Duration = Duration::from_secs(120);
/// Sending the package to the server may take this long.
const UPDATE_SEND: Duration = Duration::from_secs(10 * 60);

/// The local state (no secret).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalState {
    pub account_id: String,
    pub email: String,
    pub device_id: String,
    pub device_name: String,
    /// The highest vault revision this device has seen (rollback check).
    pub highest_revision: i64,
    /// The last vault this device synced, encrypted (the merge base).
    pub base_envelope: Option<String>,
    pub last_sync_ms: Option<i64>,
    pub last_sync_error: Option<String>,
    /// Per sync item (`note:<id>`, `macro:<id>`): what this device last
    /// agreed with the vault on, the item's merge base (ADR-056).
    #[serde(default)]
    pub items: BTreeMap<String, SyncedItem>,
    /// What the last sync could not do for single items (uploads, downloads
    /// or writes that failed and are tried again next time) while the rest
    /// synced.
    #[serde(default)]
    pub sync_notice: Option<String>,
    /// Settings a sync could not take here (ADR-058), with this device's
    /// value then (`null`: it had none): while it is unchanged, it is not
    /// offered back to the vault.
    #[serde(default)]
    pub held_settings: BTreeMap<String, Value>,
    /// When the user turned on syncing everything on this computer
    /// (ADR-060), until the vault holds [`SYNC_MORE_KEY`].
    #[serde(default)]
    pub sync_more_accepted_ms: Option<i64>,
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    /// Whether this build has an account service at all.
    pub configured: bool,
    pub service: Option<String>,
    /// Whether it is a server the user chose (ADR-080).
    pub own_server: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    pub device_id: Option<String>,
    /// `enrolled`, `pending`, `none` (sync not set up) or `unknown`.
    pub vault_access: String,
    pub last_sync_ms: Option<i64>,
    pub last_sync_error: Option<String>,
    /// Notes or macros the last sync could not upload, download or write
    /// here (tried again next time), while everything else synced.
    pub sync_notice: Option<String>,
    /// Records whose local change lost to another device's (kept as
    /// conflict copies in the vault).
    pub conflicts: Vec<ConflictInfo>,
    pub storage_error: Option<String>,
    /// Whether notes, macros, settings and each computer's state sync for
    /// this account (ADR-060).
    pub sync_more: bool,
    /// From when they sync for every account.
    pub sync_more_from_ms: i64,
    /// When a deletion asked for is carried out (ADR-069); none pending, or
    /// the service could not be asked, gives `None`.
    pub deletion_due_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictInfo {
    pub key: String,
    /// The record it conflicts with.
    pub of: String,
    pub summary: String,
}

fn http_error(e: &HttpError) -> CommandError {
    let kind = match e.status {
        0 => ErrorKind::Network,
        401 => ErrorKind::InvalidCredentials,
        403 => ErrorKind::AccessDenied,
        409 => ErrorKind::Partial,
        429 => ErrorKind::Busy,
        400 => ErrorKind::InvalidInput,
        _ => ErrorKind::Provider,
    };
    CommandError::new(kind, e.to_string())
}

fn crypto_error(e: &CryptoError) -> CommandError {
    CommandError::new(
        match e {
            CryptoError::RecoveryKey => ErrorKind::InvalidInput,
            _ => ErrorKind::Integrity,
        },
        e.to_string(),
    )
}

fn secret_error(e: impl std::fmt::Display) -> CommandError {
    CommandError::new(ErrorKind::CredentialStore, e.to_string())
}

fn not_signed_in() -> CommandError {
    CommandError::new(
        ErrorKind::InvalidInput,
        "sign in to your sotyware account first",
    )
}

/// The account service: managed state.
pub struct AccountService {
    /// The service of this build ([`configured_server`]).
    default_server: Option<String>,
    endpoint: Mutex<Endpoint>,
    secrets: Arc<dyn SecretStore>,
    state: Mutex<Result<Box<dyn StateStore>, String>>,
    access: Mutex<Option<String>>,
    accounts: Arc<CloudAccounts>,
    backups: OnceLock<Arc<Backups>>,
    /// The kinds of sync items and where they live (notes, macros).
    sources: Mutex<Vec<Arc<dyn ItemSource>>>,
    /// The kinds of settings that sync (ADR-058), in the order they are
    /// applied.
    setting_sources: Mutex<Vec<Arc<dyn SettingSource>>>,
    /// One sync (or key operation) at a time.
    busy: tokio::sync::Mutex<()>,
    /// Counts the changes reported through [`local_change`](Self::local_change):
    /// only the last one's delayed sync runs.
    changes: AtomicU64,
    change_delay: Mutex<Duration>,
    /// [`SYNC_MORE_FROM_MS`], replaced in tests.
    sync_more_from: AtomicI64,
}

impl AccountService {
    pub fn new(
        server: Option<String>,
        secrets: Arc<dyn SecretStore>,
        state: Result<Box<dyn StateStore>, StoreError>,
        accounts: Arc<CloudAccounts>,
    ) -> Arc<Self> {
        let mut state = state;
        // A choice that cannot be read must not send this computer's
        // session to another server: no server then.
        let chosen = match state.as_mut().map(|s| s.load_server()) {
            Ok(Ok(Some(json))) => Some(
                serde_json::from_str::<OwnServer>(&json)
                    .map_err(|e| format!("your own server's address cannot be read: {e}"))
                    .and_then(|s| Http::with(&s.url, s.fingerprint)),
            ),
            Ok(Err(e)) => Some(Err(e.to_string())),
            Ok(Ok(None)) | Err(_) => None,
        };
        let endpoint = match chosen {
            Some(http) => Endpoint::new(Some(http), true),
            None => Endpoint::new(server.as_deref().map(Http::new), false),
        };
        Arc::new(Self {
            default_server: server,
            endpoint: Mutex::new(endpoint),
            secrets,
            state: Mutex::new(state.map_err(|e| e.to_string())),
            access: Mutex::new(None),
            accounts,
            backups: OnceLock::new(),
            sources: Mutex::new(Vec::new()),
            setting_sources: Mutex::new(Vec::new()),
            busy: tokio::sync::Mutex::new(()),
            changes: AtomicU64::new(0),
            change_delay: Mutex::new(CHANGE_DELAY),
            sync_more_from: AtomicI64::new(SYNC_MORE_FROM_MS),
        })
    }

    /// Lets backup jobs sync too. Once.
    pub fn with_backups(&self, backups: Arc<Backups>) {
        let _ = self.backups.set(backups);
    }

    /// Something synced changed on this computer (a note, a macro, a
    /// setting): a sync starts [`CHANGE_DELAY`] after the last such change,
    /// if this device may sync by itself (signed in, enrolled). One delayed
    /// sync after an event, not a periodic timer (ADR-057, amending
    /// ADR-042). Its outcome is recorded like any sync's.
    pub fn local_change(self: &Arc<Self>) {
        let generation = self.changes.fetch_add(1, Ordering::SeqCst) + 1;
        let delay = *self.change_delay.lock().unwrap_or_else(|e| e.into_inner());
        let this = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(this) = this.upgrade() else {
                return;
            };
            if this.changes.load(Ordering::SeqCst) != generation
                || !this.may_sync_by_itself()
                || !this.syncs_more()
            {
                return;
            }
            if let Err(e) = this.sync().await {
                eprintln!("sotyware: the sync after a change failed: {}", e.message);
            }
        });
    }

    /// Replaces [`CHANGE_DELAY`] (tests).
    #[cfg(test)]
    pub fn set_change_delay(&self, delay: Duration) {
        *self.change_delay.lock().unwrap_or_else(|e| e.into_inner()) = delay;
    }

    /// Replaces [`SYNC_MORE_FROM_MS`] (tests).
    #[cfg(test)]
    pub fn set_sync_more_from(&self, ms: i64) {
        self.sync_more_from.store(ms, Ordering::SeqCst);
    }

    /// Whether everything syncs for this account (ADR-060): from
    /// [`SYNC_MORE_FROM_MS`], or once its user turned it on, on this
    /// computer or another (the last synced vault holds [`SYNC_MORE_KEY`]).
    /// Reads local state only.
    fn syncs_more(&self) -> bool {
        now_ms() >= self.sync_more_from.load(Ordering::SeqCst) || self.sync_more_turned_on()
    }

    /// Whether the account's user turned on syncing everything, on this
    /// computer or another (ADR-060), whatever the date: what also lets
    /// Coins sync before their own date (ADR-063). Reads local state only.
    pub fn sync_more_turned_on(&self) -> bool {
        let Ok(Some(state)) = self.local() else {
            return false;
        };
        if state.sync_more_accepted_ms.is_some() {
            return true;
        }
        let (Ok(Some(ak)), Some(env)) = (self.account_key(), state.base_envelope.as_deref()) else {
            return false;
        };
        decrypt_doc(&ak, &state.account_id, env).is_ok_and(|d| holds_sync_more(&d.records))
    }

    /// Turns on syncing everything for this account before
    /// [`SYNC_MORE_FROM_MS`] (ADR-060): the user agreed after reading what
    /// it sends. The next sync records it in the vault, where the account's
    /// other computers see it. It cannot be turned off: from that date it is
    /// how sync works for everyone.
    pub async fn accept_sync_more(&self) -> Result<(), CommandError> {
        let _busy = self.busy.lock().await;
        let mut state = self.signed_in()?;
        if state.sync_more_accepted_ms.is_none() {
            state.sync_more_accepted_ms = Some(now_ms());
            self.save_local(&state)?;
        }
        self.sync_locked(false).await
    }

    /// The sotyware account signed in here, if any (its id). Reads local
    /// state only.
    pub fn signed_in_account(&self) -> Option<String> {
        self.local().ok().flatten().map(|s| s.account_id)
    }

    /// Whether a sync may start without the user: a service, a session and
    /// the account key on this computer. Reads local state only.
    fn may_sync_by_itself(&self) -> bool {
        self.endpoint().http.is_some()
            && matches!(self.local(), Ok(Some(_)))
            && matches!(self.account_key(), Ok(Some(_)))
    }

    /// Lets one kind of sync item sync too (ADR-056).
    pub fn with_items(&self, source: Arc<dyn ItemSource>) {
        self.sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    /// Lets one kind of setting sync too (ADR-058); applied in the order
    /// added.
    pub fn with_settings(&self, source: Arc<dyn SettingSource>) {
        self.setting_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn http(&self) -> Result<Arc<Http>, CommandError> {
        let endpoint = self.endpoint();
        endpoint.http.ok_or_else(|| {
            CommandError::new(
                ErrorKind::InvalidConfiguration,
                endpoint.error.unwrap_or_else(|| {
                    "sotyware accounts are not available in this build: no account service is configured".into()
                }),
            )
        })
    }

    fn local(&self) -> Result<Option<LocalState>, CommandError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let store = guard
            .as_mut()
            .map_err(|e| CommandError::new(ErrorKind::Storage, e.clone()))?;
        Ok(store
            .load()
            .map_err(|e| CommandError::new(ErrorKind::Storage, e.to_string()))?
            .and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn save_local(&self, s: &LocalState) -> Result<(), CommandError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let store = guard
            .as_mut()
            .map_err(|e| CommandError::new(ErrorKind::Storage, e.clone()))?;
        store
            .save(&serde_json::to_string(s).expect("serializes"))
            .map_err(|e| CommandError::new(ErrorKind::Storage, e.to_string()))
    }

    fn clear_local(&self) -> Result<(), CommandError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(store) = guard.as_mut() {
            store
                .clear()
                .map_err(|e| CommandError::new(ErrorKind::Storage, e.to_string()))?;
        }
        Ok(())
    }

    fn signed_in(&self) -> Result<LocalState, CommandError> {
        self.local()?.ok_or_else(not_signed_in)
    }

    fn secret(&self, name: &str) -> Result<Option<Zeroizing<String>>, CommandError> {
        self.secrets.get(name).map_err(secret_error)
    }

    fn device_key(&self) -> Result<DeviceKey, CommandError> {
        if let Some(s) = self.secret(DEVICE_KEY)? {
            return Ok(DeviceKey::from_secret(
                &SecretKey::from_base64(&s).map_err(|e| crypto_error(&e))?,
            ));
        }
        let k = DeviceKey::generate();
        self.secrets
            .set(DEVICE_KEY, &k.secret().to_base64())
            .map_err(secret_error)?;
        Ok(k)
    }

    fn account_key(&self) -> Result<Option<SecretKey>, CommandError> {
        match self.secret(ACCOUNT_KEY)? {
            Some(s) => Ok(Some(
                SecretKey::from_base64(&s).map_err(|e| crypto_error(&e))?,
            )),
            None => Ok(None),
        }
    }

    fn store_account_key(&self, ak: &SecretKey) -> Result<(), CommandError> {
        self.secrets
            .set(ACCOUNT_KEY, &ak.to_base64())
            .map_err(secret_error)
    }

    /// One authenticated call; refreshes the access token once on 401.
    async fn api(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), CommandError> {
        self.api_http(method, path, body)
            .await?
            .map_err(|e| http_error(&e))
    }

    /// [`api`](Self::api) with the service's refusal as it came (status and
    /// code), for callers that tell refusals apart; the outer error is a
    /// session that could not be renewed.
    async fn api_http(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Result<(u16, Value), HttpError>, CommandError> {
        let http = self.http()?;
        let token = self
            .access
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(t) = &token {
            match http.call(method, path, Some(t), body.clone()).await {
                Err(e) if e.status == 401 => {}
                other => return Ok(other),
            }
        }
        self.refresh().await?;
        let token = self
            .access
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Ok(http.call(method, path, token.as_deref(), body).await)
    }

    async fn refresh(&self) -> Result<(), CommandError> {
        let http = self.http()?;
        let Some(refresh) = self.secret(REFRESH)? else {
            return Err(not_signed_in());
        };
        let (_, t) = http
            .call(
                "POST",
                "/v1/sessions/refresh",
                None,
                Some(json!({ "refreshToken": &*refresh })),
            )
            .await
            .map_err(|e| {
                if e.status == 401 {
                    CommandError::new(
                        ErrorKind::InvalidCredentials,
                        "your session ended; sign in again",
                    )
                } else {
                    http_error(&e)
                }
            })?;
        // The user moved to another server meanwhile: these tokens are not
        // for it.
        if !self.http().is_ok_and(|now| Arc::ptr_eq(&now, &http)) {
            return Err(CommandError::new(
                ErrorKind::Busy,
                "the account server was changed; try again",
            ));
        }
        self.take_tokens(&t)?;
        Ok(())
    }

    // ------------------------------------------------------------ server

    /// Uses the user's own server (ADR-080), or with `None` sotyware's
    /// service again. The server must answer first. A session goes along
    /// only where the server knows it, that is, holds this account's
    /// database (a server that was moved); otherwise nothing changes.
    pub async fn use_server(&self, own: Option<OwnServer>) -> Result<(), CommandError> {
        let invalid = |e: String| CommandError::new(ErrorKind::InvalidInput, e);
        let _busy = self.busy.lock().await;
        let http = match &own {
            Some(s) => Some(Http::with(&s.url, s.fingerprint)),
            None => self.default_server.as_deref().map(Http::new),
        }
        .transpose()
        .map_err(invalid)?;
        let mut tokens = None;
        if let Some(http) = &http {
            let (_, health) = http
                .call("GET", "/healthz", None, None)
                .await
                .map_err(|e| http_error(&e))?;
            if health["status"] != "ok" || health["api"] != "v1" {
                return Err(invalid("this is not a sotyware server".into()));
            }
            if let Some(state) = self.local()? {
                let refresh = self.secret(REFRESH)?.ok_or_else(not_signed_in)?;
                let body = json!({ "refreshToken": &*refresh });
                let (_, t) = http
                    .call("POST", "/v1/sessions/refresh", None, Some(body))
                    .await
                    .map_err(|e| match e.status {
                        401 => invalid("this server does not know this computer's sign-in; sign out first, then change the server and sign in there".into()),
                        _ => http_error(&e),
                    })?;
                if t["accountId"] != state.account_id.as_str() {
                    return Err(invalid("this server answered for another account".into()));
                }
                tokens = Some(t);
            }
        } else if self.local()?.is_some() {
            return Err(invalid("sign out first".into()));
        }
        let json = own
            .as_ref()
            .map(|s| serde_json::to_string(s).expect("serializes"));
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .as_mut()
                .map_err(|e| CommandError::new(ErrorKind::Storage, e.clone()))?
                .save_server(json.as_deref())
                .map_err(|e| CommandError::new(ErrorKind::Storage, e.to_string()))?;
        }
        *self.endpoint.lock().unwrap_or_else(|e| e.into_inner()) =
            Endpoint::new(http.map(Ok), own.is_some());
        *self.access.lock().unwrap_or_else(|e| e.into_inner()) = None;
        tokens.map_or(Ok(()), |t| self.take_tokens(&t))
    }

    /// The server's version and rights, `None` from a service too old to
    /// say.
    async fn server_version(&self) -> Result<Option<(semver::Version, bool)>, CommandError> {
        let v = match self.api_http("GET", "/v1/server", None).await? {
            Ok((_, v)) => v,
            Err(e) if e.status == 404 => return Ok(None),
            Err(e) => return Err(http_error(&e)),
        };
        let version = v["version"].as_str().and_then(|v| v.parse().ok());
        let can_update = v["admin"] == true && v["updatable"] == true;
        Ok(version.map(|v| (v, can_update)))
    }

    /// What runs on the server and, for its administrator, whether
    /// sotyware's latest release has a newer one.
    pub async fn server_info(&self, updates: &Updates) -> Result<Option<ServerInfo>, CommandError> {
        self.signed_in()?;
        let Some((version, can_update)) = self.server_version().await? else {
            return Ok(None);
        };
        let latest = if can_update {
            updates.server_release().await
        } else {
            Ok(None)
        };
        let (available, check_error) = match latest {
            Ok(r) => (r.map(|r| r.version).filter(|v| *v > version), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Ok(Some(ServerInfo {
            version: version.to_string(),
            can_update,
            available: available.map(|v| v.to_string()),
            check_error,
        }))
    }

    /// Sends the server the package of sotyware's latest release and waits
    /// until it runs; returns its version. Checked here, and again by the
    /// server, against the release key.
    pub async fn update_server(&self, updates: &Updates) -> Result<String, CommandError> {
        let _busy = self.busy.lock().await;
        self.signed_in()?;
        let provider = |m: String| CommandError::new(ErrorKind::Provider, m);
        let failed = |e: UpdateError| CommandError::new(ErrorKind::Integrity, e.to_string());
        let (running, _) = self
            .server_version()
            .await?
            .ok_or_else(|| provider("this server cannot be updated from the app".into()))?;
        let release = updates
            .server_release()
            .await
            .map_err(failed)?
            .filter(|r| r.version > running)
            .ok_or_else(|| provider("the server is up to date".into()))?;
        let package = updates.server_package(&release).await.map_err(failed)?;
        // A fresh session, so that none is renewed while the new version is
        // on trial: going back to the database from before would lose it.
        self.refresh().await?;
        let token = self
            .access
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let body = json!({
            "manifest": B64.encode(&release.manifest),
            "signature": release.signature,
            "package": B64.encode(&package),
        });
        drop(package);
        self.http()?
            .call_within(
                "POST",
                "/v1/server/update",
                token.as_deref(),
                Some(body),
                Some(UPDATE_SEND),
            )
            .await
            .map_err(|e| http_error(&e))?;
        let deadline = tokio::time::Instant::now() + UPDATE_WAIT;
        let mut answers = false;
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(2)).await;
            match self.server_version().await {
                Ok(Some((v, _))) if v >= release.version => return Ok(v.to_string()),
                other => answers = other.is_ok(),
            }
        }
        Err(provider(if answers {
            format!(
                "version {} did not start on the server; it went back to {running} and its data from before",
                release.version
            )
        } else {
            "the server received the update but does not answer; look at its log on the NAS".into()
        }))
    }

    fn take_tokens(&self, t: &Value) -> Result<(), CommandError> {
        let (Some(access), Some(refresh)) = (t["accessToken"].as_str(), t["refreshToken"].as_str())
        else {
            return Err(CommandError::new(
                ErrorKind::Provider,
                "the account service sent no tokens",
            ));
        };
        self.secrets.set(REFRESH, refresh).map_err(secret_error)?;
        *self.access.lock().unwrap_or_else(|e| e.into_inner()) = Some(access.to_owned());
        Ok(())
    }

    // ------------------------------------------------------------ status

    pub async fn status(&self) -> AccountStatus {
        let local = self.local();
        let (state, storage_error) = match local {
            Ok(s) => (s, None),
            Err(e) => (None, Some(e.message)),
        };
        let endpoint = self.endpoint();
        let mut vault_access = "unknown".to_owned();
        let mut deletion_due_ms = None;
        if state.is_some()
            && endpoint.http.is_some()
            && let Ok((_, a)) = self.api("GET", "/v1/account", None).await
        {
            deletion_due_ms = a["deletionDueMs"].as_i64();
            vault_access = match (a["device"]["state"].as_str(), a["syncSetUp"].as_bool()) {
                (Some("enrolled"), _) => "enrolled".into(),
                (_, Some(true)) => "pending".into(),
                _ => "none".into(),
            };
        }
        let conflicts = self.conflicts().unwrap_or_default();
        AccountStatus {
            configured: endpoint.http.is_some(),
            service: endpoint.http.as_ref().map(|h| h.base().to_owned()),
            own_server: endpoint.own,
            signed_in: state.is_some(),
            email: state.as_ref().map(|s| s.email.clone()),
            device_id: state.as_ref().map(|s| s.device_id.clone()),
            vault_access,
            last_sync_ms: state.as_ref().and_then(|s| s.last_sync_ms),
            last_sync_error: state.as_ref().and_then(|s| s.last_sync_error.clone()),
            sync_notice: state.as_ref().and_then(|s| s.sync_notice.clone()),
            conflicts,
            storage_error: storage_error.or(endpoint.error),
            sync_more: self.syncs_more(),
            sync_more_from_ms: self.sync_more_from.load(Ordering::SeqCst),
            deletion_due_ms,
        }
    }

    /// The conflict copies in the last synced vault.
    fn conflicts(&self) -> Result<Vec<ConflictInfo>, CommandError> {
        let Some(state) = self.local()? else {
            return Ok(Vec::new());
        };
        let Some(ak) = self.account_key()? else {
            return Ok(Vec::new());
        };
        let Some(env) = state.base_envelope.as_deref() else {
            return Ok(Vec::new());
        };
        let doc = decrypt_doc(&ak, &state.account_id, env)?;
        Ok(doc
            .records
            .iter()
            .filter(|(k, r)| k.starts_with("conflict:") && !r.deleted)
            .map(|(k, r)| ConflictInfo {
                key: k.clone(),
                of: k
                    .trim_start_matches("conflict:")
                    .rsplit_once(':')
                    .map_or(k.clone(), |(of, _)| of.to_owned()),
                summary: describe(k.trim_start_matches("conflict:"), &r.data),
            })
            .collect())
    }

    // ------------------------------------------------------- registration

    pub async fn register(&self, email: &str, password: &str) -> Result<(), CommandError> {
        self.http()?
            .call(
                "POST",
                "/v1/accounts",
                None,
                Some(json!({ "email": email, "password": password })),
            )
            .await
            .map(drop)
            .map_err(|e| http_error(&e))
    }

    pub async fn verify(
        &self,
        email: &str,
        code: &str,
        password: &str,
    ) -> Result<(), CommandError> {
        self.http()?
            .call(
                "POST",
                "/v1/accounts/verify",
                None,
                Some(json!({ "email": email, "code": code, "password": password })),
            )
            .await
            .map(drop)
            .map_err(|e| http_error(&e))
    }

    /// Signs in this device; returns its vault access.
    pub async fn sign_in(
        &self,
        email: &str,
        password: &str,
        device_name: &str,
    ) -> Result<String, CommandError> {
        let http = self.http()?;
        let device = self.device_key()?;
        let previous = self.local()?;
        let (_, t) = http
            .call(
                "POST",
                "/v1/sessions",
                None,
                Some(json!({
                    "email": email,
                    "password": password,
                    "device": {
                        "id": previous.as_ref().map(|p| p.device_id.clone()),
                        "name": device_name,
                        "platform": std::env::consts::OS,
                        "publicKey": device.public_base64(),
                    }
                })),
            )
            .await
            .map_err(|e| http_error(&e))?;
        self.take_tokens(&t)?;
        let account_id = t["accountId"].as_str().unwrap_or_default().to_owned();
        let same_account = previous
            .as_ref()
            .is_some_and(|p| p.account_id == account_id);
        if !same_account {
            // Another account than before: nothing of the old one applies.
            self.secrets.delete(ACCOUNT_KEY).map_err(secret_error)?;
        }
        let state = LocalState {
            account_id,
            email: email.trim().to_lowercase(),
            device_id: t["deviceId"].as_str().unwrap_or_default().to_owned(),
            device_name: device_name.to_owned(),
            ..if same_account {
                previous.unwrap_or_default()
            } else {
                LocalState::default()
            }
        };
        self.save_local(&state)?;
        let access = t["vaultAccess"].as_str().unwrap_or("none").to_owned();
        if access != "enrolled" {
            self.secrets.delete(ACCOUNT_KEY).map_err(secret_error)?;
        }
        Ok(access)
    }

    /// Ends the session here; local storage accounts stay. The account key
    /// and tokens are removed from this computer.
    pub async fn sign_out(&self) -> Result<(), CommandError> {
        if self.local()?.is_some() && self.endpoint().http.is_some() {
            let _ = self.api("DELETE", "/v1/sessions/current", None).await;
        }
        for name in [REFRESH, ACCOUNT_KEY] {
            self.secrets.delete(name).map_err(secret_error)?;
        }
        *self.access.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.clear_local()
    }

    // ------------------------------------------------------------- keys

    /// First device: creates the account key and the recovery key, uploads
    /// the recovery wrap, this device's wrap and the first vault. Returns
    /// the recovery key to show once.
    pub async fn set_up_sync(&self) -> Result<Zeroizing<String>, CommandError> {
        let _busy = self.busy.lock().await;
        let state = self.signed_in()?;
        let device = self.device_key()?;
        let (ak, rk) = (SecretKey::generate(), SecretKey::generate());
        let proof = crypto::key_proof(&ak, &state.account_id);
        self.api(
            "PUT",
            "/v1/recovery",
            Some(json!({ "wrap": crypto::wrap_with_recovery(&ak, &rk, &state.account_id), "newKeyProof": proof })),
        )
        .await?;
        let sealed = crypto::seal_for_device(&ak, &state.account_id, &device.public_base64())
            .map_err(|e| crypto_error(&e))?;
        self.api(
            "PUT",
            "/v1/devices/current/wrap",
            Some(json!({ "wrap": sealed, "keyProof": proof })),
        )
        .await?;
        self.store_account_key(&ak)?;
        self.sync_locked(true).await?;
        Ok(crypto::format_recovery_key(&rk))
    }

    /// Whether `typed` is this account's recovery key (it unwraps the
    /// recovery wrap). Used to make sure the user wrote it down correctly.
    pub async fn check_recovery_key(&self, typed: &str) -> Result<bool, CommandError> {
        let state = self.signed_in()?;
        let rk = crypto::parse_recovery_key(typed).map_err(|e| crypto_error(&e))?;
        let (_, r) = self.api("GET", "/v1/recovery", None).await?;
        let wrap = r["wrap"].as_str().unwrap_or_default();
        Ok(crypto::unwrap_with_recovery(wrap, &rk, &state.account_id).is_ok())
    }

    /// A pending device unlocks with the recovery key and enrolls itself.
    pub async fn unlock(&self, typed: &str) -> Result<(), CommandError> {
        let _busy = self.busy.lock().await;
        let state = self.signed_in()?;
        let rk = crypto::parse_recovery_key(typed).map_err(|e| crypto_error(&e))?;
        let (_, r) = self.api("GET", "/v1/recovery", None).await?;
        let ak = crypto::unwrap_with_recovery(
            r["wrap"].as_str().unwrap_or_default(),
            &rk,
            &state.account_id,
        )
        .map_err(|_| {
            CommandError::new(
                ErrorKind::InvalidInput,
                "this recovery key does not unlock this account",
            )
        })?;
        self.enroll_self(&state, &ak).await?;
        self.sync_locked(true).await
    }

    async fn enroll_self(&self, state: &LocalState, ak: &SecretKey) -> Result<(), CommandError> {
        let device = self.device_key()?;
        let sealed = crypto::seal_for_device(ak, &state.account_id, &device.public_base64())
            .map_err(|e| crypto_error(&e))?;
        self.api(
            "PUT",
            "/v1/devices/current/wrap",
            Some(json!({ "wrap": sealed, "keyProof": crypto::key_proof(ak, &state.account_id) })),
        )
        .await?;
        self.store_account_key(ak)
    }

    /// A pending device asks an enrolled one for approval: the request id
    /// and the fingerprint to compare on both screens.
    pub async fn request_approval(&self) -> Result<(String, String), CommandError> {
        self.signed_in()?;
        let (_, r) = self.api("POST", "/v1/enrollments", None).await?;
        let id = r["id"].as_str().unwrap_or_default().to_owned();
        let pk = r["publicKey"].as_str().unwrap_or_default();
        Ok((id.clone(), crypto::fingerprint(pk, &id)))
    }

    /// The requesting device checks its request; on approval it opens the
    /// sealed key, keeps it, and syncs. Returns the request's state.
    pub async fn approval_status(&self, id: &str) -> Result<String, CommandError> {
        let state = self.signed_in()?;
        let (_, r) = self
            .api("GET", &format!("/v1/enrollments/{id}"), None)
            .await?;
        let s = r["state"].as_str().unwrap_or("unknown").to_owned();
        if s == "approved"
            && let Some(sealed) = r["sealedKey"].as_str()
        {
            let ak = crypto::open_for_device(&self.device_key()?, &state.account_id, sealed)
                .map_err(|e| crypto_error(&e))?;
            self.store_account_key(&ak)?;
            let _busy = self.busy.lock().await;
            self.sync_locked(true).await?;
        }
        Ok(s)
    }

    /// Pending requests with their fingerprints (enrolled devices only).
    pub async fn enrollments(&self) -> Result<Vec<Value>, CommandError> {
        self.signed_in()?;
        let (_, r) = self.api("GET", "/v1/enrollments", None).await?;
        Ok(r["enrollments"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|e| {
                let fp = crypto::fingerprint(
                    e["publicKey"].as_str().unwrap_or_default(),
                    e["id"].as_str().unwrap_or_default(),
                );
                json!({
                    "id": e["id"],
                    "deviceName": e["deviceName"],
                    "platform": e["platform"],
                    "createdMs": e["createdMs"],
                    "fingerprint": fp,
                })
            })
            .collect())
    }

    /// Approves (seals the account key to the requesting device and adds it
    /// to the trusted devices in the vault) or rejects a request.
    pub async fn answer_enrollment(&self, id: &str, approve: bool) -> Result<(), CommandError> {
        let state = self.signed_in()?;
        if !approve {
            self.api("POST", &format!("/v1/enrollments/{id}/reject"), None)
                .await?;
            return Ok(());
        }
        let ak = self.account_key()?.ok_or_else(|| {
            CommandError::new(
                ErrorKind::InvalidInput,
                "this device cannot approve others: it has no key yet",
            )
        })?;
        let (_, list) = self.api("GET", "/v1/enrollments", None).await?;
        let req = list["enrollments"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == id))
            .cloned()
            .ok_or_else(|| {
                CommandError::new(
                    ErrorKind::OutdatedPlan,
                    "this request expired or was answered",
                )
            })?;
        let pk = req["publicKey"].as_str().unwrap_or_default().to_owned();
        let sealed =
            crypto::seal_for_device(&ak, &state.account_id, &pk).map_err(|e| crypto_error(&e))?;
        self.api(
            "POST",
            &format!("/v1/enrollments/{id}/approve"),
            Some(json!({ "sealedKey": sealed, "keyProof": crypto::key_proof(&ak, &state.account_id) })),
        )
        .await?;
        let _busy = self.busy.lock().await;
        let trusted = (
            req["deviceId"].as_str().unwrap_or_default().to_owned(),
            TrustedDevice {
                public_key: pk,
                name: req["deviceName"].as_str().unwrap_or_default().to_owned(),
                added_by: state.device_id.clone(),
            },
        );
        self.sync_with(true, Some(trusted), None).await
    }

    pub async fn devices(&self) -> Result<Value, CommandError> {
        self.signed_in()?;
        Ok(self.api("GET", "/v1/devices", None).await?.1["devices"].clone())
    }

    /// Revokes a device at the service. The caller should rotate the keys
    /// next (the page asks), because the device may still hold the key.
    pub async fn revoke(&self, device: &str) -> Result<(), CommandError> {
        let state = self.signed_in()?;
        self.api("DELETE", &format!("/v1/devices/{device}"), None)
            .await?;
        if device == state.device_id {
            for name in [REFRESH, ACCOUNT_KEY] {
                self.secrets.delete(name).map_err(secret_error)?;
            }
            self.clear_local()?;
            return Ok(());
        }
        let _busy = self.busy.lock().await;
        self.sync_with(false, None, Some(device.to_owned())).await
    }

    /// Replaces the account key in one atomic service operation
    /// (`/v1/keys/rotate`): the vault re-encrypted under the new key, the
    /// new key wrapped to the recovery key (the current one, typed, or a
    /// new one, returned to show) and sealed to every remaining trusted
    /// device, all or nothing. Only devices the vault itself lists as
    /// trusted get the new key: the service cannot add one of its own.
    pub async fn rotate(
        &self,
        current_recovery: Option<&str>,
    ) -> Result<Option<Zeroizing<String>>, CommandError> {
        let _busy = self.busy.lock().await;
        self.sync_locked(true).await?;
        let (rk, new_rk) = match current_recovery {
            Some(t) => (
                crypto::parse_recovery_key(t).map_err(|e| crypto_error(&e))?,
                None,
            ),
            None => {
                let rk = SecretKey::generate();
                let shown = crypto::format_recovery_key(&rk);
                (rk, Some(shown))
            }
        };
        for _ in 0..4 {
            let mut state = self.signed_in()?;
            let old = self.current_key(&state).await?;
            if new_rk.is_none() {
                let (_, r) = self.api("GET", "/v1/recovery", None).await?;
                crypto::unwrap_with_recovery(
                    r["wrap"].as_str().unwrap_or_default(),
                    &rk,
                    &state.account_id,
                )
                .map_err(|_| {
                    CommandError::new(
                        ErrorKind::InvalidInput,
                        "this is not the account's recovery key",
                    )
                })?;
            }
            let (rev, mut doc) = self
                .remote_doc(&state, &old)
                .await?
                .unwrap_or((0, Doc::empty()));
            let ak = SecretKey::generate();
            let (_, devices) = self.api("GET", "/v1/devices", None).await?;
            let mut wraps = vec![json!({
                "deviceId": state.device_id,
                "wrap": crypto::seal_for_device(&ak, &state.account_id, &self.device_key()?.public_base64()).map_err(|e| crypto_error(&e))?,
            })];
            let enrolled: Vec<(String, String)> = devices["devices"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d["state"] == "enrolled")
                .map(|d| {
                    (
                        d["id"].as_str().unwrap_or_default().to_owned(),
                        d["publicKey"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect();
            doc.trusted_devices.retain(|id, t| {
                id == &state.device_id
                    || enrolled
                        .iter()
                        .any(|(eid, pk)| eid == id && *pk == t.public_key)
            });
            for (id, t) in &doc.trusted_devices {
                if id != &state.device_id {
                    wraps.push(json!({
                        "deviceId": id,
                        "wrap": crypto::seal_for_device(&ak, &state.account_id, &t.public_key).map_err(|e| crypto_error(&e))?,
                    }));
                }
            }
            doc.revision = rev + 1;
            doc.updated_at = now_ms();
            doc.updated_by = state.device_id.clone();
            doc.format = vault::format_for(&doc.records).into();
            let envelope = crypto::encrypt_vault(
                &ak,
                &state.account_id,
                &serde_json::to_vec(&doc).expect("serializes"),
            );
            let (status, _) = self
                .api(
                    "POST",
                    "/v1/keys/rotate",
                    Some(json!({
                        "recoveryWrap": crypto::wrap_with_recovery(&ak, &rk, &state.account_id),
                        "keyProof": crypto::key_proof(&old, &state.account_id),
                        "newKeyProof": crypto::key_proof(&ak, &state.account_id),
                        "expectedRevision": rev,
                        "envelope": envelope,
                        "deviceWraps": wraps,
                    })),
                )
                .await?;
            if status == 409 {
                // Another device wrote meanwhile: merge, then try again.
                self.sync_locked(false).await?;
                continue;
            }
            // Committed at the service. Should this store fail, the next
            // sync recovers the key from this device's new wrap.
            self.store_account_key(&ak)?;
            state.highest_revision = rev + 1;
            state.base_envelope = Some(envelope);
            state.last_sync_ms = Some(now_ms());
            state.last_sync_error = None;
            self.save_local(&state)?;
            return Ok(new_rk);
        }
        Err(CommandError::new(
            ErrorKind::Busy,
            "other devices kept changing the vault; try again",
        ))
    }

    // ------------------------------------------------------------ password

    pub async fn change_password(&self, current: &str, new: &str) -> Result<(), CommandError> {
        self.signed_in()?;
        self.api(
            "POST",
            "/v1/account/password",
            Some(json!({ "currentPassword": current, "newPassword": new })),
        )
        .await
        .map(drop)
    }

    pub async fn request_reset(&self, email: &str) -> Result<(), CommandError> {
        self.http()?
            .call(
                "POST",
                "/v1/password-reset/request",
                None,
                Some(json!({ "email": email })),
            )
            .await
            .map(drop)
            .map_err(|e| http_error(&e))
    }

    pub async fn confirm_reset(
        &self,
        email: &str,
        code: &str,
        new: &str,
    ) -> Result<(), CommandError> {
        self.http()?
            .call(
                "POST",
                "/v1/password-reset/confirm",
                None,
                Some(json!({ "email": email, "code": code, "newPassword": new })),
            )
            .await
            .map(drop)
            .map_err(|e| http_error(&e))?;
        // Every device lost its key copy: this one too.
        self.secrets.delete(ACCOUNT_KEY).map_err(secret_error)?;
        Ok(())
    }

    /// Asks the service to delete the account (ADR-069): it is carried out a
    /// week later, until then the account works as before and
    /// [`cancel_deletion`](Self::cancel_deletion) keeps it. Once sync is set
    /// up only a computer holding the account key may ask, so the key proof
    /// is sent when this one has it. Returns when it is carried out. Local
    /// storage accounts stay either way.
    pub async fn delete(&self, password: &str) -> Result<i64, CommandError> {
        let state = self.signed_in()?;
        let mut body = json!({ "password": password });
        if let Some(ak) = self.account_key()? {
            body["keyProof"] = json!(crypto::key_proof(&ak, &state.account_id));
        }
        let (_, v) = self.api("DELETE", "/v1/account", Some(body)).await?;
        v["deletionDueMs"].as_i64().ok_or_else(|| {
            CommandError::new(
                ErrorKind::Provider,
                "the account service did not say when the account is deleted",
            )
        })
    }

    /// Cancels a deletion asked for on any computer (ADR-069).
    pub async fn cancel_deletion(&self) -> Result<(), CommandError> {
        self.signed_in()?;
        self.api("DELETE", "/v1/account/deletion", None)
            .await
            .map(drop)
    }

    // --------------------------------------------------------------- sync

    pub async fn sync(&self) -> Result<(), CommandError> {
        let _busy = self.busy.lock().await;
        self.sync_locked(false).await
    }

    /// Resolves a conflict copy: `keep_local` puts its value back as the
    /// record; otherwise the copy is dropped.
    pub async fn resolve_conflict(&self, key: &str, keep_local: bool) -> Result<(), CommandError> {
        if !key.starts_with("conflict:") {
            return Err(CommandError::new(ErrorKind::InvalidInput, "not a conflict"));
        }
        let _busy = self.busy.lock().await;
        let state = self.signed_in()?;
        let ak = self
            .account_key()?
            .ok_or_else(|| CommandError::new(ErrorKind::InvalidInput, "this device has no key"))?;
        let Some((rev, mut doc)) = self.remote_doc(&state, &ak).await? else {
            return Ok(());
        };
        let now = now_ms();
        if let Some(copy) = doc.records.remove(key)
            && keep_local
        {
            let of = key
                .trim_start_matches("conflict:")
                .rsplit_once(':')
                .map(|(of, _)| of.to_owned())
                .unwrap_or_default();
            let next = doc.records.get(&of).map_or(0, |r| r.rev) + 1;
            doc.records.insert(
                of,
                Record {
                    rev: next,
                    updated_at: now,
                    device: state.device_id.clone(),
                    ..copy
                },
            );
        }
        if self.write_doc(&state, &ak, rev, doc).await?.is_err() {
            return Err(CommandError::new(
                ErrorKind::Busy,
                "another computer changed the vault meanwhile; sync and choose again",
            ));
        }
        self.sync_locked(false).await
    }

    async fn remote_doc(
        &self,
        state: &LocalState,
        ak: &SecretKey,
    ) -> Result<Option<(i64, Doc)>, CommandError> {
        Ok(self
            .remote_vault(state, ak)
            .await?
            .map(|(rev, doc, _)| (rev, doc)))
    }

    /// The vault as the service has it now: its revision, its document and
    /// the envelope they were read from.
    async fn remote_vault(
        &self,
        state: &LocalState,
        ak: &SecretKey,
    ) -> Result<Option<(i64, Doc, String)>, CommandError> {
        match self.api("GET", "/v1/vault", None).await {
            Ok((_, v)) => {
                let rev = v["revision"].as_i64().unwrap_or(0);
                let env = v["envelope"].as_str().unwrap_or_default();
                let doc = decrypt_doc(ak, &state.account_id, env)?;
                if doc.revision != rev || rev < state.highest_revision {
                    return Err(CommandError::new(
                        ErrorKind::Integrity,
                        "the account service returned an older or altered vault than this device has seen; nothing was changed",
                    ));
                }
                Ok(Some((rev, doc, env.to_owned())))
            }
            Err(e) if e.message.contains("no-vault") || e.message.contains("no vault") => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn write_doc(
        &self,
        state: &LocalState,
        ak: &SecretKey,
        expected: i64,
        mut doc: Doc,
    ) -> Result<Result<String, i64>, CommandError> {
        doc.revision = expected + 1;
        doc.updated_at = now_ms();
        doc.updated_by = state.device_id.clone();
        doc.format = vault::format_for(&doc.records).into();
        let env = crypto::encrypt_vault(
            ak,
            &state.account_id,
            &serde_json::to_vec(&doc).expect("serializes"),
        );
        let (status, r) = self
            .api(
                "PUT",
                "/v1/vault",
                Some(json!({ "expectedRevision": expected, "envelope": env, "keyProof": crypto::key_proof(ak, &state.account_id) })),
            )
            .await?;
        if status == 409 {
            return Ok(Err(r["revision"].as_i64().unwrap_or(expected)));
        }
        Ok(Ok(env))
    }

    async fn sync_locked(&self, add_self: bool) -> Result<(), CommandError> {
        self.sync_with(add_self, None, None).await
    }

    /// One sync: read, merge, apply, write; retried on a concurrent write.
    async fn sync_with(
        &self,
        add_self: bool,
        trust: Option<(String, TrustedDevice)>,
        untrust: Option<String>,
    ) -> Result<(), CommandError> {
        let mut state = self.signed_in()?;
        let sources: Vec<Arc<dyn ItemSource>> = self
            .sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let started = now_ms();
        let all_settings: Vec<Arc<dyn SettingSource>> = self
            .setting_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut notices = Notices::default();
        let result = async {
            // Blobs uploaded during this sync, by content hash: a retry
            // after a concurrent write reuses them.
            let mut uploaded: BTreeMap<String, Blob> = BTreeMap::new();
            for _ in 0..4 {
                notices = Notices::default();
                let ak = self.current_key(&state).await?;
                let remote = self.remote_vault(&state, &ak).await?;
                let (rev, mut doc, merged_envelope) = match remote {
                    Some((rev, doc, env)) => (rev, doc, Some(env)),
                    None => (0, Doc::empty(), None),
                };
                let vault_base = match state.base_envelope.as_deref() {
                    Some(env) => decrypt_doc(&ak, &state.account_id, env)
                        .map(|d| d.records)
                        .unwrap_or_default(),
                    None => BTreeMap::new(),
                };
                let now = now_ms();
                // Before the date, notes, macros, settings and each
                // computer's state sync only once the user turned it on
                // (ADR-060); until then the vault stays as older versions
                // read it.
                let opted = state.sync_more_accepted_ms.is_some()
                    || holds_sync_more(&doc.records)
                    || holds_sync_more(&vault_base);
                let more = opted || now >= self.sync_more_from.load(Ordering::SeqCst);
                // A kind with a later date of its own (Coins, ADR-063) waits
                // for it, unless the user turned on syncing everything.
                let setting_sources: Vec<Arc<dyn SettingSource>> = all_settings
                    .iter()
                    .filter(|s| opted || started >= s.syncs_from_ms())
                    .cloned()
                    .collect();
                let (sources, setting_sources): (&[_], &[_]) = if more {
                    (&sources, &setting_sources)
                } else {
                    (&[], &[])
                };
                let plan = self
                    .local_items(
                        &state,
                        &ak,
                        sources,
                        &doc.records,
                        &mut uploaded,
                        &mut notices,
                    )
                    .await?;
                // Items merge from what this device last agreed on (its own
                // base); everything else from the last vault it synced.
                let mut base: BTreeMap<String, Record> = vault_base
                    .into_iter()
                    .filter(|(k, _)| !vault::is_kind(k, ITEM_KINDS))
                    .collect();
                base.extend(plan.base.clone());
                let mut local = self.local_records(&state, &base, &doc.records)?;
                local.extend(plan.local.clone());
                let read = local_settings(
                    &state,
                    setting_sources,
                    &base,
                    &doc.records,
                    &mut local,
                    &mut notices,
                );
                let local = vault::with_tombstones(local, &base, &state.device_id, now);
                let merged = vault::merge(&base, &local, &doc.records, &state.device_id, now);
                self.apply(&merged.records, &local)?;
                let synced = self
                    .apply_items(
                        &state,
                        sources,
                        &plan,
                        &merged.records,
                        &local,
                        &mut notices,
                    )
                    .await;
                let held = apply_settings(
                    &state.device_id,
                    setting_sources,
                    &read,
                    &merged.records,
                    &local,
                    &mut notices,
                )
                .await;
                let mut must_write = merged.changed || rev == 0;
                doc.records = merged.records;
                if add_self && !doc.trusted_devices.contains_key(&state.device_id) {
                    doc.trusted_devices.insert(
                        state.device_id.clone(),
                        TrustedDevice {
                            public_key: self.device_key()?.public_base64(),
                            name: state.device_name.clone(),
                            added_by: state.device_id.clone(),
                        },
                    );
                    must_write = true;
                }
                if let Some((id, t)) = &trust {
                    doc.trusted_devices.insert(id.clone(), t.clone());
                    must_write = true;
                }
                if let Some(id) = &untrust {
                    must_write |= doc.trusted_devices.remove(id).is_some();
                }
                // A vault encrypted under an older key is re-encrypted.
                let key_changed = merged_envelope
                    .as_deref()
                    .and_then(|env| serde_json::from_str::<crypto::Envelope>(env).ok())
                    .is_some_and(|env| env.kid != ak.id());
                if !must_write && !key_changed {
                    state.highest_revision = state.highest_revision.max(rev);
                    // The base is the vault this pass merged, never one
                    // read again: another device may have written since,
                    // and taking its vault as agreed on would send this
                    // device's older values back over its changes.
                    if let Some(env) = merged_envelope {
                        state.base_envelope = Some(env);
                    }
                    state.items = synced;
                    state.held_settings = held;
                    self.collect_garbage(&state, &ak, &doc).await;
                    return Ok(());
                }
                let written = doc.clone();
                match self.write_doc(&state, &ak, rev, doc).await? {
                    Ok(env) => {
                        state.highest_revision = rev + 1;
                        state.base_envelope = Some(env);
                        state.items = synced;
                        state.held_settings = held;
                        self.collect_garbage(&state, &ak, &written).await;
                        return Ok(());
                    }
                    // Another device wrote meanwhile: merge again.
                    Err(_) => continue,
                }
            }
            Err(CommandError::new(
                ErrorKind::Busy,
                "other devices kept changing the vault; try again",
            ))
        }
        .await;
        state.last_sync_ms = Some(now_ms());
        state.last_sync_error = result.as_ref().err().map(|e| e.message.clone());
        if result.is_ok() {
            state.sync_notice = notices.summary();
        }
        self.save_local(&state)?;
        result
    }

    /// This device's sync items as records, and their merge base. A changed
    /// item's content is uploaded as a new blob unless a blob of the same
    /// content exists in the vault (or was uploaded during this sync); an
    /// item whose upload fails is held: it stays as this device last synced
    /// it, and nothing synced overwrites it, until an upload succeeds.
    async fn local_items(
        &self,
        state: &LocalState,
        ak: &SecretKey,
        sources: &[Arc<dyn ItemSource>],
        remote: &BTreeMap<String, Record>,
        uploaded: &mut BTreeMap<String, Blob>,
        notices: &mut Notices,
    ) -> Result<ItemPlan, CommandError> {
        let mut plan = ItemPlan::default();
        let reusable = items::blobs_by_content(remote.values());
        let mut can_upload = true;
        for source in sources {
            let kind = source.kind();
            let things = match source.export() {
                Ok(t) => t,
                Err(e) => {
                    // Its database cannot be read: nothing of this kind is
                    // synced (and nothing taken for deleted) this time.
                    notices.push(format!("{} could not be read: {e}", kind_name(kind)));
                    plan.unavailable.insert(kind);
                    continue;
                }
            };
            for (key, synced) in state.items.iter().filter(|(k, _)| k.starts_with(kind)) {
                plan.base.insert(
                    key.clone(),
                    item_record(state, remote, key, synced.data.clone()),
                );
            }
            for (id, item) in things {
                let key = format!("{kind}{id}");
                let content_hash = item.content_hash();
                let state_hash = items::state_hash(&item.meta, &content_hash);
                let synced = state.items.get(&key);
                let data = if synced.is_some_and(|s| s.state == state_hash) {
                    synced.map(|s| s.data.clone())
                } else if let Some(blob) = uploaded
                    .get(&content_hash)
                    .or_else(|| reusable.get(&content_hash))
                {
                    Some(item.data(blob))
                } else if !can_upload {
                    plan.held.insert(key.clone());
                    None
                } else {
                    match self.upload_blob(state, ak, &item.content).await? {
                        Ok(blob) => {
                            let data = item.data(&blob);
                            uploaded.insert(content_hash.clone(), blob);
                            Some(data)
                        }
                        Err(failure) => {
                            if failure.stops_uploads() {
                                can_upload = false;
                            }
                            notices.push(failure.message(&item_label(kind, &item.meta)));
                            plan.held.insert(key.clone());
                            None
                        }
                    }
                };
                let data = match data {
                    Some(d) => d,
                    // Held: as it was last synced (if it ever was).
                    None => match synced {
                        Some(s) => s.data.clone(),
                        None => {
                            plan.items.insert(key, (state_hash, item));
                            continue;
                        }
                    },
                };
                plan.local
                    .insert(key.clone(), item_record(state, remote, &key, data));
                plan.items.insert(key, (state_hash, item));
            }
        }
        Ok(plan)
    }

    /// Writes the sync items the merge took from other devices, and returns
    /// what this device now agrees with the vault on. An item whose content
    /// cannot be fetched or written stays as it was and is tried again next
    /// time (its merge base does not move).
    async fn apply_items(
        &self,
        state: &LocalState,
        sources: &[Arc<dyn ItemSource>],
        plan: &ItemPlan,
        merged: &BTreeMap<String, Record>,
        local: &BTreeMap<String, Record>,
        notices: &mut Notices,
    ) -> BTreeMap<String, SyncedItem> {
        let mut synced = state.items.clone();
        let source_of = |key: &str| {
            sources
                .iter()
                .find(|s| key.starts_with(s.kind()) && !plan.unavailable.contains(s.kind()))
        };
        // An item the vault no longer has at all (not even a tombstone) is
        // new again here: it is uploaded next time instead of removed.
        synced.retain(|k, _| source_of(k).is_none() || merged.contains_key(k));
        for (key, rec) in merged {
            let Some(source) = source_of(key) else {
                continue;
            };
            if plan.held.contains(key) {
                continue;
            }
            let id = &key[source.kind().len()..];
            let mine = plan.items.get(key);
            if local.get(key).is_some_and(|l| l.same(rec)) {
                // Nothing to write: unchanged, or this device's own change.
                match (rec.deleted, mine) {
                    (false, Some((state_hash, _))) => {
                        synced.insert(
                            key.clone(),
                            SyncedItem {
                                state: state_hash.clone(),
                                data: rec.data.clone(),
                            },
                        );
                    }
                    _ => {
                        synced.remove(key);
                    }
                }
                continue;
            }
            if rec.deleted {
                match source.remove(id) {
                    Ok(()) => {
                        synced.remove(key);
                    }
                    Err(e) => notices.push(format!(
                        "{} could not be removed here: {e}",
                        item_label(
                            source.kind(),
                            &items::meta_of(
                                &local.get(key).map_or(Value::Null, |l| l.data.clone())
                            )
                        )
                    )),
                }
                continue;
            }
            let meta = items::meta_of(&rec.data);
            let label = item_label(source.kind(), &meta);
            let Some(blob) = Blob::of(&rec.data) else {
                notices.push(format!("{label} is malformed in the vault"));
                continue;
            };
            let content = match mine {
                // Only its metadata changed (a note moved): no download.
                Some((_, item)) if item.content_hash() == blob.sha256 => Ok(item.content.clone()),
                _ => self.download_blob(state, &blob).await,
            };
            let content = match content {
                Ok(c) => c,
                Err(e) => {
                    notices.push(format!("{label} could not be downloaded: {e}"));
                    continue;
                }
            };
            match source.apply(id, &meta, &content) {
                Ok(stored) => {
                    synced.insert(
                        key.clone(),
                        SyncedItem {
                            state: items::state_hash(&meta, &crypto::sha256_hex(&stored)),
                            data: rec.data.clone(),
                        },
                    );
                }
                Err(e) => notices.push(format!("{label} could not be saved here: {e}")),
            }
        }
        synced
    }

    /// Encrypts `content` under a new random key and stores its chunks.
    async fn upload_blob(
        &self,
        state: &LocalState,
        ak: &SecretKey,
        content: &[u8],
    ) -> Result<Result<Blob, ItemFailure>, CommandError> {
        let key = SecretKey::generate();
        let parts = items::chunks(content);
        let proof = crypto::key_proof(ak, &state.account_id);
        let mut ids = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            let id = crypto::random_id();
            let envelope = crypto::encrypt_item(&key, &state.account_id, &id, i, parts.len(), part);
            let r = self
                .api_http(
                    "PUT",
                    &format!("/v1/items/{id}"),
                    Some(json!({ "envelope": envelope, "keyProof": proof })),
                )
                .await?;
            match r {
                Ok((201, _)) => ids.push(id),
                Ok((status, _)) => {
                    return Ok(Err(ItemFailure::Refused(format!(
                        "the account service answered HTTP {status}"
                    ))));
                }
                Err(e) => return Ok(Err(ItemFailure::from_http(&e))),
            }
        }
        Ok(Ok(Blob {
            key: key.to_base64().to_string(),
            sha256: crypto::sha256_hex(content),
            size: content.len() as u64,
            chunks: ids,
        }))
    }

    /// Fetches and decrypts a blob; checks its size and SHA-256.
    async fn download_blob(&self, state: &LocalState, blob: &Blob) -> Result<Vec<u8>, String> {
        let key = SecretKey::from_base64(&blob.key).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(usize::try_from(blob.size).unwrap_or(0));
        let count = blob.chunks.len();
        for (i, id) in blob.chunks.iter().enumerate() {
            let r = self
                .api_http("GET", &format!("/v1/items/{id}"), None)
                .await
                .map_err(|e| e.message)?;
            let (_, v) = r.map_err(|e| ItemFailure::from_http(&e).message("it"))?;
            let plain = crypto::decrypt_item(
                &key,
                &state.account_id,
                id,
                i,
                count,
                v["envelope"].as_str().unwrap_or_default(),
            )
            .map_err(|e| e.to_string())?;
            out.extend_from_slice(&plain);
        }
        if out.len() as u64 != blob.size || crypto::sha256_hex(&out) != blob.sha256 {
            return Err("its content does not match what the vault records".into());
        }
        Ok(out)
    }

    /// Deletes the chunks no record of `doc` refers to, once they are old
    /// enough by the service's clock that no other device can be about to
    /// refer to them ([`items::ORPHAN_AGE_MS`]). Best effort: a failure
    /// leaves them for the next sync.
    async fn collect_garbage(&self, state: &LocalState, ak: &SecretKey, doc: &Doc) {
        let Ok(Ok((_, list))) = self.api_http("GET", "/v1/items", None).await else {
            return;
        };
        let used = items::referenced_chunks(doc.records.values());
        let now = list["nowMs"].as_i64().unwrap_or(i64::MIN);
        let proof = crypto::key_proof(ak, &state.account_id);
        for item in list["items"].as_array().into_iter().flatten() {
            let (Some(id), Some(created)) = (item["id"].as_str(), item["createdMs"].as_i64())
            else {
                continue;
            };
            if used.contains(id) || created > now.saturating_sub(items::ORPHAN_AGE_MS) {
                continue;
            }
            let _ = self
                .api_http(
                    "DELETE",
                    &format!("/v1/items/{id}"),
                    Some(json!({ "keyProof": proof })),
                )
                .await;
        }
    }

    /// The account key, renewed from this device's wrap if the vault was
    /// re-encrypted by a rotation on another device.
    async fn current_key(&self, state: &LocalState) -> Result<SecretKey, CommandError> {
        let ak = self.account_key()?.ok_or_else(|| {
            CommandError::new(ErrorKind::InvalidInput, "this device has no key yet: unlock it with the recovery key or approve it from another device")
        })?;
        match self.remote_kid().await {
            Some(kid) if kid != ak.id() => {
                let (_, w) = self.api("GET", "/v1/devices/current/wrap", None).await?;
                let fresh = crypto::open_for_device(
                    &self.device_key()?,
                    &state.account_id,
                    w["wrap"].as_str().unwrap_or_default(),
                )
                .map_err(|e| crypto_error(&e))?;
                if fresh.id() == kid {
                    self.store_account_key(&fresh)?;
                    return Ok(fresh);
                }
                Ok(ak)
            }
            _ => Ok(ak),
        }
    }

    async fn remote_kid(&self) -> Option<String> {
        let (_, v) = self.api("GET", "/v1/vault", None).await.ok()?;
        let env: crypto::Envelope = serde_json::from_str(v["envelope"].as_str()?).ok()?;
        Some(env.kid)
    }

    /// This device's records: storage accounts with their credentials, and
    /// backup jobs. An account without local credentials takes them from
    /// the remote record (it was applied but its key could not be stored).
    fn local_records(
        &self,
        state: &LocalState,
        base: &BTreeMap<String, Record>,
        remote: &BTreeMap<String, Record>,
    ) -> Result<BTreeMap<String, Record>, CommandError> {
        let mut out = BTreeMap::new();
        let stamp = |key: &str, data: Value| {
            let rev = remote.get(key).map_or(0, |r| r.rev);
            (
                key.to_owned(),
                Record {
                    rev,
                    updated_at: now_ms(),
                    device: state.device_id.clone(),
                    deleted: false,
                    data,
                },
            )
        };
        // Once turned on, the record stays (it is never removed).
        let accepted = remote
            .get(SYNC_MORE_KEY)
            .or_else(|| base.get(SYNC_MORE_KEY))
            .filter(|r| !r.deleted)
            .cloned();
        if let Some(r) = accepted {
            out.insert(SYNC_MORE_KEY.to_owned(), r);
        } else if let Some(at) = state.sync_more_accepted_ms {
            let (k, r) = stamp(
                SYNC_MORE_KEY,
                json!({ "acceptedAt": at, "deviceName": state.device_name }),
            );
            out.insert(k, r);
        }
        for (config, creds) in self.accounts.export_for_sync()? {
            let key = format!("storage-account:{}", config.id);
            let creds = match creds {
                Some(c) => Some(
                    json!({ "accessKeyId": c.access_key_id, "secretAccessKey": c.secret_access_key.expose() }),
                ),
                None => remote
                    .get(&key)
                    .and_then(|r| r.data.get("credentials").cloned())
                    .filter(|c| !c.is_null()),
            };
            let (k, r) = stamp(
                &key,
                json!({ "config": config_json(&config), "credentials": creds }),
            );
            out.insert(k, r);
        }
        if let Some(b) = self.backups.get() {
            let (folder_jobs, jobs): (Vec<_>, Vec<_>) =
                b.jobs()?.into_iter().partition(|j| j.folders.is_some());
            // A backup of folders names this computer's paths: never synced
            // (ADR-065).
            for job in jobs {
                let (k, r) = stamp(
                    &format!("backup-job:{}", job.id),
                    serde_json::to_value(&job).expect("serializes"),
                );
                out.insert(k, r);
            }
            // A job this computer cannot hold yet (an account it needs is
            // not here) is no opinion, not a deletion: it stays as last
            // synced, and the vault's version is taken once it can be.
            let here: Vec<String> = self
                .accounts
                .list()
                .accounts
                .into_iter()
                .map(|a| a.id)
                .collect();
            for (key, r) in base.range("backup-job:".to_owned()..) {
                if !key.starts_with("backup-job:") {
                    break;
                }
                let needs = |side: &str| r.data[side]["account"].as_str().map(str::to_owned);
                let missing = [needs("source"), needs("destination")]
                    .iter()
                    .any(|a| a.as_ref().is_none_or(|a| !here.contains(a)));
                // A synced job whose id a backup of folders here has is no
                // opinion either (ADR-065).
                let shadowed = folder_jobs
                    .iter()
                    .any(|j| key.strip_prefix("backup-job:") == Some(j.id.as_str()));
                if !r.deleted && (missing || shadowed) && !out.contains_key(key) {
                    out.insert(key.clone(), r.clone());
                }
            }
        }
        Ok(out)
    }

    /// Applies records that differ from this device's state.
    fn apply(
        &self,
        merged: &BTreeMap<String, Record>,
        local: &BTreeMap<String, Record>,
    ) -> Result<(), CommandError> {
        // Storage accounts first: a backup job is taken only once both its
        // accounts are here (keys sort "backup-job:" before them).
        let (accounts, rest): (Vec<_>, Vec<_>) = merged
            .iter()
            .partition(|(k, _)| k.starts_with("storage-account:"));
        // A job kept as last synced because it could not be held here
        // (see `local_records`) is tried until it is.
        let jobs = match self.backups.get() {
            Some(b) => b.jobs()?,
            None => Vec::new(),
        };
        let jobs_here: Vec<String> = jobs.iter().map(|j| j.id.clone()).collect();
        // A backup of folders here is never replaced or removed by a synced
        // job that has its id (ADR-065).
        let folder_jobs: Vec<String> = jobs
            .iter()
            .filter(|j| j.folders.is_some())
            .map(|j| j.id.clone())
            .collect();
        let held_job = |key: &str| {
            key.strip_prefix("backup-job:")
                .is_some_and(|id| !jobs_here.iter().any(|j| j == id))
        };
        for (key, rec) in accounts.into_iter().chain(rest) {
            if key.starts_with("conflict:")
                || (local.get(key).is_some_and(|l| l.same(rec)) && !(held_job(key) && !rec.deleted))
            {
                continue;
            }
            if let Some(id) = key.strip_prefix("storage-account:") {
                if rec.deleted {
                    if local.get(key).is_some_and(|l| !l.deleted) {
                        self.accounts.remove(id)?;
                        // Its folder sync is turned off here too (ADR-043).
                        crate::folder_sync::account_removed(id);
                    }
                    continue;
                }
                let config = config_from(&rec.data["config"]).ok_or_else(|| {
                    CommandError::new(ErrorKind::Integrity, "a synced account is malformed")
                })?;
                let creds = rec.data["credentials"].as_object().map(|c| Credentials {
                    access_key_id: c
                        .get("accessKeyId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    secret_access_key: Secret::new(
                        c.get("secretAccessKey")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                });
                self.accounts.import_synced(config, creds.as_ref())?;
            } else if let (Some(id), Some(b)) =
                (key.strip_prefix("backup-job:"), self.backups.get())
            {
                if folder_jobs.iter().any(|j| j == id) {
                    continue;
                }
                if rec.deleted {
                    if local.get(key).is_some_and(|l| !l.deleted) {
                        b.remove(id)?;
                    }
                    continue;
                }
                if let Ok(job) =
                    serde_json::from_value::<crate::backup::model::JobConfig>(rec.data.clone())
                {
                    // Only once both accounts exist here (synced first).
                    let ids: Vec<String> = self
                        .accounts
                        .list()
                        .accounts
                        .into_iter()
                        .map(|a| a.id)
                        .collect();
                    if ids.contains(&job.source.account) && ids.contains(&job.destination.account) {
                        b.save(&job)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// What reading this device's settings found, for applying them.
#[derive(Default)]
struct SettingsRead {
    /// Kinds whose source could not be read: their records stay as the
    /// vault has them and are not applied.
    skipped: BTreeSet<&'static str>,
    /// Held settings (ADR-058) still unchanged here, with their value.
    held: BTreeMap<String, Value>,
}

/// Adds this device's settings to `local` (ADR-058). A setting it never
/// set, or one it is holding, stands as in `base` (no opinion); a source
/// that cannot be read leaves all its records so.
fn local_settings(
    state: &LocalState,
    sources: &[Arc<dyn SettingSource>],
    base: &BTreeMap<String, Record>,
    remote: &BTreeMap<String, Record>,
    local: &mut BTreeMap<String, Record>,
    notices: &mut Notices,
) -> SettingsRead {
    let mut read = SettingsRead::default();
    for src in sources {
        let kind = src.kind();
        let base_of_kind = || base.iter().filter(move |(k, _)| k.starts_with(kind));
        let exported = match src.export() {
            Ok(m) => m,
            Err(e) => {
                notices.push(format!("Some settings could not be read: {e}"));
                for (k, b) in base_of_kind() {
                    local.insert(k.clone(), b.clone());
                }
                read.skipped.insert(kind);
                continue;
            }
        };
        if src.per_device() {
            // Its own records as exported (a missing one is deleted), the
            // others' as they are.
            let own = format!("{kind}{}/", state.device_id);
            for (k, b) in base_of_kind() {
                if !k.starts_with(&own) {
                    local.insert(k.clone(), b.clone());
                }
            }
            for (id, mut data) in exported {
                if let Some(m) = data.as_object_mut() {
                    m.insert("device".into(), state.device_id.clone().into());
                    m.insert("deviceName".into(), state.device_name.clone().into());
                }
                let key = format!("{own}{id}");
                let rec = item_record(state, remote, &key, data);
                local.insert(key, rec);
            }
            continue;
        }
        let mut mine: BTreeMap<String, Record> = exported
            .into_iter()
            .map(|(id, data)| {
                let key = format!("{kind}{id}");
                let rec = item_record(state, remote, &key, data);
                (key, rec)
            })
            .collect();
        for (key, value) in state.held_settings.range(kind.to_owned()..) {
            if !key.starts_with(kind) {
                break;
            }
            let unchanged = match mine.get(key) {
                Some(r) => r.data == *value,
                None => value.is_null(),
            };
            if unchanged {
                read.held.insert(key.clone(), value.clone());
                match base.get(key) {
                    Some(b) => mine.insert(key.clone(), b.clone()),
                    None => mine.remove(key),
                };
            }
        }
        if !src.deletes() {
            for (k, b) in base_of_kind() {
                mine.entry(k.clone()).or_insert_with(|| b.clone());
            }
        }
        local.extend(mine);
    }
    read
}

/// Applies the merged settings that differ from this device's, source by
/// source, off the async runtime (a feature switch starts or stops a
/// feature). Returns the settings held from now on.
async fn apply_settings(
    device: &str,
    sources: &[Arc<dyn SettingSource>],
    read: &SettingsRead,
    merged: &BTreeMap<String, Record>,
    local: &BTreeMap<String, Record>,
    notices: &mut Notices,
) -> BTreeMap<String, Value> {
    struct Op {
        src: Arc<dyn SettingSource>,
        key: String,
        id: String,
        rec: Record,
        mine: Option<Record>,
    }
    let mut ops = Vec::new();
    let mut observed: Vec<(Arc<dyn SettingSource>, BTreeMap<String, Value>)> = Vec::new();
    for src in sources {
        let kind = src.kind();
        if read.skipped.contains(kind) {
            continue;
        }
        if src.per_device() {
            let own = format!("{kind}{device}/");
            let others = merged
                .range(kind.to_owned()..)
                .take_while(|(k, _)| k.starts_with(kind))
                .filter(|(k, r)| !k.starts_with(&own) && !r.deleted)
                .map(|(k, r)| (k.clone(), r.data.clone()))
                .collect();
            observed.push((Arc::clone(src), others));
            continue;
        }
        for (key, rec) in merged.range(kind.to_owned()..) {
            if !key.starts_with(kind) {
                break;
            }
            let mine = local.get(key);
            // A held setting is tried again at every sync: what kept it
            // from being taken (a note not fetched yet) may be gone.
            let unchanged = mine.is_some_and(|l| l.same(rec))
                || (rec.deleted && mine.is_none_or(|l| l.deleted));
            if unchanged && !read.held.contains_key(key) {
                continue;
            }
            ops.push(Op {
                src: Arc::clone(src),
                key: key.clone(),
                id: key[kind.len()..].to_owned(),
                rec: rec.clone(),
                mine: mine.cloned(),
            });
        }
    }
    let mut held = read.held.clone();
    if ops.is_empty() && observed.is_empty() {
        return held;
    }
    let (outcomes, observations) = tauri::async_runtime::spawn_blocking(move || {
        let outcomes = ops
            .into_iter()
            .map(|op| {
                let result = if op.rec.deleted {
                    let data = op.mine.as_ref().map_or(Value::Null, |m| m.data.clone());
                    op.src.remove(&op.id, &data)
                } else {
                    op.src.apply(&op.id, &op.rec.data)
                };
                (op.key, op.rec, op.mine, result)
            })
            .collect::<Vec<_>>();
        // After the settings, so a backup job or an account they need is
        // there.
        let observations = observed
            .into_iter()
            .filter_map(|(src, others)| src.observe(&others).err())
            .collect::<Vec<_>>();
        (outcomes, observations)
    })
    .await
    .unwrap_or_default();
    for e in observations {
        notices.push(format!(
            "What your other computers did could not be shown here: {e}"
        ));
    }
    for (key, rec, mine, result) in outcomes {
        match result {
            Ok(()) => {
                held.remove(&key);
            }
            Err(e) => {
                let data = if rec.deleted { &Value::Null } else { &rec.data };
                let what = settings::label(&key, data).unwrap_or_else(|| key.clone());
                notices.push(format!("{what} could not be taken here: {e}"));
                held.entry(key).or_insert_with(|| match mine {
                    Some(m) if !m.deleted => m.data,
                    _ => Value::Null,
                });
            }
        }
    }
    held
}

fn decrypt_doc(ak: &SecretKey, account: &str, env: &str) -> Result<Doc, CommandError> {
    let plain = crypto::decrypt_vault(ak, account, env).map_err(|e| crypto_error(&e))?;
    let doc: Doc = serde_json::from_slice(&plain).map_err(|e| {
        CommandError::new(ErrorKind::Integrity, format!("the vault is malformed: {e}"))
    })?;
    doc.check()
        .map_err(|e| CommandError::new(ErrorKind::Integrity, e))?;
    Ok(doc)
}

fn config_json(c: &AccountConfig) -> Value {
    json!({
        "id": c.id,
        "label": c.label,
        "provider": c.provider,
        "region": c.region,
        "endpoint": c.endpoint,
        "pathStyle": c.path_style,
        "buckets": c.buckets,
        "maxConcurrentTransfers": c.max_concurrent_transfers,
    })
}

fn config_from(v: &Value) -> Option<AccountConfig> {
    Some(AccountConfig {
        id: v["id"].as_str()?.to_owned(),
        label: v["label"].as_str()?.to_owned(),
        provider: v["provider"].as_str()?.to_owned(),
        region: v["region"].as_str()?.to_owned(),
        endpoint: v["endpoint"].as_str().map(str::to_owned),
        path_style: v["pathStyle"].as_bool(),
        buckets: v["buckets"]
            .as_array()?
            .iter()
            .filter_map(|b| b.as_str().map(str::to_owned))
            .collect(),
        max_concurrent_transfers: u8::try_from(v["maxConcurrentTransfers"].as_u64()?).ok()?,
    })
}

/// A record in words, without any secret.
/// Whether `records` say the account's user turned on syncing everything.
fn holds_sync_more(records: &BTreeMap<String, Record>) -> bool {
    records.get(SYNC_MORE_KEY).is_some_and(|r| !r.deleted)
}

fn describe(key: &str, data: &Value) -> String {
    if key == SYNC_MORE_KEY {
        "Syncing notes, macros and settings".to_owned()
    } else if key.starts_with("storage-account:") {
        format!(
            "Storage account \"{}\"",
            data["config"]["label"].as_str().unwrap_or("?")
        )
    } else if key.starts_with("backup-job:") {
        format!("Backup job \"{}\"", data["name"].as_str().unwrap_or("?"))
    } else if let Some(kind) = ITEM_KINDS.iter().find(|k| key.starts_with(**k)) {
        item_label(kind, data)
    } else if let Some(label) = settings::label(key, data) {
        label
    } else {
        key.to_owned()
    }
}

/// A sync item kind in words.
fn kind_name(kind: &str) -> &'static str {
    match kind {
        "note:" => "The notes",
        "macro:" => "The macros",
        _ => "Some synced items",
    }
}

/// One sync item in words, from its metadata.
fn item_label(kind: &str, meta: &Value) -> String {
    match kind {
        "note:" => format!("Note \"{}\"", meta["title"].as_str().unwrap_or("?")),
        "macro:" => format!("Macro \"{}\"", meta["name"].as_str().unwrap_or("?")),
        _ => "A synced item".to_owned(),
    }
}

/// A record for sync item `key` with `data`, numbered after the vault's.
fn item_record(
    state: &LocalState,
    remote: &BTreeMap<String, Record>,
    key: &str,
    data: Value,
) -> Record {
    Record {
        rev: remote.get(key).map_or(0, |r| r.rev),
        updated_at: now_ms(),
        device: state.device_id.clone(),
        deleted: false,
        data,
    }
}

/// This device's sync items for one merge.
#[derive(Default)]
struct ItemPlan {
    /// The merge base: what this device last agreed on, per item.
    base: BTreeMap<String, Record>,
    /// This device's records (a held item as it was last synced).
    local: BTreeMap<String, Record>,
    /// Every item this device has: its state hash and the item.
    items: BTreeMap<String, (String, LocalItem)>,
    /// Items whose change could not be uploaded: nothing overwrites them.
    held: BTreeSet<String>,
    /// Kinds whose database could not be read: left alone entirely.
    unavailable: BTreeSet<&'static str>,
}

/// Why a blob could not be stored.
#[derive(Debug)]
enum ItemFailure {
    /// The service has no `/v1/items` (an older service).
    Unsupported,
    /// The account's items are at the quota.
    Quota(String),
    /// Anything else (network, a refusal).
    Refused(String),
}

impl ItemFailure {
    fn from_http(e: &HttpError) -> Self {
        match (e.status, e.code.as_str()) {
            // Not a route of the service (no error code of its own).
            (404 | 405, "error") => Self::Unsupported,
            (507, _) => Self::Quota(e.message.clone()),
            _ => Self::Refused(e.to_string()),
        }
    }

    /// Whether further uploads in this sync would fail the same way.
    fn stops_uploads(&self) -> bool {
        matches!(self, Self::Unsupported | Self::Quota(_))
    }

    fn message(&self, what: &str) -> String {
        match self {
            Self::Unsupported => format!(
                "{what} stays on this computer: the account service does not keep notes and macros yet"
            ),
            Self::Quota(m) => format!("{what} stays on this computer: {m}"),
            Self::Refused(m) => format!("{what} could not be uploaded: {m}"),
        }
    }
}

/// What a sync could not do for single items, in words.
#[derive(Default)]
struct Notices(Vec<String>);

impl Notices {
    fn push(&mut self, m: String) {
        if !self.0.contains(&m) {
            self.0.push(m);
        }
    }

    /// The first few, and how many more.
    fn summary(&self) -> Option<String> {
        const SHOWN: usize = 3;
        match self.0.len() {
            0 => None,
            n if n <= SHOWN => Some(self.0.join("; ")),
            n => Some(format!(
                "{}; and {} more",
                self.0[..SHOWN].join("; "),
                n - SHOWN
            )),
        }
    }
}

// --------------------------------------------------------------- commands

type S<'a> = State<'a, Arc<AccountService>>;

#[tauri::command]
pub async fn account_status(svc: S<'_>) -> Result<AccountStatus, CommandError> {
    Ok(svc.status().await)
}

#[tauri::command]
pub async fn account_register(
    svc: S<'_>,
    email: String,
    password: String,
) -> Result<(), CommandError> {
    svc.register(&email, &password).await
}

#[tauri::command]
pub async fn account_verify(
    svc: S<'_>,
    email: String,
    code: String,
    password: String,
) -> Result<(), CommandError> {
    svc.verify(&email, &code, &password).await
}

#[tauri::command]
pub async fn account_sign_in(
    svc: S<'_>,
    email: String,
    password: String,
    device_name: String,
) -> Result<String, CommandError> {
    svc.sign_in(&email, &password, &device_name).await
}

#[tauri::command]
pub async fn account_sign_out(svc: S<'_>) -> Result<(), CommandError> {
    svc.sign_out().await
}

/// Returns the recovery key, once, to show.
#[tauri::command]
pub async fn account_set_up_sync(svc: S<'_>) -> Result<String, CommandError> {
    svc.set_up_sync().await.map(|k| k.to_string())
}

#[tauri::command]
pub async fn account_check_recovery_key(svc: S<'_>, key: String) -> Result<bool, CommandError> {
    svc.check_recovery_key(&key).await
}

#[tauri::command]
pub async fn account_unlock(svc: S<'_>, key: String) -> Result<(), CommandError> {
    svc.unlock(&key).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    id: String,
    fingerprint: String,
}

#[tauri::command]
pub async fn account_request_approval(svc: S<'_>) -> Result<ApprovalRequest, CommandError> {
    let (id, fingerprint) = svc.request_approval().await?;
    Ok(ApprovalRequest { id, fingerprint })
}

#[tauri::command]
pub async fn account_approval_status(svc: S<'_>, id: String) -> Result<String, CommandError> {
    svc.approval_status(&id).await
}

#[tauri::command]
pub async fn account_enrollments(svc: S<'_>) -> Result<Vec<Value>, CommandError> {
    svc.enrollments().await
}

#[tauri::command]
pub async fn account_answer_enrollment(
    svc: S<'_>,
    id: String,
    approve: bool,
) -> Result<(), CommandError> {
    svc.answer_enrollment(&id, approve).await
}

#[tauri::command]
pub async fn account_devices(svc: S<'_>) -> Result<Value, CommandError> {
    svc.devices().await
}

#[tauri::command]
pub async fn account_revoke_device(svc: S<'_>, id: String) -> Result<(), CommandError> {
    svc.revoke(&id).await
}

/// Returns a new recovery key when none was typed.
#[tauri::command]
pub async fn account_rotate_keys(
    svc: S<'_>,
    recovery_key: Option<String>,
) -> Result<Option<String>, CommandError> {
    svc.rotate(recovery_key.as_deref())
        .await
        .map(|k| k.map(|k| k.to_string()))
}

#[tauri::command]
pub async fn account_sync(svc: S<'_>) -> Result<(), CommandError> {
    svc.sync().await
}

#[tauri::command]
pub async fn account_accept_sync_more(svc: S<'_>) -> Result<(), CommandError> {
    svc.accept_sync_more().await
}

#[tauri::command]
pub async fn account_resolve_conflict(
    svc: S<'_>,
    key: String,
    keep_local: bool,
) -> Result<(), CommandError> {
    svc.resolve_conflict(&key, keep_local).await
}

#[tauri::command]
pub async fn account_change_password(
    svc: S<'_>,
    current: String,
    new: String,
) -> Result<(), CommandError> {
    svc.change_password(&current, &new).await
}

#[derive(Deserialize)]
#[serde(
    tag = "stage",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ResetStep {
    Request {
        email: String,
    },
    Confirm {
        email: String,
        code: String,
        new_password: String,
    },
}

#[tauri::command]
pub async fn account_reset_password(svc: S<'_>, step: ResetStep) -> Result<(), CommandError> {
    match step {
        ResetStep::Request { email } => svc.request_reset(&email).await,
        ResetStep::Confirm {
            email,
            code,
            new_password,
        } => svc.confirm_reset(&email, &code, &new_password).await,
    }
}

/// Returns when the deletion is carried out (ADR-069).
#[tauri::command]
pub async fn account_delete(svc: S<'_>, password: String) -> Result<i64, CommandError> {
    svc.delete(&password).await
}

#[tauri::command]
pub async fn account_cancel_deletion(svc: S<'_>) -> Result<(), CommandError> {
    svc.cancel_deletion().await
}

#[cfg(test)]
mod tests;

/// Changes the account server: the user's own (`address`, and its
/// `fingerprint` unless its certificate is one the system trusts), or
/// without an address sotyware's service.
#[tauri::command]
pub async fn account_use_server(
    svc: S<'_>,
    address: Option<String>,
    fingerprint: Option<String>,
) -> Result<(), CommandError> {
    let invalid = |e: String| CommandError::new(ErrorKind::InvalidInput, e);
    let own = address
        .map(|address| {
            let fingerprint = fingerprint
                .filter(|f| !f.trim().is_empty())
                .map(|f| client::parse_fingerprint(&f))
                .transpose()?;
            let url = client::own_server_url(&address, fingerprint.is_some())?;
            Ok(OwnServer { url, fingerprint })
        })
        .transpose()
        .map_err(invalid)?;
    svc.use_server(own).await
}

#[tauri::command]
pub async fn account_server_info(
    svc: S<'_>,
    updates: State<'_, Arc<Updates>>,
) -> Result<Option<ServerInfo>, CommandError> {
    svc.server_info(&updates).await
}

/// Updates the server to sotyware's latest release; returns the version
/// that then runs.
#[tauri::command]
pub async fn account_update_server(
    svc: S<'_>,
    updates: State<'_, Arc<Updates>>,
) -> Result<String, CommandError> {
    svc.update_server(&updates).await
}
