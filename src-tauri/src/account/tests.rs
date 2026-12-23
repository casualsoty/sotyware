//! End-to-end tests of accounts and encrypted sync (ADR-032): the real
//! account service (`server/`) runs in process on a loopback port; each
//! "device" is its own profile (secret store, state database, storage
//! accounts, credential store). Everything between them goes through the
//! service over HTTP, as ciphertext. No real service, no real provider.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use super::*;
use crate::automation::Automation;
use crate::automation::model::{Action, ActionKind};
use crate::cloud::account::MemoryAccountStore;
use crate::cloud::credentials::{CredentialStore, MemoryCredentialStore};
use crate::cloud::dashboard::{AccountInput, CredentialInput};
use crate::cloud::keyring::MemorySecretStore;
use crate::cloud::s3::ClientOptions;
use crate::cloud::test_server::TempDir;
use crate::overlay::{NotesOverlay, Origin};
use crate::storage::{SqliteAccountState, SqliteAutomationStore, SqliteNotesStore};

struct Service {
    url: String,
    state: Arc<sotyware_server::AppState>,
    /// Added to the service's clock (milliseconds).
    offset: Arc<AtomicI64>,
    dir: TempDir,
}

async fn service() -> Service {
    let dir = TempDir::new("account-server");
    let conn = sotyware_server::db::open(&dir.path("server.sqlite3")).unwrap();
    let offset = Arc::new(AtomicI64::new(0));
    let o = Arc::clone(&offset);
    let state = sotyware_server::AppState::new(
        conn,
        sotyware_server::Config {
            cost: sotyware_server::security::Cost::TEST,
            ..sotyware_server::Config::default()
        },
    )
    .with_clock(move || sotyware_server::now_ms() + o.load(Ordering::SeqCst));
    let app = sotyware_server::api::router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Service {
        url: format!("http://{addr}"),
        state,
        offset,
        dir,
    }
}

impl Service {
    /// The chunks the service stores.
    fn item_count(&self) -> i64 {
        self.state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM items", [], |r| r.get(0))
            .unwrap()
    }

    /// How often a vault was written.
    fn vault_writes(&self) -> i64 {
        self.state
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM audit WHERE event = 'vault-written'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn code(&self, email: &str) -> String {
        let mails = sotyware_server::db::outbox(&self.state.db.lock().unwrap()).unwrap();
        let (_, _, body) = mails
            .into_iter()
            .rev()
            .find(|(t, _, b)| t == email && b.contains("code is"))
            .unwrap();
        body.split("code is ").nth(1).unwrap()[..8].to_owned()
    }

    /// The service's database file, checkpointed, as text.
    fn stored_bytes(&self) -> String {
        let c = self.state.db.lock().unwrap();
        c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        drop(c);
        let mut b = std::fs::read(self.dir.path("server.sqlite3")).unwrap();
        b.extend(std::fs::read(self.dir.path("server.sqlite3-wal")).unwrap_or_default());
        String::from_utf8_lossy(&b).into_owned()
    }
}

/// One device's profile.
struct Device {
    svc: Arc<AccountService>,
    accounts: Arc<CloudAccounts>,
    keys: Arc<MemoryCredentialStore>,
    secrets: Arc<MemorySecretStore>,
    notes: Arc<NotesOverlay>,
    automation: Arc<Automation>,
    places: Arc<crate::cloud::places::CloudPlaces>,
    /// Stands for the theme, whose real source needs the Tauri app.
    theme: Arc<MemoryTheme>,
    usage: Arc<crate::cloud::usage::StorageUsage>,
    syncs: Arc<crate::folder_sync::FolderSyncs>,
    backups: Arc<crate::backup::Backups>,
    coins: Arc<crate::coins::Coins>,
    calendar: Arc<crate::calendar::Calendar>,
    _dir: TempDir,
}

/// A theme kept in memory, which can refuse what a sync brings (as a
/// setting from a newer sotyware would be refused).
#[derive(Default)]
struct MemoryTheme {
    value: std::sync::Mutex<Option<String>>,
    refuse: std::sync::atomic::AtomicBool,
}

impl MemoryTheme {
    fn get(&self) -> Option<String> {
        self.value.lock().unwrap().clone()
    }

    fn set(&self, theme: &str) {
        *self.value.lock().unwrap() = Some(theme.to_owned());
    }
}

struct ThemeSource(Arc<MemoryTheme>);

impl settings::SettingSource for ThemeSource {
    fn kind(&self) -> &'static str {
        "appearance:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        Ok(self
            .0
            .get()
            .into_iter()
            .map(|t| ("theme".to_owned(), json!({ "theme": t })))
            .collect())
    }

    fn apply(&self, _id: &str, data: &Value) -> Result<(), String> {
        if self.0.refuse.load(Ordering::SeqCst) {
            return Err("it comes from a newer sotyware".into());
        }
        self.0.set(data["theme"].as_str().ok_or("malformed")?);
        Ok(())
    }
}

fn device(service: &Service, name: &str) -> Device {
    let dir = TempDir::new(&format!("account-device-{name}"));
    let keys = Arc::new(MemoryCredentialStore::default());
    let accounts = Arc::new(CloudAccounts::load(
        Ok(Box::new(MemoryAccountStore::default())),
        Arc::clone(&keys) as Arc<dyn CredentialStore>,
        ClientOptions::default(),
    ));
    let secrets = Arc::new(MemorySecretStore::default());
    let svc = AccountService::new(
        Some(service.url.clone()),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
        SqliteAccountState::open(&dir.path("account.sqlite3"))
            .map(|s| Box::new(s) as Box<dyn StateStore>),
        Arc::clone(&accounts),
    );
    // The notes and the macros in their real databases, without a window
    // or an input backend: sync never needs either.
    let notes = NotesOverlay::with(
        Ok(Box::new(
            SqliteNotesStore::open(&dir.path("notes.sqlite3")).unwrap(),
        )),
        None,
        Box::new(|_| Err("no input backend in this test".into())),
    );
    let automation = Automation::with(
        Ok(Box::new(
            SqliteAutomationStore::open(&dir.path("automation.sqlite3")).unwrap(),
        )),
        crate::automation::input::Support {
            available: false,
            backend: "none",
            note: None,
        },
        Box::new(|_| Err("no input backend in this test".into())),
        crate::automation::timing::RealClock::new(),
    );
    svc.with_items(Arc::new(items::NoteItems(Arc::clone(&notes))));
    svc.with_items(Arc::new(items::MacroItems(Arc::clone(&automation))));
    let places = Arc::new(crate::cloud::places::CloudPlaces::load(
        crate::storage::SqlitePlacesStore::open(&dir.path("places.sqlite3")),
    ));
    let theme = Arc::new(MemoryTheme::default());
    // As in `run()`.
    svc.with_settings(Arc::new(settings::OverlaySettings(Arc::clone(&notes))));
    svc.with_settings(Arc::new(settings::NoteSets(Arc::clone(&notes))));
    svc.with_settings(Arc::new(settings::AutoclickerProfiles(Arc::clone(
        &automation,
    ))));
    svc.with_settings(Arc::new(settings::AutoclickerSettings(Arc::clone(
        &automation,
    ))));
    svc.with_settings(Arc::new(ThemeSource(Arc::clone(&theme))));
    svc.with_settings(Arc::new(settings::Favorites(Arc::clone(&places))));
    let usage = crate::cloud::usage::StorageUsage::load(
        crate::storage::SqliteUsageStore::open(&dir.path("usage.sqlite3"))
            .map(|s| Box::new(s) as Box<dyn crate::cloud::usage::UsageStore>),
    );
    svc.with_settings(Arc::new(settings::UsageHistory(Arc::clone(&usage))));
    let syncs = crate::folder_sync::FolderSyncs::load(
        crate::storage::SqliteSyncStore::open(&dir.path("folder-sync.sqlite3")),
        Arc::clone(&accounts),
        None,
    );
    svc.with_settings(Arc::new(settings::FolderSyncSetups(Arc::clone(&syncs))));
    let backups = crate::backup::Backups::load(
        crate::storage::SqliteBackupStore::open(&dir.path("backup.sqlite3"))
            .map(|s| Box::new(s) as Box<dyn crate::backup::BackupStore>),
        dir.path("spool"),
    );
    svc.with_backups(Arc::clone(&backups));
    svc.with_settings(Arc::new(settings::BackupRuns(Arc::clone(&backups))));
    // As in `run()`, without the sync after each coin: the tests sync
    // themselves.
    let coins = crate::coins::Coins::load(
        crate::storage::SqliteCoinStore::open(&dir.path("gold.sqlite3"))
            .map(|s| Box::new(s) as Box<dyn crate::coins::CoinStore>),
    );
    let weak = Arc::downgrade(&svc);
    coins.identify_with(move || weak.upgrade()?.signed_in_account());
    coins.start_coins();
    // Coins sync, as from 2027-01-09 (ADR-063); the test of the time
    // before sets it back.
    coins.set_sync_from(0);
    svc.with_settings(Arc::new(settings::CoinWallets(Arc::clone(&coins))));
    // The calendar link (ADR-064), without Google: the tests link it
    // themselves. It syncs, as from 2027-01-10.
    let calendar = crate::calendar::Calendar::new(
        None,
        Arc::clone(&secrets) as Arc<dyn crate::cloud::keyring::SecretStore>,
        Box::new(|_: &str| Ok(())),
    );
    calendar.set_sync_from(0);
    svc.with_settings(Arc::new(settings::CalendarLink(Arc::clone(&calendar))));
    // As in `run()`: the user's changes start a sync shortly after.
    svc.set_change_delay(std::time::Duration::from_millis(300));
    // Everything syncs, as from 2027-01-02 (ADR-060); the tests of the
    // time before set it back.
    svc.set_sync_more_from(0);
    for hook in [&notes as &dyn EditHook, &automation as &dyn EditHook] {
        let weak = Arc::downgrade(&svc);
        hook.hook(Box::new(move || {
            if let Some(a) = weak.upgrade() {
                a.local_change();
            }
        }));
    }
    Device {
        svc,
        accounts,
        keys,
        secrets,
        notes,
        automation,
        places,
        theme,
        usage,
        syncs,
        backups,
        coins,
        calendar,
        _dir: dir,
    }
}

trait EditHook {
    fn hook(&self, f: Box<dyn Fn() + Send + Sync>);
}

impl EditHook for Arc<NotesOverlay> {
    fn hook(&self, f: Box<dyn Fn() + Send + Sync>) {
        self.on_edit(f);
    }
}

impl EditHook for Arc<Automation> {
    fn hook(&self, f: Box<dyn Fn() + Send + Sync>) {
        self.on_edit(f);
    }
}

const EMAIL: &str = "owner@example.org";
const PW: &str = "a long enough passphrase";
const SECRET_KEY: &str = "K003-the-storage-secret-0123456789";

impl Device {
    fn add_note(&self, title: &str, body: &str) -> String {
        let n = self
            .notes
            .create_note(Some(title.into()), Origin::Dashboard)
            .unwrap();
        self.edit_note(&n.id, title, body);
        n.id
    }

    fn edit_note(&self, id: &str, title: &str, body: &str) {
        let rev = self
            .notes
            .synced_notes()
            .unwrap()
            .into_iter()
            .find(|n| n.id == id)
            .unwrap()
            .revision;
        self.notes
            .save_note(id, title, body, rev, Origin::Dashboard)
            .unwrap();
    }

    /// `(title, body, pinned)` of every note, by title.
    fn notes(&self) -> Vec<(String, String, bool)> {
        let mut v: Vec<_> = self
            .notes
            .synced_notes()
            .unwrap()
            .into_iter()
            .map(|n| (n.title, n.body, n.pinned))
            .collect();
        v.sort();
        v
    }

    /// A macro of `steps` moves (about 50 bytes each in its document).
    fn add_macro(&self, name: &str, steps: usize) -> String {
        let mut m = self.automation.create_macro(name, "", "").unwrap();
        m.actions = (0..steps)
            .map(|i| {
                Action::new(
                    10,
                    ActionKind::Move {
                        x: (i % 1920) as i32,
                        y: (i / 1920) as i32,
                    },
                )
            })
            .collect();
        self.automation.save_macro(m.clone()).unwrap();
        m.id
    }

    fn macro_names(&self) -> Vec<String> {
        let mut v: Vec<_> = self
            .automation
            .macros()
            .into_iter()
            .map(|m| m.name)
            .collect();
        v.sort();
        v
    }

    fn add_storage_account(&self, label: &str) -> String {
        self.accounts
            .add(
                &AccountInput {
                    label: label.into(),
                    provider: "backblaze-b2".into(),
                    region: "eu-central-003".into(),
                    endpoint: None,
                    bucket: "my-photos".into(),
                },
                CredentialInput::new("003key000000000000000001", SECRET_KEY),
            )
            .unwrap()
            .id
    }

    fn labels(&self) -> Vec<String> {
        self.accounts
            .list()
            .accounts
            .into_iter()
            .map(|a| a.label)
            .collect()
    }

    fn rename(&self, id: &str, label: &str) {
        self.accounts
            .update(
                id,
                &AccountInput {
                    label: label.into(),
                    provider: "backblaze-b2".into(),
                    region: "eu-central-003".into(),
                    endpoint: None,
                    bucket: "my-photos".into(),
                },
                None,
            )
            .unwrap();
    }
}

async fn signed_up(service: &Service, d: &Device) {
    d.svc.register(EMAIL, PW).await.unwrap();
    d.svc.verify(EMAIL, &service.code(EMAIL), PW).await.unwrap();
    assert_eq!(d.svc.sign_in(EMAIL, PW, "Desktop").await.unwrap(), "none");
}

#[tokio::test(flavor = "multi_thread")]
async fn configuration_and_credentials_reach_a_second_device_only_through_ciphertext() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let id = a.add_storage_account("Holiday Photos");
    let rk = a.svc.set_up_sync().await.unwrap();
    assert_eq!(rk.split('-').count(), 14);
    // The user retypes it: correct, and with a typo.
    assert!(a.svc.check_recovery_key(&rk).await.unwrap());
    let mut typo: Vec<char> = rk.chars().collect();
    typo[0] = if typo[0] == 'A' { 'B' } else { 'A' };
    let typo: String = typo.into_iter().collect();
    assert!(
        a.svc.check_recovery_key(&typo).await.is_err()
            || !a.svc.check_recovery_key(&typo).await.unwrap()
    );
    let st = a.svc.status().await;
    assert_eq!((st.signed_in, st.vault_access.as_str()), (true, "enrolled"));

    // The service holds no plaintext: not the storage secret, not the
    // account's name, not the account key, not the recovery key.
    let stored = s.stored_bytes();
    assert!(
        !stored.contains(SECRET_KEY),
        "the storage secret is not readable at the service"
    );
    assert!(!stored.contains("Holiday Photos"));
    assert!(!stored.contains(&*rk.replace('-', "")));
    let ak = a.svc.account_key().unwrap().unwrap();
    assert!(!stored.contains(&*ak.to_base64()));

    // A second computer: signed in, but no access without the recovery key.
    let b = device(&s, "b");
    assert_eq!(b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap(), "pending");
    assert!(
        b.svc.sync().await.is_err(),
        "the password alone opens nothing"
    );
    assert!(b.labels().is_empty());
    let wrong = crypto::format_recovery_key(&crypto::SecretKey::generate());
    assert_eq!(
        b.svc.unlock(&wrong).await.unwrap_err().kind,
        ErrorKind::InvalidInput
    );
    b.svc.unlock(&rk).await.unwrap();
    assert_eq!(b.labels(), ["Holiday Photos"]);
    // Same id, and the secret arrived in this device's credential store.
    let creds = b.keys.load(&id).unwrap();
    assert_eq!(creds.secret_access_key.expose(), SECRET_KEY);
    assert!(
        b.secrets
            .entries
            .lock()
            .unwrap()
            .contains_key("account-key")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_edits_keep_both_values_and_the_user_chooses() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let id = a.add_storage_account("Photos");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    // Both rename while offline from each other.
    a.rename(&id, "Photos (desktop)");
    b.rename(&id, "Photos (laptop)");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    // The first writer's value stays; the other is kept as a conflict copy.
    assert_eq!(b.labels(), ["Photos (desktop)"]);
    let st = b.svc.status().await;
    assert_eq!(st.conflicts.len(), 1, "{st:?}");
    assert_eq!(st.conflicts[0].of, format!("storage-account:{id}"));
    assert!(st.conflicts[0].summary.contains("Photos (laptop)"));
    assert!(
        !format!("{st:?}").contains(SECRET_KEY),
        "no secret in the status"
    );
    // The user keeps the laptop's name: it wins everywhere.
    b.svc
        .resolve_conflict(&st.conflicts[0].key, true)
        .await
        .unwrap();
    assert_eq!(b.labels(), ["Photos (laptop)"]);
    a.svc.sync().await.unwrap();
    assert_eq!(a.labels(), ["Photos (laptop)"]);
    assert!(a.svc.status().await.conflicts.is_empty());
    // A stale device that changed nothing never overwrites newer values.
    let c_label = a.labels();
    b.svc.sync().await.unwrap();
    assert_eq!(a.labels(), c_label);
}

#[tokio::test(flavor = "multi_thread")]
async fn deletions_propagate_and_remote_data_is_never_touched() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let keep = a.add_storage_account("Keep");
    let gone = a.add_storage_account("Gone");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    assert_eq!(b.labels().len(), 2);
    a.accounts.remove(&gone).unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.labels(), ["Keep"]);
    assert!(
        b.keys.load(&gone).is_err(),
        "its local key copy is removed too"
    );
    assert!(b.keys.load(&keep).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_device_is_approved_after_comparing_fingerprints() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("Photos");
    a.svc.set_up_sync().await.unwrap();
    let c = device(&s, "c");
    assert_eq!(
        c.svc
            .sign_in(EMAIL, PW, "Phone-sized laptop")
            .await
            .unwrap(),
        "pending"
    );
    let (req, fp_new) = c.svc.request_approval().await.unwrap();
    let list = a.svc.enrollments().await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0]["fingerprint"], fp_new,
        "both screens show the same digits"
    );
    assert_eq!(c.svc.approval_status(&req).await.unwrap(), "pending");
    a.svc.answer_enrollment(&req, true).await.unwrap();
    assert_eq!(c.svc.approval_status(&req).await.unwrap(), "approved");
    assert_eq!(c.labels(), ["Photos"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_is_cut_off_and_rotation_moves_the_others_to_a_new_key() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("Photos");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    let thief = device(&s, "thief");
    thief.svc.sign_in(EMAIL, PW, "Stolen").await.unwrap();
    thief.svc.unlock(&rk).await.unwrap();
    let stolen_id = thief.svc.local().unwrap().unwrap().device_id;
    let old_key = a.svc.account_key().unwrap().unwrap();

    a.svc.revoke(&stolen_id).await.unwrap();
    assert!(
        thief.svc.sync().await.is_err(),
        "the revoked device's session ended"
    );
    // Rotation with the existing recovery key.
    assert!(a.svc.rotate(Some(&rk)).await.unwrap().is_none());
    let new_key = a.svc.account_key().unwrap().unwrap();
    assert_ne!(new_key.id(), old_key.id());
    // The laptop picks up the new key from its new wrap and keeps syncing.
    a.add_storage_account("After rotation");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.svc.account_key().unwrap().unwrap().id(), new_key.id());
    assert!(b.labels().contains(&"After rotation".to_owned()));
    // The old key no longer opens the vault.
    let (_, v) = a.svc.api("GET", "/v1/vault", None).await.unwrap();
    let acct = a.svc.local().unwrap().unwrap().account_id;
    assert!(crypto::decrypt_vault(&old_key, &acct, v["envelope"].as_str().unwrap()).is_err());
    // The recovery key still works for a fresh device after the rotation.
    let d = device(&s, "d");
    d.svc.sign_in(EMAIL, PW, "Replacement PC").await.unwrap();
    d.svc.unlock(&rk).await.unwrap();
    assert!(d.labels().contains(&"After rotation".to_owned()));
    // A rotation with a new recovery key retires the old one.
    let new_rk = a.svc.rotate(None).await.unwrap().unwrap();
    let e = device(&s, "e");
    e.svc.sign_in(EMAIL, PW, "Another").await.unwrap();
    assert!(e.svc.unlock(&rk).await.is_err());
    e.svc.unlock(&new_rk).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_vault_served_again_is_refused() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("One");
    a.svc.set_up_sync().await.unwrap();
    let account_id = a.svc.local().unwrap().unwrap().account_id;
    let (old_env, old_rev) = {
        let c = s.state.db.lock().unwrap();
        let acc = sotyware_server::db::account_by_id(&c, &account_id)
            .unwrap()
            .unwrap();
        (acc.vault.unwrap(), acc.vault_revision)
    };
    a.add_storage_account("Two");
    a.svc.sync().await.unwrap();
    // A malicious or restored service serves the older vault again.
    s.state
        .db
        .lock()
        .unwrap()
        .execute(
            "UPDATE accounts SET vault = ?2, vault_revision = ?3 WHERE id = ?1",
            rusqlite::params![account_id, old_env, old_rev],
        )
        .unwrap();
    let e = a.svc.sync().await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Integrity);
    assert!(e.message.contains("older"), "{}", e.message);
    assert_eq!(a.labels().len(), 2, "nothing local was changed");
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_password_reset_only_the_recovery_key_unlocks_again() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("Photos");
    let rk = a.svc.set_up_sync().await.unwrap();
    a.svc.request_reset(EMAIL).await.unwrap();
    a.svc
        .confirm_reset(EMAIL, &s.code(EMAIL), "a brand new passphrase")
        .await
        .unwrap();
    assert!(a.svc.sync().await.is_err());
    assert_eq!(
        a.svc
            .sign_in(EMAIL, "a brand new passphrase", "Desktop")
            .await
            .unwrap(),
        "pending"
    );
    a.svc.unlock(&rk).await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(a.labels(), ["Photos"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_and_deleting_the_account_keep_local_storage_accounts() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("Photos");
    a.svc.set_up_sync().await.unwrap();
    a.svc.sign_out().await.unwrap();
    assert!(!a.svc.status().await.signed_in);
    assert!(
        !a.secrets
            .entries
            .lock()
            .unwrap()
            .contains_key("account-key")
    );
    assert_eq!(a.labels(), ["Photos"], "local configuration stays");
    // Signed in again but not unlocked: no key proof, so no deletion.
    a.svc.sign_in(EMAIL, PW, "Desktop").await.unwrap();
    let e = a.svc.delete(PW).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::AccessDenied, "{e:?}");
    assert_eq!(a.svc.status().await.deletion_due_ms, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_account_waits_a_week_and_can_be_cancelled() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_storage_account("Photos");
    a.svc.set_up_sync().await.unwrap();
    let due = a.svc.delete(PW).await.unwrap();
    let status = a.svc.status().await;
    assert!(status.signed_in, "the account works until the deletion");
    assert_eq!(status.deletion_due_ms, Some(due));
    a.svc.sync().await.unwrap();
    a.svc.cancel_deletion().await.unwrap();
    assert_eq!(a.svc.status().await.deletion_due_ms, None);

    assert!(
        a.svc.delete(PW).await.unwrap() >= due,
        "asked again after the cancel"
    );
    s.offset
        .store(sotyware_server::db::DELETION_GRACE_MS, Ordering::SeqCst);
    sotyware_server::purge_now(&s.state).await.unwrap();
    assert!(
        a.svc.sync().await.is_err(),
        "the session ended with the account"
    );
    assert_eq!(a.labels(), ["Photos"], "local configuration stays");
    a.svc.sign_out().await.unwrap();
    assert!(a.svc.sign_in(EMAIL, PW, "Desktop").await.is_err());
}

#[tokio::test]
async fn without_a_configured_service_nothing_is_sent() {
    let dir = TempDir::new("account-none");
    let svc = AccountService::new(
        None,
        Arc::new(MemorySecretStore::default()),
        SqliteAccountState::open(&dir.path("a.sqlite3"))
            .map(|s| Box::new(s) as Box<dyn StateStore>),
        Arc::new(CloudAccounts::load(
            Ok(Box::new(MemoryAccountStore::default())),
            Arc::new(MemoryCredentialStore::default()),
            ClientOptions::default(),
        )),
    );
    let st = svc.status().await;
    assert!(!st.configured && !st.signed_in);
    let e = svc.register(EMAIL, PW).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidConfiguration);
    assert!(e.message.contains("not available in this build"));
}

#[test]
fn the_production_service_is_an_https_url_the_client_accepts() {
    let url = PRODUCTION_SERVER.expect("release builds have a service");
    assert_eq!(client::check_url(url).as_deref(), Ok(url));
    assert!(url.starts_with("https://"));
}

#[cfg(feature = "test-profile")]
#[test]
fn a_test_profile_build_never_uses_the_production_service() {
    if std::env::var_os("SOTYWARE_ACCOUNT_SERVER").is_none() {
        assert_eq!(configured_server(), None);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn notes_and_macros_reach_a_second_device_only_through_ciphertext() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    a.add_note("Raid plan", "Boss 1: stack on the tank, then spread.");
    a.add_note("Empty", "");
    // More than one chunk: more than the vault itself could hold.
    let big = a.add_macro("Farm route", 40_000);
    let big_doc = a.automation.load_macro(&big).unwrap();
    let big_len = serde_json::to_string(&big_doc).unwrap().len();
    assert!(big_len > items::CHUNK, "{big_len}");
    let big_chunks = i64::try_from(big_len.div_ceil(items::CHUNK)).unwrap();
    let rk = a.svc.set_up_sync().await.unwrap();
    assert_eq!(a.svc.status().await.sync_notice, None);
    let stored = s.stored_bytes();
    assert!(!stored.contains("stack on the tank"), "the note's text");
    assert!(!stored.contains("Raid plan"), "its title");
    assert!(!stored.contains("Farm route"), "the macro's name");
    // Two notes (one chunk each) and the macro's chunks.
    assert_eq!(s.item_count(), 2 + big_chunks);

    // Only a version that knows notes and macros reads the vault now.
    let ak = a.svc.account_key().unwrap().unwrap();
    let env = a.svc.local().unwrap().unwrap().base_envelope.unwrap();
    let doc = decrypt_doc(&ak, &a.svc.local().unwrap().unwrap().account_id, &env).unwrap();
    assert_eq!(doc.format, vault::DOC_FORMAT_V2);

    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    assert_eq!(b.notes(), a.notes());
    assert_eq!(b.macro_names(), ["Farm route"]);
    assert_eq!(b.automation.load_macro(&big).unwrap(), big_doc);
    assert_eq!(b.svc.status().await.sync_notice, None);
    // Syncing again changes nothing and uploads nothing.
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(s.item_count(), 2 + big_chunks);
}

#[tokio::test(flavor = "multi_thread")]
async fn note_edits_moves_and_deletions_propagate_and_old_chunks_go() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let raid = a.add_note("Raid plan", "v1");
    let shop = a.add_note("Shopping", "Ectoplasm");
    let farm = a.add_macro("Farm", 3);
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();

    a.edit_note(&raid, "Raid plan", "v2");
    a.notes.set_pinned(&shop, true, Origin::Dashboard).unwrap();
    a.automation.delete_macro(&farm).unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(
        b.notes(),
        [
            ("Raid plan".into(), "v2".into(), false),
            ("Shopping".into(), "Ectoplasm".into(), true)
        ]
    );
    assert!(b.macro_names().is_empty());
    // B deletes a note; A's copy goes too.
    b.notes.delete_note(&shop, Origin::Dashboard).unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(a.notes(), [("Raid plan".into(), "v2".into(), false)]);

    // The replaced text, the deleted note and the macro left chunks no
    // record refers to: kept for an hour, then deleted by a sync.
    assert_eq!(s.item_count(), 4);
    s.offset
        .store(items::ORPHAN_AGE_MS + 1_000, Ordering::SeqCst);
    a.svc.sync().await.unwrap();
    assert_eq!(s.item_count(), 1, "only the current text of the one note");
    assert_eq!(b.notes(), a.notes());
    b.svc.sync().await.unwrap();
    assert_eq!(b.notes(), [("Raid plan".into(), "v2".into(), false)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_note_edits_keep_both_texts_and_the_user_chooses() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let id = a.add_note("Build", "base");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.edit_note(&id, "Build", "from the desktop");
    b.edit_note(&id, "Build", "from the laptop");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    // The first writer's text stays; the laptop's is a conflict copy.
    assert_eq!(b.notes()[0].1, "from the desktop");
    let st = b.svc.status().await;
    assert_eq!(st.conflicts.len(), 1, "{st:?}");
    assert_eq!(st.conflicts[0].of, format!("note:{id}"));
    assert_eq!(st.conflicts[0].summary, "Note \"Build\"");
    b.svc
        .resolve_conflict(&st.conflicts[0].key, true)
        .await
        .unwrap();
    assert_eq!(b.notes()[0].1, "from the laptop");
    a.svc.sync().await.unwrap();
    assert_eq!(a.notes()[0].1, "from the laptop");
}

#[test]
fn an_older_service_without_items_is_told_apart_from_a_missing_item() {
    let route = client::HttpError {
        status: 404,
        code: "error".into(),
        message: "x".into(),
    };
    assert!(matches!(
        ItemFailure::from_http(&route),
        ItemFailure::Unsupported
    ));
    let item = client::HttpError {
        status: 404,
        code: "no-item".into(),
        message: "no such item is stored".into(),
    };
    assert!(matches!(
        ItemFailure::from_http(&item),
        ItemFailure::Refused(_)
    ));
    let quota = client::HttpError {
        status: 507,
        code: "quota".into(),
        message: "at most 64 MiB".into(),
    };
    let f = ItemFailure::from_http(&quota);
    assert!(f.stops_uploads());
    assert_eq!(
        f.message("Note \"A\""),
        "Note \"A\" stays on this computer: at most 64 MiB"
    );
}

/// Waits until `done` holds, at most `limit`; fails the test otherwise.
/// Checks every 50 ms, so a fast machine does not wait for the limit.
async fn wait_until(what: &str, limit: Duration, done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < limit, "{what}: not within {limit:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_syncs_by_itself_shortly_after_once_for_a_burst() {
    // No fixed sleeps decide the outcome (they failed on slow Windows
    // runners): while nothing is measured the delay is an hour, so the
    // setup's own changes never sync by themselves; the burst's edits are
    // made back to back, well within the 2 s delay, and the test waits for
    // what the service recorded.
    const NEVER: Duration = Duration::from_secs(3600);
    const DELAY: Duration = Duration::from_secs(2);
    const LIMIT: Duration = Duration::from_secs(60);
    let s = service().await;
    let a = device(&s, "a");
    a.svc.set_change_delay(NEVER);
    signed_up(&s, &a).await;
    let id = a.add_note("Raid plan", "v1");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.set_change_delay(NEVER);
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    let before = s.vault_writes();

    // Typing: several autosaves in a row, then nothing. Each edit starts
    // its own delayed sync; only the last one's finds no newer change.
    a.svc.set_change_delay(DELAY);
    for body in ["v2", "v2 and", "v2 and more"] {
        a.edit_note(&id, "Raid plan", body);
    }
    wait_until("the sync after the burst", LIMIT, || {
        s.vault_writes() > before
    })
    .await;
    // Every earlier edit's sync was due before the one that ran; give a
    // stray one time to show before counting.
    tokio::time::sleep(DELAY).await;
    assert_eq!(s.vault_writes(), before + 1, "one sync for the burst");
    b.svc.sync().await.unwrap();
    assert_eq!(b.notes()[0].1, "v2 and more");

    // What a sync wrote is not a change of the user's: no sync follows.
    // (A slow machine can only make this pass wrongly, never fail.)
    b.svc.set_change_delay(Duration::from_millis(300));
    let b_synced = b.svc.local().unwrap().unwrap().last_sync_ms;
    b.svc.sync().await.unwrap();
    let after = b.svc.local().unwrap().unwrap().last_sync_ms;
    assert_ne!(after, b_synced);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(b.svc.local().unwrap().unwrap().last_sync_ms, after);

    // A macro change syncs by itself too.
    let before = s.vault_writes();
    a.add_macro("Farm", 2);
    wait_until("the sync after a macro change", LIMIT, || {
        s.vault_writes() > before
    })
    .await;
    b.svc.sync().await.unwrap();
    assert_eq!(b.macro_names(), ["Farm"]);
}

// ------------------------------------------------------- settings (ADR-058)

fn profile_names(d: &Device) -> Vec<String> {
    let mut n: Vec<String> = d
        .automation
        .config()
        .profiles
        .into_iter()
        .map(|p| p.name)
        .collect();
    n.sort();
    n
}

fn favorites(d: &Device) -> Vec<String> {
    d.places
        .list("photos-acct")
        .unwrap()
        .favorites
        .into_iter()
        .map(|f| f.path)
        .collect()
}

/// A, signed up and enrolled, and B joined with the recovery key.
async fn two_devices(s: &Service) -> (Device, Device) {
    let a = device(s, "a");
    signed_up(s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    (a, b)
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_reach_another_device_which_takes_them_instead_of_its_defaults() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    // A's settings, chosen before sync was set up.
    let mut o = a.notes.config().settings;
    o.opacity = 60;
    o.width = 500;
    o.programs.push(crate::overlay::model::Program {
        id: String::new(),
        name: "Guild Wars 2".into(),
        process: "Gw2-64.exe".into(),
        title: None,
        show_overlay: true,
    });
    a.notes.save_settings(o).unwrap();
    let mut st = a.automation.config().settings;
    st.failsafe_corners = false;
    st.dashboard_countdown_ms = 1_000;
    a.automation.save_settings(st).unwrap();
    let farm = a.automation.create_profile("Farm", None).unwrap();
    a.places
        .set_favorite("photos-acct", "photos", "2026/", true)
        .unwrap();
    a.theme.set("dark");
    let rk = a.svc.set_up_sync().await.unwrap();

    // B starts with its own defaults: they do not overwrite A's.
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    b.svc.sync().await.unwrap();
    let ob = b.notes.config().settings;
    assert_eq!(ob.opacity, 60);
    assert_eq!(ob.programs.len(), 1);
    assert_eq!(ob.programs[0].name, "Guild Wars 2");
    assert_eq!(ob.width, 360, "the size a new overlay opens at stays B's");
    let sb = b.automation.config().settings;
    assert!(!sb.failsafe_corners);
    assert_eq!(sb.dashboard_countdown_ms, 1_000);
    assert_eq!(profile_names(&b), ["Default", "Farm"]);
    assert!(
        b.automation
            .config()
            .profiles
            .iter()
            .any(|p| p.id == farm.id)
    );
    assert_eq!(favorites(&b), ["2026/"]);
    assert_eq!(b.theme.get().as_deref(), Some("dark"));

    // And A keeps them; B's untouched "Default" never reaches A.
    a.svc.sync().await.unwrap();
    assert_eq!(a.notes.config().settings.opacity, 60);
    assert!(!a.automation.config().settings.failsafe_corners);
    assert_eq!(profile_names(&a), ["Default", "Farm"]);
    assert_eq!(a.theme.get().as_deref(), Some("dark"));
    assert_eq!(b.svc.status().await.sync_notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn setting_changes_and_deletions_follow_and_a_concurrent_change_keeps_the_vaults() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    // The test decides who syncs first: a sync started by a profile edit
    // 300 ms earlier would otherwise send B's theme before A's on a slow
    // machine.
    for d in [&a, &b] {
        d.svc.set_change_delay(std::time::Duration::from_secs(3600));
    }
    let farm = a.automation.create_profile("Farm", None).unwrap();
    a.places
        .set_favorite("photos-acct", "photos", "2026/", true)
        .unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(profile_names(&b), ["Default", "Farm"]);

    // A profile changed on B, then deleted on A, and a favorite removed.
    let mut p = b
        .automation
        .config()
        .profiles
        .into_iter()
        .find(|p| p.id == farm.id)
        .unwrap();
    p.name = "Farming".into();
    b.automation.save_profile(p).unwrap();
    b.places
        .set_favorite("photos-acct", "photos", "2026/", false)
        .unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(profile_names(&a), ["Default", "Farming"]);
    assert!(favorites(&a).is_empty());
    a.automation.delete_profile(&farm.id).unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(profile_names(&b), ["Default"]);

    // Both change the theme before syncing: the first to sync wins, and
    // no conflict copy is left for the user.
    a.theme.set("light");
    b.theme.set("system");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.theme.get().as_deref(), Some("light"));
    a.svc.sync().await.unwrap();
    assert_eq!(a.theme.get().as_deref(), Some("light"));
    assert!(b.svc.status().await.conflicts.is_empty());
}

/// A setting source with nothing to sync that, once armed, stops the
/// sync reading it until the test lets it go: after the vault was read,
/// before the sync ends.
#[derive(Default)]
struct Pause(
    std::sync::Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
);

impl Pause {
    /// Arms it: the first channel says the sync reached it, the second
    /// lets it go on.
    fn arm(&self) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (reached_tx, reached_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel();
        *self.0.lock().unwrap() = Some((reached_tx, go_rx));
        (reached_rx, go_tx)
    }
}

impl settings::SettingSource for Pause {
    fn kind(&self) -> &'static str {
        // No test syncs feature preferences: the kind is otherwise empty.
        "feature:"
    }

    fn export(&self) -> Result<BTreeMap<String, Value>, String> {
        let armed = self.0.lock().unwrap().take();
        if let Some((reached, go)) = armed {
            reached.send(()).unwrap();
            go.recv().unwrap();
        }
        Ok(BTreeMap::new())
    }

    fn apply(&self, _id: &str, _data: &Value) -> Result<(), String> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_written_while_another_device_syncs_with_nothing_to_send_is_not_undone() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let pause = Arc::new(Pause::default());
    a.svc
        .with_settings(Arc::clone(&pause) as Arc<dyn settings::SettingSource>);
    a.theme.set("dark");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.theme.get().as_deref(), Some("dark"));

    // A syncs with nothing to send; it has read the vault when B writes.
    let (reached, go) = pause.arm();
    let svc = Arc::clone(&a.svc);
    let syncing = tokio::spawn(async move { svc.sync().await });
    tokio::task::spawn_blocking(move || reached.recv().unwrap())
        .await
        .unwrap();
    b.theme.set("light");
    b.svc.sync().await.unwrap();
    go.send(()).unwrap();
    syncing.await.unwrap().unwrap();

    // A's next sync takes B's change; it does not send its old value back.
    a.svc.sync().await.unwrap();
    assert_eq!(a.theme.get().as_deref(), Some("light"));
    b.svc.sync().await.unwrap();
    assert_eq!(b.theme.get().as_deref(), Some("light"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_setting_this_device_cannot_take_is_held_and_not_offered_back() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    b.theme.set("light");
    b.svc.sync().await.unwrap();
    // A newer value B cannot take.
    a.svc.sync().await.unwrap();
    a.theme.set("dark");
    a.svc.sync().await.unwrap();
    b.theme.refuse.store(true, Ordering::SeqCst);
    b.svc.sync().await.unwrap();
    assert_eq!(b.theme.get().as_deref(), Some("light"));
    let notice = b.svc.status().await.sync_notice.unwrap();
    assert!(
        notice.contains("The theme could not be taken here"),
        "{notice}"
    );
    // B's own value is not sent back while it stands.
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(a.theme.get().as_deref(), Some("dark"));
    // Once the user changes it on B, B's choice syncs.
    b.theme.set("system");
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(a.theme.get().as_deref(), Some("system"));
}

// ------------------------------------------ per-computer state (ADR-058)

fn note_sets(d: &Device) -> BTreeMap<String, Vec<String>> {
    d.notes.synced_note_sets()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notes_each_program_keeps_open_reach_another_device() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let n1 = a.add_note("Builds", "x");
    let n2 = a.add_note("Raid plan", "y");
    let mut o = a.notes.config().settings;
    o.programs.push(crate::overlay::model::Program {
        id: String::new(),
        name: "Guild Wars 2".into(),
        process: "Gw2-64.exe".into(),
        title: None,
        show_overlay: true,
    });
    a.notes.save_settings(o).unwrap();
    // The general notes keep only the first open; the program both.
    a.notes.close_note(&n2).unwrap();
    let sets = note_sets(&a);
    assert_eq!(sets["general"], std::slice::from_ref(&n1));
    let program = sets.keys().find(|k| *k != "general").unwrap().clone();
    let mut both = vec![n1.clone(), n2.clone()];
    both.sort();
    assert_eq!(sets[&program], both);

    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(note_sets(&b), sets);
    assert_eq!(b.svc.status().await.sync_notice, None);

    // A tab closed on B follows to A.
    b.notes.close_note(&n1).unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert!(note_sets(&a)["general"].is_empty());
}

fn measurement(account: &str, at: i64, bytes: u64) -> crate::cloud::usage::Measurement {
    crate::cloud::usage::Measurement {
        account: account.into(),
        bucket: "my-photos".into(),
        measured_ms: at,
        bytes,
        complete: true,
        ..Default::default()
    }
}

fn history(d: &Device, account: &str) -> Vec<i64> {
    let mut v: Vec<i64> = d
        .usage
        .synced_history()
        .unwrap()
        .remove(account)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.measured_ms)
        .collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_histories_merge_across_devices() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let add = |d: &Device, m| {
        use crate::cloud::usage::UsageStore;
        crate::storage::SqliteUsageStore::open(&d._dir.path("usage.sqlite3"))
            .unwrap()
            .add(&m)
            .unwrap();
    };
    add(&a, measurement("photos", 1_000, 10));
    add(&a, measurement("photos", 2_000, 20));
    a.svc.sync().await.unwrap();
    // B measured once meanwhile, before it synced.
    add(&b, measurement("photos", 3_000, 30));
    b.svc.sync().await.unwrap();
    assert_eq!(history(&b, "photos"), [1_000, 2_000, 3_000]);
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(history(&a, "photos"), [1_000, 2_000, 3_000]);
    // Nothing more to write once both agree.
    let writes = s.vault_writes();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(s.vault_writes(), writes);
}

impl Device {
    fn collect(&self, coins: usize) {
        for _ in 0..coins {
            self.coins.collect_coin_now().unwrap();
        }
    }

    fn coins(&self) -> u64 {
        self.coins.status().balance
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn coins_are_the_accounts_sum_on_every_device_and_never_counted_twice() {
    let s = service().await;
    let a = device(&s, "a");
    // Collected before signing in: this computer's, then the account's.
    a.collect(1);
    signed_up(&s, &a).await;
    assert_eq!(a.coins(), 10, "kept until a sync takes it");
    let rk = a.svc.set_up_sync().await.unwrap();
    a.collect(1);
    assert_eq!(a.coins(), 20);
    let b = device(&s, "b");
    b.collect(3);
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (50, 50));
    // Both collect before either syncs: no coin is lost.
    a.collect(2);
    b.collect(1);
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (80, 80));
    // Nothing more to write once both agree.
    let writes = s.vault_writes();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(s.vault_writes(), writes);
    // Signed out, the account's Coins stay with the account; what B
    // collects meanwhile is B's until it signs in again (a new device id,
    // the same wallet: counted once).
    b.svc.sign_out().await.unwrap();
    assert_eq!(b.coins(), 0);
    b.collect(1);
    assert_eq!(b.coins(), 10);
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (90, 90));
    let wallets: BTreeSet<_> = vault_doc(&a)
        .records
        .into_iter()
        .filter(|(k, r)| k.starts_with("gold:") && !r.deleted)
        .map(|(_, r)| r.data["wallet"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(wallets.len(), 2, "one wallet per computer");
}

#[tokio::test(flavor = "multi_thread")]
async fn coins_stay_on_each_computer_until_its_date_unless_the_user_turned_on_syncing_everything() {
    let s = service().await;
    let (a, b) = (device(&s, "a"), device(&s, "b"));
    for d in [&a, &b] {
        d.coins.set_sync_from(i64::MAX);
    }
    signed_up(&s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.collect(2);
    b.collect(1);
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (20, 10), "each its own");
    assert!(
        !vault_doc(&a).records.keys().any(|k| k.starts_with("gold:")),
        "nothing about Coins is sent"
    );
    // From the date, the next syncs bring both together.
    for d in [&a, &b] {
        d.coins.set_sync_from(0);
    }
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (30, 30));
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_on_syncing_everything_brings_coins_before_its_date() {
    let s = service().await;
    let (a, b) = (device(&s, "a"), device(&s, "b"));
    for d in [&a, &b] {
        d.svc.set_sync_more_from(i64::MAX);
        d.coins.set_sync_from(i64::MAX);
    }
    signed_up(&s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.collect(2);
    b.collect(1);
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(
        (a.coins(), b.coins()),
        (20, 10),
        "not turned on: each its own"
    );
    assert!(!vault_doc(&a).records.keys().any(|k| k.starts_with("gold:")));
    assert!(!a.svc.sync_more_turned_on());
    // Turned on on A: A's wallet goes up, and B, told by the vault, sends
    // its own and takes A's.
    a.svc.accept_sync_more().await.unwrap();
    assert!(a.svc.sync_more_turned_on());
    b.svc.sync().await.unwrap();
    assert!(b.svc.sync_more_turned_on());
    a.svc.sync().await.unwrap();
    assert_eq!((a.coins(), b.coins()), (30, 30));
    assert!(vault_doc(&a).records.keys().any(|k| k.starts_with("gold:")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_sync_on_one_device_is_offered_on_the_other_and_goes_when_turned_off() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let config = crate::folder_sync::SyncConfig {
        id: "sync-1".into(),
        account: "photos".into(),
        bucket: "my-photos".into(),
        endpoint: "https://s3.example".into(),
        prefix: String::new(),
        path: "/home/someone/Pictures/Photos".into(),
        marker: "m".into(),
        paused: false,
        interval_minutes: 30,
        created_ms: 1,
        versioning: None,
        last_synced_ms: None,
    };
    crate::storage::SqliteSyncStore::open(&a._dir.path("folder-sync.sqlite3"))
        .unwrap()
        .save_config(&config.id, &serde_json::to_string(&config).unwrap())
        .unwrap();
    let a_syncs = crate::folder_sync::FolderSyncs::load(
        crate::storage::SqliteSyncStore::open(&a._dir.path("folder-sync.sqlite3")),
        Arc::clone(&a.accounts),
        None,
    );
    // A's service reads the syncs it now has (as after a restart).
    a.svc
        .with_settings(Arc::new(settings::FolderSyncSetups(Arc::clone(&a_syncs))));
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    let offered = b.syncs.overview().elsewhere;
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].folder_name, "Photos");
    assert_eq!(offered[0].device_name, "Desktop");
    assert_eq!(offered[0].interval_minutes, 30);
    assert_eq!(offered[0].account, "photos");
    // Never the path; and A is not offered its own sync.
    assert!(a.syncs.overview().elsewhere.is_empty());
    // B's own (empty) list does not delete A's record.
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.syncs.overview().elsewhere.len(), 1);
    // Turned off on A: no longer offered.
    crate::storage::SqliteSyncStore::open(&a._dir.path("folder-sync.sqlite3"))
        .unwrap()
        .remove_sync("sync-1")
        .unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert!(b.syncs.overview().elsewhere.is_empty());
}

fn backup_job(source: &str, destination: &str) -> crate::backup::model::JobConfig {
    use crate::backup::model::{JobConfig, Location, Retention};
    JobConfig {
        id: "photos".into(),
        name: "Photos".into(),
        source: Location {
            account: source.into(),
            bucket: "my-photos".into(),
            prefix: String::new(),
        },
        folders: None,
        destination: Location {
            account: destination.into(),
            bucket: "my-photos".into(),
            prefix: "sotyware/".into(),
        },
        interval_hours: 24,
        retention: Retention {
            keep_last: 7,
            keep_daily: 14,
            keep_weekly: 8,
        },
        suspicious_percent: crate::backup::model::DEFAULT_SUSPICIOUS_PERCENT,
    }
}

fn run(kind: &str, started: i64, snapshot: &str, passed: Option<bool>) -> crate::backup::RunRow {
    crate::backup::RunRow {
        id: 0,
        job_id: "photos".into(),
        kind: kind.into(),
        state: "completed".into(),
        started_ms: started,
        finished_ms: Some(started + 100),
        snapshot: Some(snapshot.into()),
        suspicious: false,
        passed,
        summary: None,
        error: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn backups_that_ran_on_one_device_count_on_the_other_and_older_ones_never_become_the_latest()
{
    use crate::backup::BackupStore;
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let src = a.add_storage_account("Source");
    let dst = a.add_storage_account("Destination");
    a.backups.save(&backup_job(&src, &dst)).unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.backups.jobs().unwrap().len(), 1);
    let now = crate::journal::now_ms();
    let health = |d: &Device| {
        let job = d.backups.job("photos").unwrap();
        d.backups.status(job, now).unwrap()
    };
    assert_eq!(health(&b).health, crate::backup::model::Health::NeverRun);

    // A backs up and verifies.
    let mut store =
        crate::storage::SqliteBackupStore::open(&a._dir.path("backup.sqlite3")).unwrap();
    store
        .add_run(&run("backup", now - 10_000, "s1", None))
        .unwrap();
    store
        .add_run(&run("verify", now - 9_000, "s1", Some(true)))
        .unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    let st = health(&b);
    assert_eq!(st.health, crate::backup::model::Health::Healthy);
    assert_eq!(
        st.last_backup.unwrap().device_name.as_deref(),
        Some("Desktop")
    );
    assert_eq!(st.last_snapshot.as_deref(), Some("s1"));
    // Not sent back as B's, nor recorded twice.
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(health(&a).last_backup.unwrap().device_name, None);
    let b_store =
        || crate::storage::SqliteBackupStore::open(&b._dir.path("backup.sqlite3")).unwrap();
    assert_eq!(b_store().runs("photos", 50).unwrap().len(), 2);

    // B then backs up itself; a run A made earlier but synced later is
    // not taken for the latest.
    b_store()
        .add_run(&run("backup", now - 1_000, "s2", None))
        .unwrap();
    store
        .add_run(&run("backup", now - 5_000, "s0", None))
        .unwrap();
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    let st = health(&b);
    assert_eq!(st.last_snapshot.as_deref(), Some("s2"));
    assert_eq!(st.last_backup.unwrap().device_name, None);
    // A takes B's newer run as its latest.
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(health(&a).last_snapshot.as_deref(), Some("s2"));
    assert_eq!(
        health(&a).last_backup.unwrap().device_name.as_deref(),
        Some("Laptop")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_job_is_kept_until_its_accounts_are_here_never_deleted() {
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let src = a.add_storage_account("Source");
    // The destination account is not there yet (on any computer).
    a.backups.save(&backup_job(&src, "later")).unwrap();
    a.svc.sync().await.unwrap();
    for _ in 0..2 {
        b.svc.sync().await.unwrap();
        a.svc.sync().await.unwrap();
    }
    assert!(b.backups.jobs().unwrap().is_empty(), "not usable on B yet");
    assert_eq!(a.backups.jobs().unwrap().len(), 1, "and not deleted by B");
    // Once the account exists, B takes the job.
    assert_eq!(a.add_storage_account("Later"), "later");
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.backups.jobs().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_of_folders_stays_on_its_computer_and_no_synced_job_replaces_it() {
    use crate::backup::model::{FolderRoot, FolderSource, Location, Preset};
    let s = service().await;
    let (a, b) = two_devices(&s).await;
    let src = a.add_storage_account("Source");
    let dst = a.add_storage_account("Destination");
    // A's bucket backup "photos"; B's Guild Wars 2 backup with the same id.
    a.backups.save(&backup_job(&src, &dst)).unwrap();
    let path = if cfg!(windows) {
        r"C:\Games\GW2"
    } else {
        "/games/gw2"
    };
    let folders = crate::backup::model::JobConfig {
        source: Location::default(),
        folders: Some(FolderSource {
            preset: Preset::GuildWars2 {
                keybinds: true,
                graphics: true,
                screenshots: false,
                after_game_closes: true,
            },
            roots: vec![FolderRoot {
                name: "install".into(),
                path: path.into(),
                required: true,
            }],
        }),
        interval_hours: 0,
        ..backup_job(&src, &dst)
    };
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    b.backups.save(&folders).unwrap();
    for _ in 0..2 {
        b.svc.sync().await.unwrap();
        a.svc.sync().await.unwrap();
    }
    assert_eq!(b.backups.job("photos").unwrap(), folders, "kept on B");
    let on_a = a.backups.job("photos").unwrap();
    assert!(on_a.folders.is_none(), "A's job is not replaced by B's");
    assert!(
        !format!("{:?}", vault_doc(&a)).contains(path),
        "no path in the vault"
    );
}

// ------------------------------------- before 2027-01-02 (ADR-060)

fn vault_doc(d: &Device) -> Doc {
    let ak = d.svc.account_key().unwrap().unwrap();
    let state = d.svc.local().unwrap().unwrap();
    decrypt_doc(&ak, &state.account_id, &state.base_envelope.unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn before_the_date_only_storage_accounts_and_backups_sync_until_the_user_turns_on_the_rest() {
    let s = service().await;
    let a = device(&s, "a");
    a.svc.set_sync_more_from(i64::MAX);
    signed_up(&s, &a).await;
    a.add_note("Raid plan", "stack on the tank");
    a.add_macro("Farm route", 100);
    let mut o = a.notes.config().settings;
    o.opacity = 60;
    a.notes.save_settings(o).unwrap();
    a.add_storage_account("Photos");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.set_sync_more_from(i64::MAX);
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();

    // Only what older versions sync, in the vault older versions read.
    assert_eq!(b.labels(), ["Photos"]);
    assert!(b.notes().is_empty());
    assert!(b.macro_names().is_empty());
    assert_ne!(b.notes.config().settings.opacity, 60);
    assert_eq!(s.item_count(), 0, "no note or macro stored at the service");
    let doc = vault_doc(&a);
    assert_eq!(doc.format, vault::DOC_FORMAT);
    assert!(
        doc.records
            .keys()
            .all(|k| k.starts_with("storage-account:")),
        "{:?}",
        doc.records.keys()
    );
    assert!(!a.svc.status().await.sync_more);
    assert!(!b.svc.status().await.sync_more);

    // The user turns it on on A: A's notes, macros and settings go up, and
    // B, told by the vault, takes them and offers its own.
    a.svc.accept_sync_more().await.unwrap();
    assert!(a.svc.status().await.sync_more);
    assert!(s.item_count() > 0);
    b.svc.sync().await.unwrap();
    assert!(b.svc.status().await.sync_more);
    assert_eq!(b.notes(), a.notes());
    assert_eq!(b.macro_names(), ["Farm route"]);
    assert_eq!(b.notes.config().settings.opacity, 60);
    assert_eq!(vault_doc(&b).format, vault::DOC_FORMAT_V2);
    b.add_note("From the laptop", "x");
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert!(a.notes().iter().any(|n| n.0 == "From the laptop"));
    // The record stays: nothing turns it off again.
    for d in [&a, &b] {
        d.svc.sync().await.unwrap();
        assert!(
            vault_doc(d)
                .records
                .get(SYNC_MORE_KEY)
                .is_some_and(|r| !r.deleted)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn from_the_date_everything_syncs_without_being_turned_on() {
    let s = service().await;
    let a = device(&s, "a");
    // The date has passed (the fixture's default is 0; an explicit past time
    // here).
    a.svc.set_sync_more_from(1);
    signed_up(&s, &a).await;
    a.add_note("Raid plan", "x");
    let rk = a.svc.set_up_sync().await.unwrap();
    assert!(a.svc.status().await.sync_more);
    let b = device(&s, "b");
    b.svc.set_sync_more_from(1);
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    assert_eq!(b.notes(), a.notes());
    assert!(!vault_doc(&b).records.contains_key(SYNC_MORE_KEY));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calendar_link_is_the_accounts_and_unlinking_on_one_computer_unlinks_all() {
    let s = service().await;
    let (a, b) = (device(&s, "a"), device(&s, "b"));
    signed_up(&s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    a.calendar.set_link(Some(crate::calendar::Link {
        refresh: zeroize::Zeroizing::new("rt-a".into()),
        email: "a@example.com".into(),
        linked_at_ms: 1,
    }));
    a.svc.sync().await.unwrap();
    let doc = vault_doc(&a);
    let rec = &doc.records["calendar-link:google"];
    assert_eq!(
        rec.data["refreshToken"], "rt-a",
        "inside the encrypted vault"
    );
    // B joins the account: the same calendar, without linking.
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.calendar.status().email.as_deref(), Some("a@example.com"));
    // Unlinked on B: gone on A at its next sync.
    b.calendar.unlink().await.unwrap();
    b.svc.sync().await.unwrap();
    a.svc.sync().await.unwrap();
    assert_eq!(a.calendar.status().email, None);
    assert!(
        vault_doc(&a)
            .records
            .get("calendar-link:google")
            .is_none_or(|r| r.deleted)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calendar_link_stays_on_its_computer_until_its_date_unless_the_user_turned_on_syncing_everything()
 {
    let s = service().await;
    let (a, b) = (device(&s, "a"), device(&s, "b"));
    for d in [&a, &b] {
        d.calendar.set_sync_from(i64::MAX);
    }
    signed_up(&s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.calendar.set_link(Some(crate::calendar::Link {
        refresh: zeroize::Zeroizing::new("rt-a".into()),
        email: "a@example.com".into(),
        linked_at_ms: 1,
    }));
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.calendar.status().email, None);
    assert!(
        !vault_doc(&a)
            .records
            .keys()
            .any(|k| k.starts_with("calendar-link:")),
        "nothing about the calendar is sent"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_on_syncing_everything_brings_the_calendar_link_before_its_date() {
    let s = service().await;
    let (a, b) = (device(&s, "a"), device(&s, "b"));
    for d in [&a, &b] {
        d.svc.set_sync_more_from(i64::MAX);
        d.calendar.set_sync_from(i64::MAX);
    }
    signed_up(&s, &a).await;
    let rk = a.svc.set_up_sync().await.unwrap();
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    a.calendar.set_link(Some(crate::calendar::Link {
        refresh: zeroize::Zeroizing::new("rt-a".into()),
        email: "a@example.com".into(),
        linked_at_ms: 1,
    }));
    a.svc.sync().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.calendar.status().email, None, "not turned on");
    a.svc.accept_sync_more().await.unwrap();
    b.svc.sync().await.unwrap();
    assert_eq!(b.calendar.status().email.as_deref(), Some("a@example.com"));
}

// ------------------------------------------------- the user's own server

/// The service's API with its own TLS, as on a NAS (ADR-080): its URL and
/// fingerprint.
async fn over_tls(
    dir: &TempDir,
    state: Arc<sotyware_server::AppState>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> OwnServer {
    let identity = sotyware_server::tls::Identity::load_or_create(&dir.path("tls")).unwrap();
    let fingerprint = client::parse_fingerprint(&identity.fingerprint_text()).unwrap();
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}", tcp.local_addr().unwrap());
    tokio::spawn(async move {
        sotyware_server::serve::run(state, tcp, Some(&identity), stop)
            .await
            .unwrap();
    });
    OwnServer {
        url,
        fingerprint: Some(fingerprint),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_in_computer_moves_to_its_own_server_with_the_same_database() {
    let s = service().await;
    let a = device(&s, "own");
    signed_up(&s, &a).await;
    a.svc.set_up_sync().await.unwrap();
    assert!(!a.svc.status().await.own_server);
    let own = over_tls(&s.dir, Arc::clone(&s.state), std::future::pending()).await;

    // Another certificate than the one entered: nothing is sent, nothing
    // changes.
    let wrong = OwnServer {
        fingerprint: Some([7; 32]),
        ..own.clone()
    };
    let e = a.svc.use_server(Some(wrong)).await.unwrap_err();
    assert!(e.message.contains("another fingerprint"), "{}", e.message);
    // Without a fingerprint, a self-made certificate is not trusted.
    let unpinned = OwnServer {
        fingerprint: None,
        ..own.clone()
    };
    assert!(a.svc.use_server(Some(unpinned)).await.is_err());
    // A server that never saw this computer.
    let stranger = service().await;
    let other = over_tls(
        &stranger.dir,
        Arc::clone(&stranger.state),
        std::future::pending(),
    )
    .await;
    let e = a.svc.use_server(Some(other.clone())).await.unwrap_err();
    assert!(e.message.contains("sign out first"), "{}", e.message);
    a.svc.sync().await.unwrap();
    assert!(!a.svc.status().await.own_server);

    a.svc.use_server(Some(own.clone())).await.unwrap();
    let st = a.svc.status().await;
    assert!(st.own_server && st.signed_in);
    assert_eq!(st.service.as_deref(), Some(own.url.as_str()));
    assert_eq!(st.vault_access, "enrolled");
    a.svc.sync().await.unwrap();

    // Kept over a restart and a sign-out; back to the default on request.
    let open = || SqliteAccountState::open(&a._dir.path("account.sqlite3")).unwrap();
    let again = AccountService::new(
        Some(s.url.clone()),
        Arc::clone(&a.secrets) as Arc<dyn SecretStore>,
        Ok(Box::new(open())),
        Arc::clone(&a.accounts),
    );
    again.sync().await.unwrap();
    again.sign_out().await.unwrap();
    assert!(again.status().await.own_server);
    again.use_server(Some(other)).await.unwrap();
    again.use_server(None).await.unwrap();
    assert_eq!(
        again.status().await.service.as_deref(),
        Some(s.url.as_str())
    );
    assert_eq!(open().load_server().unwrap(), None);

    // A choice that cannot be read leads nowhere, not to the default.
    open().save_server(Some("{")).unwrap();
    let broken = AccountService::new(
        Some(s.url.clone()),
        Arc::clone(&a.secrets) as Arc<dyn SecretStore>,
        Ok(Box::new(open())),
        Arc::clone(&a.accounts),
    );
    let st = broken.status().await;
    assert!(!st.configured && st.storage_error.is_some());
}

/// A published release whose server package is `package`, signed by a key
/// made here: the update source and the key.
async fn server_release(version: &str, package: &'static [u8]) -> (Arc<Updates>, String) {
    let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let key = B64.encode(keys.pk.to_box().unwrap().to_string());
    let sign = |data: &[u8]| {
        minisign::sign(None, &keys.sk, data, Some("test"), None)
            .unwrap()
            .to_string()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let sha: String = <sha2::Sha256 as sha2::Digest>::digest(package)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let manifest = json!({
        "format": "sotyware-update", "formatVersion": 1, "channel": "stable", "version": version,
        "platforms": { crate::updates::SERVER_TARGET: {
            "url": format!("{base}/server"), "signature": sign(package), "sha256": sha,
        } },
    })
    .to_string();
    let signature = sign(manifest.as_bytes());
    let app = axum::Router::new()
        .route(
            "/latest.json",
            axum::routing::get(move || async move { manifest }),
        )
        .route(
            "/latest.json.sig",
            axum::routing::get(move || async move { signature }),
        )
        .route(
            "/server",
            axum::routing::get(move || async move { package }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let source = crate::updates::Source {
        manifest_url: format!("{base}/latest.json"),
        pubkey: key.clone(),
        channel: "stable".into(),
    };
    let state = Err(StoreError::new("no state in this test"));
    (Updates::new(Some(source), state), key)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_administrator_updates_the_server_from_the_app() {
    let (updates, key) = server_release("99.0.0", b"the new server").await;
    let dir = TempDir::new("account-own-update");
    let store = sotyware_server::release::Store {
        dir: dir.path("releases"),
        key,
    };
    let state = sotyware_server::AppState::new(
        sotyware_server::db::open(&dir.path("server.sqlite3")).unwrap(),
        sotyware_server::Config {
            cost: sotyware_server::security::Cost::TEST,
            admin_email: Some(EMAIL.to_lowercase()),
            updates: Some(store.clone()),
            ..sotyware_server::Config::default()
        },
    );
    // Once told to restart, the service says it is the new version, as the
    // supervisor would have started it (server/tests/nas.rs).
    let updated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (told, says) = (Arc::clone(&state), Arc::clone(&updated));
    tokio::spawn(async move {
        told.restart.notified().await;
        says.store(true, Ordering::SeqCst);
    });
    let real = sotyware_server::api::router(Arc::clone(&state));
    let info = move || {
        let v = if updated.load(Ordering::SeqCst) {
            "99.0.0"
        } else {
            "0.1.0"
        };
        async move { axum::Json(json!({ "version": v, "admin": true, "updatable": true })) }
    };
    let app = axum::Router::new()
        .route("/v1/server", axum::routing::get(info))
        .fallback_service(real);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let s = Service {
        url: format!("http://{}", listener.local_addr().unwrap()),
        state,
        offset: Arc::new(AtomicI64::new(0)),
        dir,
    };
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let a = device(&s, "admin");
    signed_up(&s, &a).await;

    let before = a.svc.server_info(&updates).await.unwrap().unwrap();
    assert_eq!(before.version, "0.1.0");
    assert!(before.can_update && before.check_error.is_none());
    assert_eq!(before.available.as_deref(), Some("99.0.0"));
    assert_eq!(
        a.svc
            .update_server(&updates)
            .await
            .as_deref()
            .map_err(|e| e.message.clone()),
        Ok("99.0.0")
    );
    // The server verified and kept exactly the released package.
    let kept = store.newest(&semver::Version::new(1, 0, 0)).unwrap();
    assert_eq!(std::fs::read(&kept.binary).unwrap(), b"the new server");
    let after = a.svc.server_info(&updates).await.unwrap().unwrap();
    assert_eq!(after.available, None);
}
