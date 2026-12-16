//! The service's SQLite database: schema migrations (append only, version in
//! `PRAGMA user_version`), and every query. Nothing here ever holds a
//! plaintext secret: passwords are Argon2id hashes, tokens and codes are
//! SHA-256 hashes, the vault and key wraps are client-side ciphertext.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// Schema steps: entry `n` takes the database from version `n` to `n + 1`.
/// Append only; never edit a released entry.
pub const MIGRATIONS: &[&str] = &[
    // 1: accounts, codes, devices, sessions, enrollments, audit, outbox.
    "CREATE TABLE accounts (
        id TEXT PRIMARY KEY NOT NULL,
        email TEXT NOT NULL UNIQUE,
        password_hash TEXT NOT NULL,
        verified INTEGER NOT NULL DEFAULT 0 CHECK (verified IN (0, 1)),
        created_ms INTEGER NOT NULL,
        failed_logins INTEGER NOT NULL DEFAULT 0,
        locked_until_ms INTEGER NOT NULL DEFAULT 0,
        recovery_wrap TEXT,
        key_proof_hash TEXT,
        vault TEXT,
        vault_revision INTEGER NOT NULL DEFAULT 0,
        vault_updated_ms INTEGER,
        vault_updated_by TEXT
    ) STRICT;
    CREATE TABLE codes (
        email TEXT NOT NULL,
        purpose TEXT NOT NULL CHECK (purpose IN ('verify', 'reset')),
        code_hash TEXT NOT NULL,
        expires_ms INTEGER NOT NULL,
        attempts INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (email, purpose)
    ) STRICT;
    CREATE TABLE devices (
        id TEXT PRIMARY KEY NOT NULL,
        account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        platform TEXT NOT NULL,
        public_key TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('pending', 'enrolled', 'revoked')),
        wrap TEXT,
        created_ms INTEGER NOT NULL,
        last_seen_ms INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE sessions (
        id TEXT PRIMARY KEY NOT NULL,
        account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
        device_id TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
        family TEXT NOT NULL,
        access_hash TEXT NOT NULL UNIQUE,
        access_expires_ms INTEGER NOT NULL,
        refresh_hash TEXT NOT NULL UNIQUE,
        refresh_expires_ms INTEGER NOT NULL,
        used INTEGER NOT NULL DEFAULT 0 CHECK (used IN (0, 1)),
        revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0, 1)),
        created_ms INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX sessions_by_family ON sessions (family);
    CREATE TABLE enrollments (
        id TEXT PRIMARY KEY NOT NULL,
        account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
        device_id TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
        state TEXT NOT NULL CHECK (state IN ('pending', 'approved', 'rejected')),
        sealed_key TEXT,
        created_ms INTEGER NOT NULL,
        expires_ms INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE audit (
        id INTEGER PRIMARY KEY,
        at_ms INTEGER NOT NULL,
        account_id TEXT,
        device_id TEXT,
        event TEXT NOT NULL
    ) STRICT;
    CREATE TABLE outbox (
        id INTEGER PRIMARY KEY,
        at_ms INTEGER NOT NULL,
        to_email TEXT NOT NULL,
        subject TEXT NOT NULL,
        body TEXT NOT NULL
    ) STRICT;",
    // 2: delivery of the outbox through SMTP (src/mail.rs): failed attempts
    // and when the next one is due. A sent mail is deleted.
    "ALTER TABLE outbox ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE outbox ADD COLUMN next_ms INTEGER NOT NULL DEFAULT 0;",
    // 3: sync items (ADR-056): opaque, immutable client-side ciphertext the
    // vault refers to (note texts, macros), removed with their account.
    "CREATE TABLE items (
        account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
        id TEXT NOT NULL,
        envelope TEXT NOT NULL,
        size INTEGER NOT NULL,
        created_ms INTEGER NOT NULL,
        PRIMARY KEY (account_id, id)
    ) STRICT;",
    // 4: a deletion the user asked for is carried out at this time, by the
    // hourly purge (ADR-069); NULL while none is pending.
    "ALTER TABLE accounts ADD COLUMN deletion_due_ms INTEGER;",
];

/// Opens (creating it if needed) the database, checks it and migrates it. A
/// database from a newer service is refused, never touched.
pub fn open(path: &Path) -> Result<Connection, String> {
    let mut conn = Connection::open(path).map_err(|e| format!("cannot open the database: {e}"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(|e| e.to_string())?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| e.to_string())?;
    // Deleted rows (a deleted account's email, wraps and vault; used codes)
    // are overwritten on disk, not left in free pages.
    conn.pragma_update(None, "secure_delete", true)
        .map_err(|e| e.to_string())?;
    let ok: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| format!("cannot read the database: {e}"))?;
    if ok != "ok" {
        return Err(format!("the database is damaged: {ok}"));
    }
    migrate(&mut conn)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<(), String> {
    let target = MIGRATIONS.len() as i64;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let current: i64 = tx
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if current > target {
        return Err(format!(
            "schema version {current} is newer than this service supports ({target})"
        ));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        tx.execute_batch(sql)
            .map_err(|e| format!("schema update to version {}: {e}", i + 1))?;
    }
    tx.pragma_update(None, "user_version", target)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Writes a consistent copy of the live database to `to` (SQLite's online
/// backup), which must not exist yet.
pub fn backup(conn: &Connection, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    let mut dest = Connection::open(to).map_err(|e| e.to_string())?;
    let b = rusqlite::backup::Backup::new(conn, &mut dest).map_err(|e| e.to_string())?;
    b.run_to_completion(256, std::time::Duration::from_millis(10), None)
        .map_err(|e| e.to_string())?;
    drop(b);
    let ok: String = dest
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if ok != "ok" {
        return Err(format!("the backup copy failed its integrity check: {ok}"));
    }
    Ok(())
}

/// Replaces the database at `db` with the backup `from` after checking it.
/// Only while the service is stopped. The current file, if any, is kept as
/// `<db>.before-restore-<ms>`.
pub fn restore(from: &Path, db: &Path, now_ms: i64) -> Result<(), String> {
    {
        let src = Connection::open(from).map_err(|e| e.to_string())?;
        let ok: String = src
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if ok != "ok" {
            return Err(format!("the backup is damaged: {ok}"));
        }
        let version: i64 = src
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version > MIGRATIONS.len() as i64 {
            return Err("the backup comes from a newer service".into());
        }
    }
    if db.exists() {
        let aside = db.with_extension(format!("before-restore-{now_ms}"));
        std::fs::rename(db, &aside).map_err(|e| e.to_string())?;
        for ext in ["-wal", "-shm"] {
            let side = std::path::PathBuf::from(format!("{}{ext}", db.display()));
            if side.exists() {
                let _ = std::fs::rename(&side, format!("{}{ext}", aside.display()));
            }
        }
    }
    std::fs::copy(from, db).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub password_hash: String,
    pub verified: bool,
    pub created_ms: i64,
    pub failed_logins: i64,
    pub locked_until_ms: i64,
    pub recovery_wrap: Option<String>,
    pub key_proof_hash: Option<String>,
    pub vault: Option<String>,
    pub vault_revision: i64,
    pub vault_updated_ms: Option<i64>,
    pub vault_updated_by: Option<String>,
    /// When a requested deletion is carried out (ADR-069).
    pub deletion_due_ms: Option<i64>,
}

fn account_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        email: r.get(1)?,
        password_hash: r.get(2)?,
        verified: r.get(3)?,
        created_ms: r.get(4)?,
        failed_logins: r.get(5)?,
        locked_until_ms: r.get(6)?,
        recovery_wrap: r.get(7)?,
        key_proof_hash: r.get(8)?,
        vault: r.get(9)?,
        vault_revision: r.get(10)?,
        vault_updated_ms: r.get(11)?,
        vault_updated_by: r.get(12)?,
        deletion_due_ms: r.get(13)?,
    })
}

const ACCOUNT_COLUMNS: &str = "id, email, password_hash, verified, created_ms, failed_logins,
    locked_until_ms, recovery_wrap, key_proof_hash, vault, vault_revision, vault_updated_ms,
    vault_updated_by, deletion_due_ms";

pub fn account_by_email(c: &Connection, email: &str) -> rusqlite::Result<Option<Account>> {
    c.query_row(
        &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE email = ?1"),
        [email],
        account_row,
    )
    .optional()
}

pub fn account_by_id(c: &Connection, id: &str) -> rusqlite::Result<Option<Account>> {
    c.query_row(
        &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ?1"),
        [id],
        account_row,
    )
    .optional()
}

pub fn insert_account(
    c: &Connection,
    id: &str,
    email: &str,
    hash: &str,
    now: i64,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO accounts (id, email, password_hash, created_ms) VALUES (?1, ?2, ?3, ?4)",
        params![id, email, hash, now],
    )
    .map(drop)
}

pub fn set_verified(c: &Connection, id: &str) -> rusqlite::Result<()> {
    c.execute("UPDATE accounts SET verified = 1 WHERE id = ?1", [id])
        .map(drop)
}

pub fn set_password(c: &Connection, id: &str, hash: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE accounts SET password_hash = ?2, failed_logins = 0, locked_until_ms = 0 WHERE id = ?1",
        params![id, hash],
    )
    .map(drop)
}

pub fn record_failure(
    c: &Connection,
    id: &str,
    failures: i64,
    locked_until: i64,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE accounts SET failed_logins = ?2, locked_until_ms = ?3 WHERE id = ?1",
        params![id, failures, locked_until],
    )
    .map(drop)
}

pub fn delete_account(c: &Connection, id: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM accounts WHERE id = ?1", [id])
        .map(drop)
}

/// Schedules the account's deletion at `due`, unless one is already pending:
/// asking again never postpones it. Returns the time it is carried out.
pub fn schedule_deletion(c: &Connection, id: &str, due: i64) -> rusqlite::Result<i64> {
    c.query_row(
        "UPDATE accounts SET deletion_due_ms = coalesce(deletion_due_ms, ?2) WHERE id = ?1
         RETURNING deletion_due_ms",
        params![id, due],
        |r| r.get(0),
    )
}

/// Cancels a pending deletion; false if none was pending.
pub fn cancel_deletion(c: &Connection, id: &str) -> rusqlite::Result<bool> {
    c.execute(
        "UPDATE accounts SET deletion_due_ms = NULL WHERE id = ?1 AND deletion_due_ms IS NOT NULL",
        [id],
    )
    .map(|n| n == 1)
}

pub fn set_recovery(
    c: &Connection,
    id: &str,
    wrap: &str,
    proof_hash: &str,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE accounts SET recovery_wrap = ?2, key_proof_hash = ?3 WHERE id = ?1",
        params![id, wrap, proof_hash],
    )
    .map(drop)
}

/// Stores the vault if its revision is still `expected`; the new revision,
/// or `Err(current)` when another device wrote first.
pub fn put_vault(
    c: &Connection,
    account: &str,
    expected: i64,
    envelope: &str,
    device: &str,
    now: i64,
) -> rusqlite::Result<Result<i64, i64>> {
    let changed = c.execute(
        "UPDATE accounts SET vault = ?3, vault_revision = vault_revision + 1,
             vault_updated_ms = ?4, vault_updated_by = ?5
         WHERE id = ?1 AND vault_revision = ?2",
        params![account, expected, envelope, now, device],
    )?;
    let current: i64 = c.query_row(
        "SELECT vault_revision FROM accounts WHERE id = ?1",
        [account],
        |r| r.get(0),
    )?;
    Ok(if changed == 1 {
        Ok(current)
    } else {
        Err(current)
    })
}

/// Why an item could not be stored.
#[derive(Debug, PartialEq, Eq)]
pub enum ItemRefused {
    /// An item with this id exists already (items never change).
    Exists,
    /// The account's items would exceed the quota (bytes or count).
    Quota,
}

/// Stores a new item unless one with `id` exists or the account's items
/// would grow past `max_bytes` or `max_items`.
pub fn put_item(
    c: &Connection,
    account: &str,
    id: &str,
    envelope: &str,
    now: i64,
    max_bytes: i64,
    max_items: i64,
) -> rusqlite::Result<Result<(), ItemRefused>> {
    let tx = c.unchecked_transaction()?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM items WHERE account_id = ?1 AND id = ?2)",
        params![account, id],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(Err(ItemRefused::Exists));
    }
    let (count, bytes): (i64, i64) = tx.query_row(
        "SELECT count(*), coalesce(sum(size), 0) FROM items WHERE account_id = ?1",
        [account],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let size = envelope.len() as i64;
    if count + 1 > max_items || bytes + size > max_bytes {
        return Ok(Err(ItemRefused::Quota));
    }
    tx.execute(
        "INSERT INTO items (account_id, id, envelope, size, created_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account, id, envelope, size, now],
    )?;
    tx.commit()?;
    Ok(Ok(()))
}

pub fn item(c: &Connection, account: &str, id: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT envelope FROM items WHERE account_id = ?1 AND id = ?2",
        params![account, id],
        |r| r.get(0),
    )
    .optional()
}

/// `(id, size, created)` of every item of `account`, oldest first.
pub fn items(c: &Connection, account: &str) -> rusqlite::Result<Vec<(String, i64, i64)>> {
    let mut stmt = c.prepare(
        "SELECT id, size, created_ms FROM items WHERE account_id = ?1 ORDER BY created_ms, id",
    )?;
    stmt.query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect()
}

/// `false` when there was no such item.
pub fn delete_item(c: &Connection, account: &str, id: &str) -> rusqlite::Result<bool> {
    Ok(c.execute(
        "DELETE FROM items WHERE account_id = ?1 AND id = ?2",
        params![account, id],
    )? == 1)
}

pub fn put_code(
    c: &Connection,
    email: &str,
    purpose: &str,
    hash: &str,
    expires: i64,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO codes (email, purpose, code_hash, expires_ms, attempts) VALUES (?1, ?2, ?3, ?4, 0)
         ON CONFLICT (email, purpose) DO UPDATE SET code_hash = excluded.code_hash,
             expires_ms = excluded.expires_ms, attempts = 0",
        params![email, purpose, hash, expires],
    )
    .map(drop)
}

/// `(hash, expires, attempts)` of the code for `email` and `purpose`.
pub fn code(
    c: &Connection,
    email: &str,
    purpose: &str,
) -> rusqlite::Result<Option<(String, i64, i64)>> {
    c.query_row(
        "SELECT code_hash, expires_ms, attempts FROM codes WHERE email = ?1 AND purpose = ?2",
        params![email, purpose],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

pub fn code_attempt(c: &Connection, email: &str, purpose: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE codes SET attempts = attempts + 1 WHERE email = ?1 AND purpose = ?2",
        params![email, purpose],
    )
    .map(drop)
}

pub fn delete_code(c: &Connection, email: &str, purpose: &str) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM codes WHERE email = ?1 AND purpose = ?2",
        params![email, purpose],
    )
    .map(drop)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub account_id: String,
    pub name: String,
    pub platform: String,
    pub public_key: String,
    pub state: String,
    pub wrap: Option<String>,
    pub created_ms: i64,
    pub last_seen_ms: i64,
}

fn device_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Device> {
    Ok(Device {
        id: r.get(0)?,
        account_id: r.get(1)?,
        name: r.get(2)?,
        platform: r.get(3)?,
        public_key: r.get(4)?,
        state: r.get(5)?,
        wrap: r.get(6)?,
        created_ms: r.get(7)?,
        last_seen_ms: r.get(8)?,
    })
}

const DEVICE_COLUMNS: &str =
    "id, account_id, name, platform, public_key, state, wrap, created_ms, last_seen_ms";

pub fn insert_device(c: &Connection, d: &Device) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO devices (id, account_id, name, platform, public_key, state, wrap, created_ms, last_seen_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            d.id,
            d.account_id,
            d.name,
            d.platform,
            d.public_key,
            d.state,
            d.wrap,
            d.created_ms,
            d.last_seen_ms
        ],
    )
    .map(drop)
}

pub fn device(c: &Connection, id: &str) -> rusqlite::Result<Option<Device>> {
    c.query_row(
        &format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE id = ?1"),
        [id],
        device_row,
    )
    .optional()
}

pub fn devices(c: &Connection, account: &str) -> rusqlite::Result<Vec<Device>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {DEVICE_COLUMNS} FROM devices WHERE account_id = ?1 ORDER BY created_ms"
    ))?;
    stmt.query_map([account], device_row)?.collect()
}

pub fn set_device(
    c: &Connection,
    id: &str,
    state: &str,
    wrap: Option<&str>,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE devices SET state = ?2, wrap = ?3 WHERE id = ?1",
        params![id, state, wrap],
    )
    .map(drop)
}

/// After a password reset: every device must enroll again.
pub fn unenroll_all(c: &Connection, account: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE devices SET state = 'pending', wrap = NULL WHERE account_id = ?1 AND state = 'enrolled'",
        [account],
    )
    .map(drop)
}

pub fn touch_device(c: &Connection, id: &str, now: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE devices SET last_seen_ms = ?2 WHERE id = ?1",
        params![id, now],
    )
    .map(drop)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub account_id: String,
    pub device_id: String,
    pub family: String,
    pub access_expires_ms: i64,
    pub refresh_expires_ms: i64,
    pub used: bool,
    pub revoked: bool,
}

fn session_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        account_id: r.get(1)?,
        device_id: r.get(2)?,
        family: r.get(3)?,
        access_expires_ms: r.get(4)?,
        refresh_expires_ms: r.get(5)?,
        used: r.get(6)?,
        revoked: r.get(7)?,
    })
}

const SESSION_COLUMNS: &str =
    "id, account_id, device_id, family, access_expires_ms, refresh_expires_ms, used, revoked";

#[allow(clippy::too_many_arguments)]
pub fn insert_session(
    c: &Connection,
    id: &str,
    account: &str,
    device: &str,
    family: &str,
    access_hash: &str,
    access_expires: i64,
    refresh_hash: &str,
    refresh_expires: i64,
    now: i64,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO sessions (id, account_id, device_id, family, access_hash, access_expires_ms,
             refresh_hash, refresh_expires_ms, created_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            account,
            device,
            family,
            access_hash,
            access_expires,
            refresh_hash,
            refresh_expires,
            now
        ],
    )
    .map(drop)
}

pub fn session_by_access(c: &Connection, hash: &str) -> rusqlite::Result<Option<Session>> {
    c.query_row(
        &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE access_hash = ?1"),
        [hash],
        session_row,
    )
    .optional()
}

pub fn session_by_refresh(c: &Connection, hash: &str) -> rusqlite::Result<Option<Session>> {
    c.query_row(
        &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE refresh_hash = ?1"),
        [hash],
        session_row,
    )
    .optional()
}

pub fn mark_used(c: &Connection, id: &str) -> rusqlite::Result<()> {
    c.execute("UPDATE sessions SET used = 1 WHERE id = ?1", [id])
        .map(drop)
}

pub fn revoke_family(c: &Connection, family: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE sessions SET revoked = 1 WHERE family = ?1",
        [family],
    )
    .map(drop)
}

pub fn revoke_device_sessions(c: &Connection, device: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE sessions SET revoked = 1 WHERE device_id = ?1",
        [device],
    )
    .map(drop)
}

/// Revokes every session of the account except those of `keep` (a device).
pub fn revoke_account_sessions(
    c: &Connection,
    account: &str,
    keep: Option<&str>,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE sessions SET revoked = 1 WHERE account_id = ?1 AND (?2 IS NULL OR device_id != ?2)",
        params![account, keep],
    )
    .map(drop)
}

const DAY_MS: i64 = 24 * 3_600_000;
/// Sessions are removed a day after their refresh token expired.
pub const SESSION_GRACE_MS: i64 = DAY_MS;
/// An account whose address was not verified within this time is removed
/// (ADR-048); a verification code still valid keeps it.
pub const UNVERIFIED_KEEP_MS: i64 = 7 * DAY_MS;
/// Security log events are kept this long (ADR-048).
pub const AUDIT_KEEP_MS: i64 = 365 * DAY_MS;
/// The events of a deleted account are kept until its last event is this
/// old: as long as the account itself stays in the backups (ADR-047).
pub const DELETED_AUDIT_KEEP_MS: i64 = 31 * DAY_MS;
/// A requested deletion is carried out this long after the request
/// (ADR-069), so a computer or a password in the wrong hands cannot remove
/// the account at once, and the user has time to cancel it.
pub const DELETION_GRACE_MS: i64 = 7 * DAY_MS;

/// What one `purge` removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub sessions: usize,
    pub codes: usize,
    pub unverified_accounts: usize,
    pub audit_events: usize,
    /// Accounts whose requested deletion was due (ADR-069).
    pub deleted_accounts: usize,
}

impl Purged {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Removes what the retention rules no longer allow to keep (ADR-048):
/// sessions a day after they expired, expired codes, accounts never
/// verified within `UNVERIFIED_KEEP_MS`, security log events older than
/// `AUDIT_KEEP_MS`, and a deleted account's events once its last one is
/// older than `DELETED_AUDIT_KEEP_MS`. Accounts whose requested deletion is
/// due are deleted first, each with a mail and an `account-deleted` event
/// (ADR-069). One transaction.
pub fn purge(c: &Connection, now: i64) -> rusqlite::Result<Purged> {
    let tx = c.unchecked_transaction()?;
    let due: Vec<(String, String)> = tx
        .prepare("SELECT id, email FROM accounts WHERE deletion_due_ms <= ?1")?
        .query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, email) in &due {
        delete_account(&tx, id)?;
        queue_mail(
            &tx,
            now,
            email,
            "Your sotyware account was deleted",
            "Your sotyware account, its devices and its encrypted vault were deleted, as you asked a week ago. Storage accounts configured on your computers keep working locally.",
        )?;
        audit(&tx, now, Some(id), None, "account-deleted");
    }
    let sessions = tx.execute(
        "DELETE FROM sessions WHERE refresh_expires_ms < ?1",
        [now - SESSION_GRACE_MS],
    )?;
    let codes = tx.execute("DELETE FROM codes WHERE expires_ms < ?1", [now])?;
    // Expired codes are gone now, so any code left is valid and keeps its
    // account (someone registering again near the limit gets a new code).
    let unverified_accounts = tx.execute(
        "DELETE FROM accounts WHERE verified = 0 AND created_ms < ?1
         AND email NOT IN (SELECT email FROM codes WHERE purpose = 'verify')",
        [now - UNVERIFIED_KEEP_MS],
    )?;
    let old = tx.execute("DELETE FROM audit WHERE at_ms < ?1", [now - AUDIT_KEEP_MS])?;
    let deleted = tx.execute(
        "DELETE FROM audit WHERE account_id IN (
             SELECT account_id FROM audit
             WHERE account_id IS NOT NULL
               AND account_id NOT IN (SELECT id FROM accounts)
             GROUP BY account_id
             HAVING max(at_ms) < ?1)",
        [now - DELETED_AUDIT_KEEP_MS],
    )?;
    tx.commit()?;
    Ok(Purged {
        sessions,
        codes,
        unverified_accounts,
        audit_events: old + deleted,
        deleted_accounts: due.len(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enrollment {
    pub id: String,
    pub account_id: String,
    pub device_id: String,
    pub state: String,
    pub sealed_key: Option<String>,
    pub created_ms: i64,
    pub expires_ms: i64,
}

fn enrollment_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Enrollment> {
    Ok(Enrollment {
        id: r.get(0)?,
        account_id: r.get(1)?,
        device_id: r.get(2)?,
        state: r.get(3)?,
        sealed_key: r.get(4)?,
        created_ms: r.get(5)?,
        expires_ms: r.get(6)?,
    })
}

const ENROLLMENT_COLUMNS: &str =
    "id, account_id, device_id, state, sealed_key, created_ms, expires_ms";

pub fn insert_enrollment(c: &Connection, e: &Enrollment) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO enrollments (id, account_id, device_id, state, sealed_key, created_ms, expires_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![e.id, e.account_id, e.device_id, e.state, e.sealed_key, e.created_ms, e.expires_ms],
    )
    .map(drop)
}

pub fn enrollment(c: &Connection, id: &str) -> rusqlite::Result<Option<Enrollment>> {
    c.query_row(
        &format!("SELECT {ENROLLMENT_COLUMNS} FROM enrollments WHERE id = ?1"),
        [id],
        enrollment_row,
    )
    .optional()
}

pub fn pending_enrollments(
    c: &Connection,
    account: &str,
    now: i64,
) -> rusqlite::Result<Vec<Enrollment>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {ENROLLMENT_COLUMNS} FROM enrollments
         WHERE account_id = ?1 AND state = 'pending' AND expires_ms > ?2 ORDER BY created_ms"
    ))?;
    stmt.query_map(params![account, now], enrollment_row)?
        .collect()
}

pub fn set_enrollment(
    c: &Connection,
    id: &str,
    state: &str,
    sealed: Option<&str>,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE enrollments SET state = ?2, sealed_key = ?3 WHERE id = ?1",
        params![id, state, sealed],
    )
    .map(drop)
}

pub fn audit(c: &Connection, now: i64, account: Option<&str>, device: Option<&str>, event: &str) {
    if let Err(e) = c.execute(
        "INSERT INTO audit (at_ms, account_id, device_id, event) VALUES (?1, ?2, ?3, ?4)",
        params![now, account, device, event],
    ) {
        eprintln!("sotyware-server: cannot write an audit event: {e}");
    }
}

pub fn audit_events(c: &Connection, account: &str) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut stmt = c.prepare("SELECT at_ms, event FROM audit WHERE account_id = ?1 ORDER BY id")?;
    stmt.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

pub fn queue_mail(
    c: &Connection,
    now: i64,
    to: &str,
    subject: &str,
    body: &str,
) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO outbox (at_ms, to_email, subject, body) VALUES (?1, ?2, ?3, ?4)",
        params![now, to, subject, body],
    )
    .map(drop)
}

/// `(to, subject, body)` of every queued mail, oldest first.
pub fn outbox(c: &Connection) -> rusqlite::Result<Vec<(String, String, String)>> {
    let mut stmt = c.prepare("SELECT to_email, subject, body FROM outbox ORDER BY id")?;
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect()
}

/// One queued mail, as the delivery task sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMail {
    pub id: i64,
    pub at_ms: i64,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub attempts: i64,
}

/// Up to `limit` mails whose next attempt is due at `now`, oldest first.
pub fn due_mails(c: &Connection, now: i64, limit: i64) -> rusqlite::Result<Vec<QueuedMail>> {
    let mut stmt = c.prepare(
        "SELECT id, at_ms, to_email, subject, body, attempts FROM outbox
         WHERE next_ms <= ?1 ORDER BY id LIMIT ?2",
    )?;
    stmt.query_map(params![now, limit], |r| {
        Ok(QueuedMail {
            id: r.get(0)?,
            at_ms: r.get(1)?,
            to: r.get(2)?,
            subject: r.get(3)?,
            body: r.get(4)?,
            attempts: r.get(5)?,
        })
    })?
    .collect()
}

/// When the next queued mail is due, if any is queued.
pub fn next_mail_due(c: &Connection) -> rusqlite::Result<Option<i64>> {
    c.query_row("SELECT min(next_ms) FROM outbox", [], |r| r.get(0))
}

/// Removes a mail that was sent or given up on.
pub fn remove_mail(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM outbox WHERE id = ?1", [id])
        .map(drop)
}

/// Records a failed attempt; the next one is due at `next_ms`.
pub fn mail_failed(c: &Connection, id: i64, next_ms: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE outbox SET attempts = attempts + 1, next_ms = ?2 WHERE id = ?1",
        params![id, next_ms],
    )
    .map(drop)
}
