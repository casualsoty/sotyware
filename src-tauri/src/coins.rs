//! Coins (ADR-063, named gold until ADR-071): a currency collected by
//! clicking the coins that appear on the dashboard now and then. Coins can
//! only be collected, not spent.
//!
//! Where it is kept:
//!
//! - Signed out of the sotyware account, Coins are this computer's
//!   (*unsynced*).
//! - Signed in, a coin goes into this computer's *wallet* in that account:
//!   a random id and the Coins this computer collected for it. At the next
//!   sync the unsynced Coins move into the wallet too, so Coins collected
//!   before signing in joins the account once.
//! - Each wallet is a per-device vault record (`gold:<device>/<wallet id>`,
//!   [`crate::account::settings::CoinWallets`]); the other computers'
//!   wallets are recorded here after every sync. The account's Coins are the
//!   sum of its wallets, each at the highest amount ever seen for it. A
//!   wallet only grows, so two computers collecting at the same time never
//!   lose a coin, and a computer signing in again (a new device id, the
//!   same wallet) is not counted twice.
//!
//! Which coin may be collected is decided here, not by the page: the page
//! asks for the next coin and gets its id and when it appears (between
//! [`RESPAWN_MIN`] and [`RESPAWN_MAX`] from now, at random); a click
//! collects that coin once, and only once it has appeared. One coin at a
//! time, and none while the `gold-coins` feature is off (its id, like the
//! database file `gold.sqlite3` and the vault records `gold:`, keeps the
//! old name: they are stored and synced with older versions, ADR-071).
//!
//! Coins sync for every account from [`SYNC_FROM_MS`], 30 days after the
//! privacy notice announced it, and before that only for an account whose
//! user turned on syncing everything (ADR-060, ADR-063); until then the
//! account's sync leaves it out and it is kept here, signed in or not.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use tauri::State;

use crate::cloud::dashboard::{CommandError, ErrorKind};
use crate::features::StoreError;

/// From when Coins sync with every sotyware account: 2027-01-09 00:00 UTC,
/// 30 days after the privacy notice announced it on 2026-12-10, as the
/// notice promises for every change (ADR-063). Before it, only with
/// accounts whose user turned on syncing everything (ADR-060).
pub const SYNC_FROM_MS: i64 = 1_799_452_800_000;

/// What one coin is worth.
pub const COIN_VALUE: u64 = 10;
/// The shortest and the longest wait for the next coin.
pub const RESPAWN_MIN: Duration = Duration::from_secs(1);
pub const RESPAWN_MAX: Duration = Duration::from_secs(60);
/// The most Coins any amount holds: far beyond what clicking reaches, and
/// exact in the page's numbers (below 2^53). Amounts saturate there.
pub const MAX_COINS: u64 = 1_000_000_000_000_000;
/// How much earlier than due a click is still taken (timer jitter).
const EARLY: Duration = Duration::from_millis(100);

/// This computer's wallet in one account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallet {
    pub id: String,
    pub collected: u64,
}

/// What this computer knows of the Coins, for one account or none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// Collected while signed out, in no account yet.
    pub unsynced: u64,
    /// This computer's wallet in the account, once it collected for it.
    pub wallet: Option<Wallet>,
    /// The account's other wallets as last seen, by id.
    pub observed: BTreeMap<String, u64>,
}

/// Where Coins are kept on this computer (`storage::coins`).
pub trait CoinStore: Send {
    /// The unsynced Coins, and with an account its wallets.
    fn holdings(&mut self, account: Option<&str>) -> Result<Holdings, StoreError>;
    /// Adds `amount` to the unsynced Coins, or to the account's wallet
    /// (created as `new_wallet` if it has none).
    fn add(
        &mut self,
        account: Option<&str>,
        new_wallet: &str,
        amount: u64,
    ) -> Result<(), StoreError>;
    /// Moves the unsynced Coins into the account's wallet (created as
    /// `new_wallet` if it has none), in one transaction.
    fn fold(&mut self, account: &str, new_wallet: &str) -> Result<Wallet, StoreError>;
    /// Records the account's other wallets; none ever goes down.
    fn observe(&mut self, account: &str, wallets: &BTreeMap<String, u64>)
    -> Result<(), StoreError>;
}

/// The Coins shown: the unsynced Coins plus every wallet of the account,
/// each at the highest amount known for it.
pub fn balance(h: &Holdings) -> u64 {
    let mut wallets = h.observed.clone();
    if let Some(w) = &h.wallet {
        let seen = wallets.entry(w.id.clone()).or_default();
        *seen = (*seen).max(w.collected);
    }
    wallets
        .values()
        .fold(h.unsynced, |sum, n| sum.saturating_add(*n))
        .min(MAX_COINS)
}

/// A wallet id as this version writes them (32 hex digits) or a newer one
/// might: short, plain characters.
fn valid_wallet_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The wallets in other computers' records, each at its highest amount.
/// A record this version cannot read is skipped.
pub fn wallets_in(records: &BTreeMap<String, Value>) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for data in records.values() {
        let (Some(id), Some(n)) = (data["wallet"].as_str(), data["collected"].as_u64()) else {
            continue;
        };
        if !valid_wallet_id(id) {
            continue;
        }
        let seen: &mut u64 = out.entry(id.to_owned()).or_default();
        *seen = (*seen).max(n.min(MAX_COINS));
    }
    out
}

/// The wait for the next coin, from a random number.
pub fn coin_delay(random: u64) -> Duration {
    let min = u64::try_from(RESPAWN_MIN.as_millis()).unwrap_or(u64::MAX);
    let max = u64::try_from(RESPAWN_MAX.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(min + random % (max - min + 1))
}

/// A random number from the operating system's generator.
fn random_u64() -> u64 {
    let id = crate::account::crypto::random_id();
    u64::from_str_radix(&id[..16], 16).unwrap_or(0)
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoinsStatus {
    pub balance: u64,
    /// Whether the Coins are the sotyware account's (signed in) rather than
    /// this computer's.
    pub linked: bool,
    /// Whether coins appear (the `gold-coins` feature runs).
    pub appearing: bool,
    /// Why the Coins could not be read or saved, if it could not.
    pub storage_error: Option<String>,
}

/// The next coin: its id, and how long until it appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoinOffer {
    pub id: u64,
    pub delay_ms: u64,
}

struct Coin {
    id: u64,
    due: Instant,
}

/// Coins on this computer (managed state).
pub struct Coins {
    store: Mutex<Result<Box<dyn CoinStore>, String>>,
    /// The sotyware account signed in here, if any. Set once in `run()`.
    account: OnceLock<Box<dyn Fn() -> Option<String> + Send + Sync>>,
    /// Whether that account's user turned on syncing everything (ADR-060),
    /// which lets Coins sync before [`SYNC_FROM_MS`]. Set once in `run()`.
    opted: OnceLock<Box<dyn Fn() -> bool + Send + Sync>>,
    /// Told of every coin collected for an account, so the account's sync
    /// follows (ADR-057). Set once in `run()`.
    on_edit: OnceLock<Box<dyn Fn() + Send + Sync>>,
    appearing: AtomicBool,
    coin: Mutex<Option<Coin>>,
    next_id: AtomicU64,
    sync_from: AtomicI64,
}

/// Lets the `gold-coins` feature reach the service; set in `run()`.
pub static LINK: OnceLock<Arc<Coins>> = OnceLock::new();

fn storage_error(e: impl std::fmt::Display) -> CommandError {
    CommandError::new(ErrorKind::Storage, e.to_string())
}

impl Coins {
    pub fn load(store: Result<Box<dyn CoinStore>, StoreError>) -> Arc<Self> {
        let store = store.map_err(|e| {
            eprintln!("sotyware: coins unavailable: {e}");
            e.to_string()
        });
        Arc::new(Self {
            store: Mutex::new(store),
            account: OnceLock::new(),
            opted: OnceLock::new(),
            on_edit: OnceLock::new(),
            appearing: AtomicBool::new(false),
            coin: Mutex::new(None),
            next_id: AtomicU64::new(1),
            sync_from: AtomicI64::new(SYNC_FROM_MS),
        })
    }

    /// From when Coins sync for every account: [`SYNC_FROM_MS`].
    pub fn sync_from_ms(&self) -> i64 {
        self.sync_from.load(Ordering::SeqCst)
    }

    /// Replaces [`SYNC_FROM_MS`] (tests).
    #[cfg(test)]
    pub fn set_sync_from(&self, ms: i64) {
        self.sync_from.store(ms, Ordering::SeqCst);
    }

    /// How to learn which sotyware account is signed in. Once.
    pub fn identify_with(&self, f: impl Fn() -> Option<String> + Send + Sync + 'static) {
        let _ = self.account.set(Box::new(f));
    }

    /// How to learn whether the account's user turned on syncing
    /// everything. Once.
    pub fn opted_with(&self, f: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = self.opted.set(Box::new(f));
    }

    /// Whether Coins sync now with the account signed in.
    fn syncs(&self) -> bool {
        crate::journal::now_ms() >= self.sync_from_ms() || self.opted.get().is_some_and(|f| f())
    }

    pub fn on_edit(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_edit.set(Box::new(f));
    }

    fn account(&self) -> Option<String> {
        self.account.get().and_then(|f| f())
    }

    fn with_store<T>(
        &self,
        f: impl FnOnce(&mut dyn CoinStore) -> Result<T, StoreError>,
    ) -> Result<T, String> {
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let store = guard.as_mut().map_err(|e| e.clone())?;
        f(store.as_mut()).map_err(|e| e.to_string())
    }

    /// Coins appear from now on (the feature started).
    pub fn start_coins(&self) {
        self.appearing.store(true, Ordering::SeqCst);
    }

    /// No coin appears any more; the one waiting is gone.
    pub fn stop_coins(&self) {
        self.appearing.store(false, Ordering::SeqCst);
        *self.coin.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The Coins shown (blocking: SQLite).
    pub fn status(&self) -> CoinsStatus {
        let account = self.account();
        let (balance, storage_error) = match self.with_store(|s| s.holdings(account.as_deref())) {
            Ok(h) => (balance(&h), None),
            Err(e) => (0, Some(e)),
        };
        CoinsStatus {
            balance,
            linked: account.is_some(),
            appearing: self.appearing.load(Ordering::SeqCst),
            storage_error,
        }
    }

    /// Chooses the next coin, replacing the one waiting; none while coins
    /// are off.
    pub fn next_coin(&self) -> Option<CoinOffer> {
        if !self.appearing.load(Ordering::SeqCst) {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let delay = coin_delay(random_u64());
        *self.coin.lock().unwrap_or_else(|e| e.into_inner()) = Some(Coin {
            id,
            due: Instant::now() + delay,
        });
        Some(CoinOffer {
            id,
            delay_ms: u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Collects coin `id` (blocking: SQLite): [`COIN_VALUE`] Coins, once,
    /// and only once it has appeared.
    pub fn collect(&self, id: u64) -> Result<CoinsStatus, CommandError> {
        {
            let mut coin = self.coin.lock().unwrap_or_else(|e| e.into_inner());
            match coin.as_ref() {
                Some(c) if c.id == id && Instant::now() + EARLY >= c.due => *coin = None,
                _ => {
                    return Err(CommandError::new(
                        ErrorKind::InvalidInput,
                        "this coin is gone",
                    ));
                }
            }
        }
        let account = self.account();
        let wallet = crate::account::crypto::random_id();
        if let Err(e) = self.with_store(|s| s.add(account.as_deref(), &wallet, COIN_VALUE)) {
            return Err(storage_error(format!("the Coins could not be saved: {e}")));
        }
        // Before Coins sync, a coin gives the account nothing to send.
        if account.is_some()
            && self.syncs()
            && let Some(f) = self.on_edit.get()
        {
            f();
        }
        Ok(self.status())
    }

    /// Collects a coin as if the user waited for it and clicked (tests).
    #[cfg(test)]
    pub fn collect_coin_now(&self) -> Result<CoinsStatus, CommandError> {
        let id = self
            .next_coin()
            .ok_or_else(|| CommandError::new(ErrorKind::InvalidInput, "coins are off"))?;
        if let Some(c) = self.coin.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            c.due = Instant::now();
        }
        self.collect(id.id)
    }

    /// This computer's wallet in the signed-in account, for the account's
    /// sync, after moving the unsynced Coins into it. An error rather than
    /// nothing when no account is known: nothing must read as "the wallet
    /// was deleted here".
    pub fn synced_wallet(&self) -> Result<BTreeMap<String, Value>, String> {
        let account = self
            .account()
            .ok_or("no sotyware account is signed in here")?;
        let wallet = crate::account::crypto::random_id();
        let w = self.with_store(|s| s.fold(&account, &wallet))?;
        Ok(BTreeMap::from([(
            w.id.clone(),
            json!({ "wallet": w.id, "collected": w.collected }),
        )]))
    }

    /// Records the account's other wallets after a sync.
    pub fn observe(&self, records: &BTreeMap<String, Value>) -> Result<(), String> {
        let account = self
            .account()
            .ok_or("no sotyware account is signed in here")?;
        let wallets = wallets_in(records);
        self.with_store(|s| s.observe(&account, &wallets))
    }
}

type S<'a> = State<'a, Arc<Coins>>;

async fn blocking<T: Send + 'static>(
    state: &S<'_>,
    f: impl FnOnce(Arc<Coins>) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let g = Arc::clone(state);
    tokio::task::spawn_blocking(move || f(g))
        .await
        .unwrap_or_else(|e| {
            Err(CommandError::new(
                ErrorKind::Other,
                format!("the Coins could not be read: {e}"),
            ))
        })
}

/// The Coins shown in the sidebar.
#[tauri::command]
pub async fn coins_status(state: S<'_>) -> Result<CoinsStatus, CommandError> {
    blocking(&state, |g| Ok(g.status())).await
}

/// The next coin, or `null` while coins are off.
#[tauri::command]
pub fn coins_next_coin(state: S<'_>) -> Option<CoinOffer> {
    state.next_coin()
}

/// Collects the coin the user clicked.
#[tauri::command]
pub async fn coins_collect(state: S<'_>, id: u64) -> Result<CoinsStatus, CommandError> {
    blocking(&state, move |g| g.collect(id)).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Coins kept in memory.
    #[derive(Default)]
    struct Memory {
        unsynced: u64,
        wallets: BTreeMap<String, Wallet>,
        observed: BTreeMap<String, BTreeMap<String, u64>>,
    }

    impl CoinStore for Memory {
        fn holdings(&mut self, account: Option<&str>) -> Result<Holdings, StoreError> {
            Ok(Holdings {
                unsynced: self.unsynced,
                wallet: account.and_then(|a| self.wallets.get(a).cloned()),
                observed: account
                    .and_then(|a| self.observed.get(a).cloned())
                    .unwrap_or_default(),
            })
        }

        fn add(&mut self, account: Option<&str>, new: &str, n: u64) -> Result<(), StoreError> {
            match account {
                None => self.unsynced += n,
                Some(a) => {
                    self.wallets
                        .entry(a.to_owned())
                        .or_insert(Wallet {
                            id: new.to_owned(),
                            collected: 0,
                        })
                        .collected += n;
                }
            }
            Ok(())
        }

        fn fold(&mut self, account: &str, new: &str) -> Result<Wallet, StoreError> {
            let n = std::mem::take(&mut self.unsynced);
            self.add(Some(account), new, n)?;
            Ok(self.wallets[account].clone())
        }

        fn observe(&mut self, a: &str, w: &BTreeMap<String, u64>) -> Result<(), StoreError> {
            let seen = self.observed.entry(a.to_owned()).or_default();
            for (k, v) in w {
                let s = seen.entry(k.clone()).or_default();
                *s = (*s).max(*v);
            }
            Ok(())
        }
    }

    fn coins() -> (Arc<Coins>, Arc<Mutex<Option<String>>>, Arc<AtomicU64>) {
        let g = Coins::load(Ok(Box::new(Memory::default())));
        let account = Arc::new(Mutex::new(None::<String>));
        let a = Arc::clone(&account);
        g.identify_with(move || a.lock().unwrap().clone());
        let edits = Arc::new(AtomicU64::new(0));
        let e = Arc::clone(&edits);
        g.on_edit(move || {
            e.fetch_add(1, Ordering::SeqCst);
        });
        // As from 2027-01-09; the test of the time before sets it back.
        g.set_sync_from(0);
        (g, account, edits)
    }

    /// Coins kept in memory, signed out (for the Backpack's tests).
    pub(crate) fn coins_with_memory() -> Arc<Coins> {
        coins().0
    }

    fn collect_now(g: &Coins) -> Result<CoinsStatus, CommandError> {
        g.collect_coin_now()
    }

    #[test]
    fn the_balance_counts_every_wallet_once_at_its_highest() {
        let h = Holdings {
            unsynced: 5,
            wallet: Some(Wallet {
                id: "mine".into(),
                collected: 30,
            }),
            observed: BTreeMap::from([("mine".into(), 20), ("theirs".into(), 100)]),
        };
        assert_eq!(balance(&h), 135);
        let h = Holdings {
            observed: BTreeMap::from([("mine".into(), 50)]),
            ..h
        };
        assert_eq!(balance(&h), 55);
        let h = Holdings {
            unsynced: MAX_COINS,
            observed: BTreeMap::from([("x".into(), MAX_COINS)]),
            wallet: None,
        };
        assert_eq!(balance(&h), MAX_COINS);
    }

    #[test]
    fn wallets_are_read_from_records_and_odd_ones_skipped() {
        let records = BTreeMap::from([
            (
                "gold:d1/w1".into(),
                json!({ "wallet": "w1", "collected": 40 }),
            ),
            (
                "gold:d2/w1".into(),
                json!({ "wallet": "w1", "collected": 60 }),
            ),
            (
                "gold:d2/w2".into(),
                json!({ "wallet": "w2", "collected": 7 }),
            ),
            (
                "gold:d3/x".into(),
                json!({ "wallet": "x y", "collected": 9 }),
            ),
            (
                "gold:d3/y".into(),
                json!({ "wallet": "y", "collected": -1 }),
            ),
            ("gold:d3/z".into(), json!({ "collected": 3 })),
            (
                "gold:d4/big".into(),
                json!({ "wallet": "big", "collected": u64::MAX }),
            ),
        ]);
        assert_eq!(
            wallets_in(&records),
            BTreeMap::from([
                ("big".into(), MAX_COINS),
                ("w1".into(), 60),
                ("w2".into(), 7)
            ])
        );
    }

    #[test]
    fn coins_wait_between_one_second_and_a_minute() {
        assert_eq!(coin_delay(0), RESPAWN_MIN);
        assert_eq!(coin_delay(59_000), RESPAWN_MAX);
        assert_eq!(coin_delay(59_001), RESPAWN_MIN);
        assert_eq!(
            coin_delay(u64::MAX),
            Duration::from_millis(1_000 + u64::MAX % 59_001)
        );
        for _ in 0..100 {
            let d = coin_delay(random_u64());
            assert!((RESPAWN_MIN..=RESPAWN_MAX).contains(&d));
        }
    }

    #[test]
    fn a_coin_is_collected_once_only_after_it_appeared_and_only_while_coins_are_on() {
        let (g, _, edits) = coins();
        assert_eq!(g.next_coin(), None, "off until the feature starts");
        g.start_coins();
        let offer = g.next_coin().unwrap();
        assert!((1_000..=60_000).contains(&offer.delay_ms));
        // Not yet there (unless the wait is at most the tolerance).
        g.coin.lock().unwrap().as_mut().unwrap().due = Instant::now() + Duration::from_secs(5);
        assert!(g.collect(offer.id).is_err());
        g.coin.lock().unwrap().as_mut().unwrap().due = Instant::now();
        assert!(g.collect(offer.id + 1).is_err(), "another coin");
        let s = g.collect(offer.id).unwrap();
        assert_eq!((s.balance, s.linked, s.appearing), (10, false, true));
        assert!(g.collect(offer.id).is_err(), "a double click");
        assert_eq!(g.status().balance, 10);
        // A new coin replaces the one waiting.
        let first = g.next_coin().unwrap().id;
        let second = g.next_coin().unwrap().id;
        g.coin.lock().unwrap().as_mut().unwrap().due = Instant::now();
        assert!(g.collect(first).is_err());
        assert!(g.collect(second).is_ok());
        // Switched off: the waiting coin goes, and no new one comes.
        let id = g.next_coin().unwrap().id;
        g.stop_coins();
        assert!(g.collect(id).is_err());
        assert_eq!(g.next_coin(), None);
        assert_eq!(g.status().balance, 20);
        assert_eq!(edits.load(Ordering::SeqCst), 0, "no account: no sync");
    }

    #[test]
    fn before_coins_sync_a_coin_starts_no_sync_unless_the_user_turned_on_syncing_everything() {
        assert_eq!(
            Coins::load(Ok(Box::new(Memory::default()))).sync_from_ms(),
            SYNC_FROM_MS
        );
        let (g, account, edits) = coins();
        let opted = Arc::new(AtomicBool::new(false));
        let o = Arc::clone(&opted);
        g.opted_with(move || o.load(Ordering::SeqCst));
        g.set_sync_from(i64::MAX);
        g.start_coins();
        *account.lock().unwrap() = Some("acct".into());
        let s = collect_now(&g).unwrap();
        assert_eq!((s.balance, s.linked), (10, true));
        assert_eq!(edits.load(Ordering::SeqCst), 0);
        opted.store(true, Ordering::SeqCst);
        collect_now(&g).unwrap();
        assert_eq!(edits.load(Ordering::SeqCst), 1, "turned on: syncs early");
        opted.store(false, Ordering::SeqCst);
        g.set_sync_from(0);
        collect_now(&g).unwrap();
        assert_eq!(
            edits.load(Ordering::SeqCst),
            2,
            "from the date: for everyone"
        );
    }

    #[test]
    fn signed_in_coins_are_the_accounts_and_unsynced_coins_join_it_at_the_next_sync() {
        let (g, account, edits) = coins();
        g.start_coins();
        collect_now(&g).unwrap();
        assert!(g.synced_wallet().is_err(), "no account: no wallet");
        assert!(g.observe(&BTreeMap::new()).is_err());
        *account.lock().unwrap() = Some("acct".into());
        let s = collect_now(&g).unwrap();
        assert_eq!((s.balance, s.linked), (20, true));
        assert_eq!(edits.load(Ordering::SeqCst), 1, "a sync follows");
        // The sync takes the unsynced Coins into the wallet.
        let exported = g.synced_wallet().unwrap();
        let (id, data) = exported.iter().next().unwrap();
        assert_eq!(data["collected"], 20);
        assert_eq!(data["wallet"], id.as_str());
        g.observe(&BTreeMap::from([(
            "gold:other/w9".into(),
            json!({ "wallet": "w9", "collected": 100 }),
        )]))
        .unwrap();
        assert_eq!(g.status().balance, 120);
        // Signed out: the account's Coins stay with the account.
        *account.lock().unwrap() = None;
        let s = g.status();
        assert_eq!((s.balance, s.linked), (0, false));
        collect_now(&g).unwrap();
        *account.lock().unwrap() = Some("acct".into());
        assert_eq!(g.status().balance, 130);
        // The same wallet again (signed in anew): exported with the same id.
        assert_eq!(g.synced_wallet().unwrap().keys().next(), Some(id));
    }

    #[test]
    fn an_unusable_store_is_reported_not_hidden() {
        let g = Coins::load(Err(StoreError::new("damaged")));
        g.start_coins();
        let s = g.status();
        assert_eq!(
            (s.balance, s.storage_error.as_deref()),
            (0, Some("damaged"))
        );
        assert!(collect_now(&g).is_err());
    }
}
