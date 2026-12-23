//! The service as the NAS container runs it (ADR-080): the real binary
//! under `supervise`, updated over HTTP with releases signed by a key made
//! in the test, and its own TLS. Unix only: the packages are scripts.
#![cfg(unix)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sotyware_server::release::{Store, TARGET, verify};
use sotyware_server::tls::{Identity, healthy};
use sotyware_server::{backup_now, db, now_ms, security, version};

const SERVER: &str = env!("CARGO_BIN_EXE_sotyware-server");

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("sotyware-nas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Keys(minisign::KeyPair);

impl Keys {
    fn new() -> Self {
        Self(minisign::KeyPair::generate_unencrypted_keypair().unwrap())
    }
    fn public(&self) -> String {
        B64.encode(self.0.pk.to_box().unwrap().to_string())
    }
    fn sign(&self, data: &[u8]) -> String {
        minisign::sign(None, &self.0.sk, data, Some("test"), None)
            .unwrap()
            .to_string()
    }
}

fn manifest(version: &str, target: &str, package: &[u8]) -> Vec<u8> {
    let sha: String = Sha256::digest(package)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    json!({
        "format": "sotyware-update", "formatVersion": 1, "channel": "stable", "version": version,
        "platforms": { target: { "url": "https://x.invalid/p", "signature": "s", "sha256": sha } },
    })
    .to_string()
    .into_bytes()
}

#[test]
fn only_a_signed_matching_newer_server_package_is_installed() {
    let dir = Dir::new("verify");
    let (k, other) = (Keys::new(), Keys::new());
    let store = Store {
        dir: dir.0.join("releases"),
        key: k.public(),
    };
    let m = manifest("2.0.0", TARGET, b"package");
    let sig = k.sign(&m);
    let one: semver::Version = "1.0.0".parse().unwrap();
    let two: semver::Version = "2.0.0".parse().unwrap();

    let refused = |m: &[u8], sig: &str, p: &[u8], running: &semver::Version| {
        store.install(m, sig, p, running).unwrap_err()
    };
    assert!(refused(&m, &other.sign(&m), b"package", &one).contains("not signed"));
    let changed = manifest("3.0.0", TARGET, b"package");
    assert!(refused(&changed, &sig, b"package", &one).contains("not signed"));
    assert!(refused(&m, &sig, b"another", &one).contains("does not match"));
    assert!(refused(&m, &sig, b"package", &two).contains("not newer"));
    let desktop = manifest("2.0.0", "linux-x86_64-deb", b"package");
    assert!(refused(&desktop, &k.sign(&desktop), b"package", &one).contains("no package"));
    assert_eq!(store.newest(&one), None);

    assert_eq!(store.install(&m, &sig, b"package", &one), Ok(two.clone()));
    let found = store.newest(&one).unwrap();
    assert!(found.version == two && !found.proven);
    // An older or equal image does not matter; a changed file never runs.
    assert_eq!(store.newest(&two), None);
    std::fs::write(&found.binary, b"changed").unwrap();
    assert_eq!(store.newest(&one), None);
}

#[test]
fn the_compiled_in_key_verifies_nothing_signed_by_another() {
    let m = manifest("9.0.0", TARGET, b"p");
    let key = sotyware_server::release::production_key().expect("a release key");
    assert!(
        verify(&m, &Keys::new().sign(&m), b"p", &key)
            .unwrap_err()
            .contains("not signed")
    );
}

#[test]
fn the_certificate_stays_the_same_and_a_damaged_one_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("identity");
    let tls = dir.0.join("tls");
    let first = Identity::load_or_create(&tls).unwrap().fingerprint_text();
    assert_eq!(
        Identity::load_or_create(&tls).unwrap().fingerprint_text(),
        first
    );
    assert_eq!(first.len(), 16 * 4 + 15);
    let file = tls.join("identity.json");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::write(&file, b"x").unwrap();
    assert!(Identity::load_or_create(&tls).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"x");
}

#[test]
fn backups_are_complete_and_only_the_newest_stay() {
    let dir = Dir::new("backup");
    let (live, to) = (dir.0.join("db.sqlite3"), dir.0.join("backups"));
    drop(db::open(&live).unwrap());
    std::fs::create_dir_all(&to).unwrap();
    for i in 0..20 {
        std::fs::write(to.join(format!("server-old{i:02}.sqlite3")), b"").unwrap();
    }
    backup_now(&live, &to).unwrap();
    let left: Vec<_> = std::fs::read_dir(&to).unwrap().flatten().collect();
    assert_eq!(left.len(), sotyware_server::BACKUPS_KEPT);
    let newest = left
        .iter()
        .find(|e| !e.file_name().to_string_lossy().contains("old"))
        .unwrap();
    db::open(&newest.path()).unwrap();
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg(self.0.id().to_string()).status();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn command(dir: &Path, port: u16, key: &str) -> Command {
    let mut c = Command::new(SERVER);
    c.env("SOTYWARE_SERVER_DB", dir.join("server.sqlite3"))
        .env("SOTYWARE_SERVER_ADDR", format!("127.0.0.1:{port}"))
        .env("SOTYWARE_SERVER_RELEASES_DIR", dir.join("releases"))
        .env("SOTYWARE_SERVER_BACKUP_DIR", dir.join("backups"))
        .env("SOTYWARE_SERVER_ADMIN_EMAIL", "Admin@Example.org")
        .env("SOTYWARE_UPDATE_PUBKEY", key);
    c
}

fn http(port: u16, method: &str, path: &str, token: &str, body: &str) -> Option<(u16, Value)> {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    let mut answer = String::new();
    s.read_to_string(&mut answer).ok()?;
    let status = answer.split(' ').nth(1)?.parse().ok()?;
    let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
    Some((status, serde_json::from_str(body).unwrap_or(Value::Null)))
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// An account with a session, as its access token.
fn account(db_path: &Path, email: &str) -> String {
    let c = db::open(db_path).unwrap();
    let (now, id, token) = (now_ms(), security::id(), security::token());
    db::insert_account(&c, &id, email, "x", now).unwrap();
    db::set_verified(&c, &id).unwrap();
    let device = db::Device {
        id: security::id(),
        account_id: id.clone(),
        name: "PC".into(),
        platform: "linux".into(),
        public_key: "k".into(),
        state: "enrolled".into(),
        wrap: None,
        created_ms: now,
        last_seen_ms: now,
    };
    db::insert_device(&c, &device).unwrap();
    db::insert_session(
        &c,
        &security::id(),
        &id,
        &device.id,
        "family",
        &security::digest(&token),
        now + 600_000,
        &security::digest(&security::token()),
        now + 600_000,
        now,
    )
    .unwrap();
    token
}

#[test]
fn the_administrator_updates_the_service_and_a_broken_release_rolls_back() {
    let dir = Dir::new("update");
    let (k, port) = (Keys::new(), free_port());
    let live = dir.0.join("server.sqlite3");
    let admin = account(&live, "admin@example.org");
    let user = account(&live, "user@example.org");
    let _running = Running(
        command(&dir.0, port, &k.public())
            .arg("supervise")
            .spawn()
            .unwrap(),
    );
    let up = || http(port, "GET", "/healthz", "", "").is_some_and(|(s, _)| s == 200);
    wait_for("the first start", up);

    let info = |token: &str| http(port, "GET", "/v1/server", token, "").unwrap();
    let (s, v) = info(&admin);
    assert_eq!(
        (s, &v["admin"], &v["updatable"]),
        (200, &json!(true), &json!(true))
    );
    assert_eq!(v["version"], version().to_string());
    assert_eq!(info(&user).1["admin"], json!(false));
    assert_eq!(info("nobody").0, 401);

    let send = |token: &str, version: &str, package: &str| {
        let m = manifest(version, TARGET, package.as_bytes());
        let body = json!({
            "manifest": B64.encode(&m), "signature": k.sign(&m), "package": B64.encode(package),
        });
        http(port, "POST", "/v1/server/update", token, &body.to_string()).unwrap()
    };
    // The new version leaves a sign that it ran, then is the real service.
    let ran = dir.0.join("ran");
    let good = format!(
        "#!/bin/sh\necho x >> '{}'\nexec '{SERVER}' \"$@\"\n",
        ran.display()
    );
    assert_eq!(send(&user, "98.0.0", &good).0, 403);
    assert_eq!(send(&admin, "0.0.1", &good).0, 400);
    assert_eq!(
        send(&admin, "98.0.0", &good),
        (202, json!({ "version": "98.0.0" }))
    );
    let kept = dir.0.join("backups/before-update-98.0.0.sqlite3");
    wait_for("the update to be accepted", || kept.exists());
    assert!(ran.exists() && up());

    // One that destroys the database and does not start.
    let bad = "#!/bin/sh\necho broken > \"$SOTYWARE_SERVER_DB\"\nexit 1\n";
    assert_eq!(send(&admin, "99.0.0", bad).0, 202);
    let failed = dir.0.join("releases/99.0.0/failed");
    wait_for("the roll back", || failed.exists() && up());
    assert_eq!(
        info(&admin).0,
        200,
        "the database is back, with its sessions"
    );
    assert_eq!(std::fs::read_to_string(&ran).unwrap().lines().count(), 2);
}

#[test]
fn the_service_answers_over_its_own_tls_and_only_to_its_fingerprint() {
    let dir = Dir::new("tls");
    let port = free_port();
    let tls = dir.0.join("tls");
    let with_tls = |arg: &str| {
        let mut c = command(&dir.0, port, "unused");
        c.env("SOTYWARE_SERVER_TLS_DIR", &tls).arg(arg);
        c
    };
    let shown = with_tls("fingerprint").output().unwrap().stdout;
    let mine = Identity::load_or_create(&tls).unwrap();
    assert_eq!(
        String::from_utf8(shown).unwrap().trim(),
        mine.fingerprint_text()
    );
    let _running = Running(with_tls("serve").spawn().unwrap());
    wait_for("healthy over TLS", || {
        with_tls("health").output().unwrap().status.success()
    });
    let other = Identity::load_or_create(&dir.0.join("other")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    assert!(rt.block_on(healthy(port, Some(&mine))));
    assert!(!rt.block_on(healthy(port, Some(&other))));
    assert!(!rt.block_on(healthy(port, None)));
}

#[test]
fn a_backup_is_restored_from_standard_input() {
    let dir = Dir::new("stdin");
    let from = dir.0.join("from.sqlite3");
    account(&from, "moved@example.org");
    let copy = dir.0.join("copy.sqlite3");
    db::backup(&rusqlite::Connection::open(&from).unwrap(), &copy).unwrap();
    let restore = |bytes: &[u8]| {
        let mut c = command(&dir.0, 1, "unused")
            .args(["restore", "-"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(bytes).unwrap();
        c.wait().unwrap().success()
    };
    let live = dir.0.join("server.sqlite3");
    assert!(!restore(b"") && !live.exists());
    assert!(!restore(b"not a database") && !live.exists());
    assert!(restore(&std::fs::read(&copy).unwrap()));
    let c = db::open(&live).unwrap();
    assert!(
        db::account_by_email(&c, "moved@example.org")
            .unwrap()
            .is_some()
    );
}
