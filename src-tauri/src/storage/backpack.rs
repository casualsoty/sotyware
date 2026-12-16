//! The Backpack's arrangement (ADR-074): `backpack.sqlite3`, which slot
//! holds how many of which item. A file of its own, not a table in
//! `gold.sqlite3`: an older version would refuse a Coins database with a
//! newer schema. What the rows mean is `backpack`'s.

use std::path::Path;

use rusqlite::{Connection, params};

use super::{open_database, sql_error};
use crate::backpack::BackpackStore;
use crate::coins::MAX_COINS;
use crate::features::StoreError;

/// The database file inside the app's local data directory.
pub const BACKPACK_FILE_NAME: &str = "backpack.sqlite3";

/// Schema of [`BACKPACK_FILE_NAME`]; append only.
pub const BACKPACK_MIGRATIONS: &[&str] = &[
    // 1: one row per slot holding something.
    "CREATE TABLE slots (
        slot INTEGER PRIMARY KEY CHECK (slot >= 0),
        item TEXT NOT NULL,
        count INTEGER NOT NULL CHECK (count > 0)
    ) STRICT;",
];

pub struct SqliteBackpackStore {
    conn: Connection,
}

impl SqliteBackpackStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        open_database(path, BACKPACK_MIGRATIONS).map(|conn| Self { conn })
    }
}

impl BackpackStore for SqliteBackpackStore {
    fn load(&mut self) -> Result<Vec<(usize, String, u64)>, StoreError> {
        let read = || -> rusqlite::Result<Vec<(usize, String, u64)>> {
            let mut stmt = self
                .conn
                .prepare("SELECT slot, item, count FROM slots ORDER BY slot")?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows
                .into_iter()
                .filter_map(|(slot, item, count)| {
                    Some((
                        usize::try_from(slot).ok()?,
                        item,
                        u64::try_from(count).ok()?.min(MAX_COINS),
                    ))
                })
                .collect())
        };
        read().map_err(sql_error("cannot read the backpack"))
    }

    fn save(&mut self, stacks: &[(usize, String, u64)]) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction()
            .map_err(sql_error("cannot save the backpack"))?;
        (|| -> rusqlite::Result<()> {
            tx.execute("DELETE FROM slots", [])?;
            for (slot, item, count) in stacks {
                let slot = i64::try_from(*slot).unwrap_or(i64::MAX);
                let count = i64::try_from((*count).min(MAX_COINS)).unwrap_or(i64::MAX);
                tx.execute(
                    "INSERT INTO slots (slot, item, count) VALUES (?1, ?2, ?3)",
                    params![slot, item, count],
                )?;
            }
            Ok(())
        })()
        .map_err(sql_error("cannot save the backpack"))?;
        tx.commit().map_err(sql_error("cannot save the backpack"))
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
                "sotyware-backpack-store-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn db(&self) -> PathBuf {
            self.0.join(BACKPACK_FILE_NAME)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_arrangement_is_replaced_whole_and_kept_across_a_reopen() {
        let dir = Dir::new();
        let mut s = SqliteBackpackStore::open(&dir.db()).unwrap();
        assert_eq!(s.load().unwrap(), vec![]);
        s.save(&[(3, "coins".into(), 20), (0, "coins".into(), 10)])
            .unwrap();
        s.save(&[(5, "coins".into(), 30), (1, "gem".into(), u64::MAX)])
            .unwrap();
        drop(s);
        let mut s = SqliteBackpackStore::open(&dir.db()).unwrap();
        assert_eq!(
            s.load().unwrap(),
            vec![(1, "gem".into(), MAX_COINS), (5, "coins".into(), 30)]
        );
        // A row the schema refuses leaves the saved arrangement as it was.
        assert!(s.save(&[(0, "coins".into(), 0)]).is_err());
        assert_eq!(s.load().unwrap().len(), 2);
    }
}
