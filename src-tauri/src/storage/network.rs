//! The Network page's history (ADR-076): `network.sqlite3`, each network
//! card's traffic per hour and the speed tests' results. It never leaves
//! this computer. No address is stored.

use std::path::Path;

use rusqlite::{Connection, params};

use super::{open_database, sql_error};
use crate::features::StoreError;
use crate::network::model::{HourRow, SpeedTest, Traffic};
use crate::network::{MAX_SPEED_TESTS, NetworkStore};

/// The database file inside the app's local data directory.
pub const NETWORK_FILE_NAME: &str = "network.sqlite3";

/// Schema of [`NETWORK_FILE_NAME`]; append only.
pub const NETWORK_MIGRATIONS: &[&str] = &[
    // 1: traffic per hour and interface, and speed tests.
    "CREATE TABLE traffic (
        hour_ms INTEGER NOT NULL,
        interface TEXT NOT NULL,
        rx INTEGER NOT NULL CHECK (rx >= 0),
        tx INTEGER NOT NULL CHECK (tx >= 0),
        PRIMARY KEY (hour_ms, interface)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE speed_tests (
        id INTEGER PRIMARY KEY,
        at_ms INTEGER NOT NULL,
        download REAL NOT NULL,
        upload REAL NOT NULL,
        latency_ms REAL NOT NULL,
        jitter_ms REAL NOT NULL,
        bytes INTEGER NOT NULL,
        server TEXT,
        interface TEXT
    ) STRICT;",
];

pub struct SqliteNetworkStore {
    conn: Connection,
}

impl SqliteNetworkStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        open_database(path, NETWORK_MIGRATIONS).map(|conn| Self { conn })
    }
}

fn stored(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn read(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

impl NetworkStore for SqliteNetworkStore {
    fn add_hours(&mut self, rows: &[HourRow], keep_from_ms: i64) -> Result<(), StoreError> {
        let mut write = || -> rusqlite::Result<()> {
            let tx = self.conn.transaction()?;
            for r in rows {
                tx.execute(
                    "INSERT INTO traffic (hour_ms, interface, rx, tx) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (hour_ms, interface)
                     DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx",
                    params![
                        r.hour_ms,
                        r.interface,
                        stored(r.traffic.rx),
                        stored(r.traffic.tx)
                    ],
                )?;
            }
            tx.execute("DELETE FROM traffic WHERE hour_ms < ?1", [keep_from_ms])?;
            tx.commit()
        };
        write().map_err(sql_error("cannot save the network history"))
    }

    fn hours(&mut self, from_ms: i64) -> Result<Vec<HourRow>, StoreError> {
        let rows = || -> rusqlite::Result<Vec<HourRow>> {
            self.conn
                .prepare(
                    "SELECT hour_ms, interface, rx, tx FROM traffic
                     WHERE hour_ms >= ?1 ORDER BY hour_ms, interface",
                )?
                .query_map([from_ms], |r| {
                    Ok(HourRow {
                        hour_ms: r.get(0)?,
                        interface: r.get(1)?,
                        traffic: Traffic {
                            rx: read(r.get(2)?),
                            tx: read(r.get(3)?),
                        },
                    })
                })?
                .collect()
        };
        rows().map_err(sql_error("cannot read the network history"))
    }

    fn add_speed_test(&mut self, t: &SpeedTest) -> Result<(), StoreError> {
        let mut write = || -> rusqlite::Result<()> {
            let tx = self.conn.transaction()?;
            tx.execute(
                "INSERT INTO speed_tests
                 (at_ms, download, upload, latency_ms, jitter_ms, bytes, server, interface)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    t.at_ms,
                    t.download,
                    t.upload,
                    t.latency_ms,
                    t.jitter_ms,
                    stored(t.bytes),
                    t.server,
                    t.interface
                ],
            )?;
            tx.execute(
                "DELETE FROM speed_tests WHERE id NOT IN
                 (SELECT id FROM speed_tests ORDER BY id DESC LIMIT ?1)",
                [stored(MAX_SPEED_TESTS as u64)],
            )?;
            tx.commit()
        };
        write().map_err(sql_error("cannot save the speed test"))
    }

    fn speed_tests(&mut self) -> Result<Vec<SpeedTest>, StoreError> {
        let rows = || -> rusqlite::Result<Vec<SpeedTest>> {
            self.conn
                .prepare(
                    "SELECT at_ms, download, upload, latency_ms, jitter_ms, bytes, server, interface
                     FROM speed_tests ORDER BY id DESC",
                )?
                .query_map([], |r| {
                    Ok(SpeedTest {
                        at_ms: r.get(0)?,
                        download: r.get(1)?,
                        upload: r.get(2)?,
                        latency_ms: r.get(3)?,
                        jitter_ms: r.get(4)?,
                        bytes: read(r.get(5)?),
                        server: r.get(6)?,
                        interface: r.get(7)?,
                    })
                })?
                .collect()
        };
        rows().map_err(sql_error("cannot read the speed tests"))
    }

    fn clear(&mut self) -> Result<(), StoreError> {
        self.conn
            .execute_batch("BEGIN; DELETE FROM traffic; DELETE FROM speed_tests; COMMIT;")
            .map_err(sql_error("cannot delete the network history"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(hour_ms: i64, interface: &str, rx: u64, tx: u64) -> HourRow {
        HourRow {
            hour_ms,
            interface: interface.into(),
            traffic: Traffic { rx, tx },
        }
    }

    fn test(at_ms: i64) -> SpeedTest {
        SpeedTest {
            at_ms,
            download: 1.5e8,
            upload: 2e7,
            latency_ms: 12.5,
            jitter_ms: 1.25,
            bytes: 99,
            server: Some("CDG".into()),
            interface: None,
        }
    }

    #[test]
    fn hours_add_up_grow_old_and_survive_a_reopen() {
        let dir = std::env::temp_dir().join(format!("sotyware-network-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(NETWORK_FILE_NAME);
        let mut s = SqliteNetworkStore::open(&path).unwrap();
        s.add_hours(&[row(0, "a", 1, 1), row(100, "a", 5, 6)], 0)
            .unwrap();
        s.add_hours(&[row(100, "a", 10, 20), row(100, "b", 1, 2)], 50)
            .unwrap();
        drop(s);
        let mut s = SqliteNetworkStore::open(&path).unwrap();
        assert_eq!(
            s.hours(0).unwrap(),
            [row(100, "a", 15, 26), row(100, "b", 1, 2)]
        );
        assert!(s.hours(101).unwrap().is_empty());
        for i in 0..=MAX_SPEED_TESTS as i64 {
            s.add_speed_test(&test(i)).unwrap();
        }
        let tests = s.speed_tests().unwrap();
        assert_eq!(tests.len(), MAX_SPEED_TESTS);
        assert_eq!(tests[0], test(MAX_SPEED_TESTS as i64));
        s.clear().unwrap();
        assert!(s.hours(0).unwrap().is_empty() && s.speed_tests().unwrap().is_empty());
        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
