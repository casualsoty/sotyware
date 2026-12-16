//! Gold's database (ADR-063): `gold.sqlite3`.
//!
//! Three tables: the gold collected on this computer that belongs to no
//! sotyware account yet (`unsynced`, one row), this computer's wallet in
//! each account it collected for (`wallets`), and the other wallets of each
//! account as the last sync saw them (`observed`). Every amount only grows;
//! what the amounts mean is `gold`'s.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::{open_database, sql_error};
use crate::features::StoreError;
use crate::gold::{GoldStore, Holdings, MAX_GOLD, Wallet};

/// The database file inside the app's local data directory.
pub const GOLD_FILE_NAME: &str = "gold.sqlite3";

/// Schema of [`GOLD_FILE_NAME`]; append only.
pub const GOLD_MIGRATIONS: &[&str] = &[
    // 1: unsynced gold, this computer's wallets, the others' wallets seen.
    "CREATE TABLE unsynced (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        collected INTEGER NOT NULL CHECK (collected >= 0)
    ) STRICT;
    CREATE TABLE wallets (
        account_id TEXT PRIMARY KEY NOT NULL,
        wallet_id TEXT NOT NULL,
        collected INTEGER NOT NULL CHECK (collected >= 0)
    ) STRICT;
    CREATE TABLE observed (
        account_id TEXT NOT NULL,
        wallet_id TEXT NOT NULL,
        collected INTEGER NOT NULL CHECK (collected >= 0),
        PRIMARY KEY (account_id, wallet_id)
    ) STRICT;",
];

pub struct SqliteGoldStore {
    conn: Connection,
}

impl SqliteGoldStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        open_database(path, GOLD_MIGRATIONS).map(|conn| Self { conn })
    }
}

/// An amount as SQLite stores it. Every amount is at most [`MAX_GOLD`], so
/// adding two never overflows.
fn sql(n: u64) -> i64 {
    i64::try_from(n.min(MAX_GOLD)).unwrap_or(i64::MAX)
}

fn amount(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0).min(MAX_GOLD)
}

fn unsynced(conn: &Connection) -> rusqlite::Result<u64> {
    let n: Option<i64> = conn
        .query_row("SELECT collected FROM unsynced WHERE id = 1", [], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(n.map_or(0, amount))
}

fn wallet(conn: &Connection, account: &str) -> rusqlite::Result<Option<Wallet>> {
    conn.query_row(
        "SELECT wallet_id, collected FROM wallets WHERE account_id = ?1",
        params![account],
        |r| {
            Ok(Wallet {
                id: r.get(0)?,
                collected: amount(r.get(1)?),
            })
        },
    )
    .optional()
}

impl GoldStore for SqliteGoldStore {
    fn holdings(&mut self, account: Option<&str>) -> Result<Holdings, StoreError> {
        let read = || -> rusqlite::Result<Holdings> {
            let unsynced = unsynced(&self.conn)?;
            let Some(account) = account else {
                return Ok(Holdings {
                    unsynced,
                    ..Holdings::default()
                });
            };
            let mut stmt = self
                .conn
                .prepare("SELECT wallet_id, collected FROM observed WHERE account_id = ?1")?;
            let observed = stmt
                .query_map(params![account], |r| {
                    Ok((r.get::<_, String>(0)?, amount(r.get(1)?)))
                })?
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
            Ok(Holdings {
                unsynced,
                wallet: wallet(&self.conn, account)?,
                observed,
            })
        };
        read().map_err(sql_error("cannot read the gold"))
    }

    fn add(
        &mut self,
        account: Option<&str>,
        new_wallet: &str,
        amount: u64,
    ) -> Result<(), StoreError> {
        let n = sql(amount);
        let result = match account {
            None => self.conn.execute(
                &format!(
                    "INSERT INTO unsynced (id, collected) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET
                     collected = min(collected + ?1, {MAX_GOLD})"
                ),
                params![n],
            ),
            Some(account) => self.conn.execute(
                &format!(
                    "INSERT INTO wallets (account_id, wallet_id, collected) VALUES (?1, ?2, ?3)
                     ON CONFLICT (account_id) DO UPDATE SET
                     collected = min(collected + ?3, {MAX_GOLD})"
                ),
                params![account, new_wallet, n],
            ),
        };
        result.map(drop).map_err(sql_error("cannot save the gold"))
    }

    fn fold(&mut self, account: &str, new_wallet: &str) -> Result<Wallet, StoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(sql_error("cannot move the gold"))?;
        let moved = (|| -> rusqlite::Result<Wallet> {
            let n = sql(unsynced(&tx)?);
            tx.execute(
                &format!(
                    "INSERT INTO wallets (account_id, wallet_id, collected) VALUES (?1, ?2, ?3)
                     ON CONFLICT (account_id) DO UPDATE SET
                     collected = min(collected + ?3, {MAX_GOLD})"
                ),
                params![account, new_wallet, n],
            )?;
            tx.execute("DELETE FROM unsynced", [])?;
            wallet(&tx, account)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
        })()
        .map_err(sql_error("cannot move the gold"))?;
        tx.commit().map_err(sql_error("cannot move the gold"))?;
        Ok(moved)
    }

    fn observe(
        &mut self,
        account: &str,
        wallets: &BTreeMap<String, u64>,
    ) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(sql_error("cannot save the gold seen elsewhere"))?;
        for (id, n) in wallets {
            tx.execute(
                "INSERT INTO observed (account_id, wallet_id, collected) VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id, wallet_id) DO UPDATE SET
                 collected = max(collected, excluded.collected)",
                params![account, id, sql(*n)],
            )
            .map_err(sql_error("cannot save the gold seen elsewhere"))?;
        }
        tx.commit()
            .map_err(sql_error("cannot save the gold seen elsewhere"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "sotyware-gold-store-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn db(&self) -> PathBuf {
            self.0.join(GOLD_FILE_NAME)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn gold_is_kept_unsynced_then_moves_into_the_accounts_wallet_once() {
        let dir = Dir::new();
        let mut s = SqliteGoldStore::open(&dir.db()).unwrap();
        assert_eq!(s.holdings(None).unwrap(), Holdings::default());
        s.add(None, "w1", 10).unwrap();
        s.add(None, "w1", 10).unwrap();
        assert_eq!(s.holdings(None).unwrap().unsynced, 20);
        assert_eq!(s.holdings(Some("acct")).unwrap().wallet, None);
        let w = s.fold("acct", "w1").unwrap();
        assert_eq!(
            w,
            Wallet {
                id: "w1".into(),
                collected: 20
            }
        );
        // Moved, not copied; the wallet keeps its first id.
        let w = s.fold("acct", "w2").unwrap();
        assert_eq!((w.id.as_str(), w.collected), ("w1", 20));
        s.add(Some("acct"), "w3", 10).unwrap();
        let h = s.holdings(Some("acct")).unwrap();
        assert_eq!(h.unsynced, 0);
        assert_eq!(
            h.wallet.map(|w| (w.id, w.collected)),
            Some(("w1".into(), 30))
        );
        // Another account has its own wallet.
        s.add(Some("other"), "w4", 10).unwrap();
        assert_eq!(s.holdings(Some("other")).unwrap().wallet.unwrap().id, "w4");
        // Kept across a reopen.
        drop(s);
        let mut s = SqliteGoldStore::open(&dir.db()).unwrap();
        assert_eq!(
            s.holdings(Some("acct")).unwrap().wallet.unwrap().collected,
            30
        );
    }

    #[test]
    fn wallets_seen_elsewhere_never_shrink_and_amounts_are_capped() {
        let dir = Dir::new();
        let mut s = SqliteGoldStore::open(&dir.db()).unwrap();
        let seen = |pairs: &[(&str, u64)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), *v))
                .collect::<BTreeMap<_, _>>()
        };
        s.observe("acct", &seen(&[("a", 50), ("b", 20)])).unwrap();
        s.observe("acct", &seen(&[("a", 40), ("c", 5)])).unwrap();
        s.observe("other", &seen(&[("a", 1)])).unwrap();
        assert_eq!(
            s.holdings(Some("acct")).unwrap().observed,
            seen(&[("a", 50), ("b", 20), ("c", 5)])
        );
        s.add(None, "w", u64::MAX).unwrap();
        s.add(None, "w", MAX_GOLD).unwrap();
        assert_eq!(s.holdings(None).unwrap().unsynced, MAX_GOLD);
        s.observe("acct", &seen(&[("d", u64::MAX)])).unwrap();
        assert_eq!(s.holdings(Some("acct")).unwrap().observed["d"], MAX_GOLD);
    }
}
