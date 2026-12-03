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
    svc.with_settings(Arc::new(settings::AutoclickerProfiles(Arc::clone(
        &automation,
    ))));
    svc.with_settings(Arc::new(settings::AutoclickerSettings(Arc::clone(
        &automation,
    ))));
    svc.with_settings(Arc::new(ThemeSource(Arc::clone(&theme))));
    svc.with_settings(Arc::new(settings::Favorites(Arc::clone(&places))));
    // As in `run()`: the user's changes start a sync shortly after.
    svc.set_change_delay(std::time::Duration::from_millis(300));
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
    a.svc.sign_in(EMAIL, PW, "Desktop").await.unwrap();
    a.svc.delete(PW).await.unwrap();
    assert!(!a.svc.status().await.signed_in);
    assert_eq!(a.labels(), ["Photos"]);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_change_syncs_by_itself_shortly_after_once_for_a_burst() {
    let s = service().await;
    let a = device(&s, "a");
    signed_up(&s, &a).await;
    let id = a.add_note("Raid plan", "v1");
    let rk = a.svc.set_up_sync().await.unwrap();
    let b = device(&s, "b");
    b.svc.sign_in(EMAIL, PW, "Laptop").await.unwrap();
    b.svc.unlock(&rk).await.unwrap();
    // Let the syncs the setup's own changes asked for pass.
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    let before = s.vault_writes();
    let b_synced = b.svc.local().unwrap().unwrap().last_sync_ms;

    // Typing: several autosaves in a row, then nothing.
    for body in ["v2", "v2 and", "v2 and more"] {
        a.edit_note(&id, "Raid plan", body);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let mut waited = 0;
    while s.vault_writes() == before && waited < 50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        waited += 1;
    }
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert_eq!(s.vault_writes(), before + 1, "one sync for the burst");
    b.svc.sync().await.unwrap();
    assert_eq!(b.notes()[0].1, "v2 and more");

    // What a sync wrote is not a change of the user's: no sync follows.
    let after = b.svc.local().unwrap().unwrap().last_sync_ms;
    assert_ne!(after, b_synced);
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    assert_eq!(b.svc.local().unwrap().unwrap().last_sync_ms, after);

    // A macro change syncs by itself too.
    a.add_macro("Farm", 2);
    let mut waited = 0;
    while s.vault_writes() == before + 1 && waited < 50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        waited += 1;
    }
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
