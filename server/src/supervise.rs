//! `sotyware-server supervise` (ADR-080): the first process of the NAS
//! container. It starts the newest release installed from the app, or the
//! service it is itself when there is none, and starts again when an
//! update was installed. A new release is on trial: if it does not answer
//! in time, the database goes back to its copy from before and the
//! previous release runs again.
//!
//! Between this process and the service it starts, which may be newer,
//! only three things are agreed on, and must stay: `serve` with
//! [`SUPERVISED`] set ends when its standard input closes, ends with
//! [`EXIT_UPDATED`] once an update was installed, and answers `/healthz`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use semver::Version;
use tokio::process::{Child, ChildStdin, Command};

use crate::release::{self, Installed, Store};
use crate::tls::Identity;

/// Set for the service this process starts.
pub const SUPERVISED: &str = "SOTYWARE_SERVER_SUPERVISED";
/// The service's exit code after it installed an update.
pub const EXIT_UPDATED: i32 = 75;
/// Databases kept from before the last updates.
const PRE_UPDATE_KEPT: usize = 5;

pub struct Supervisor {
    pub store: Store,
    pub db: PathBuf,
    pub backups: PathBuf,
    /// The service that came with the image, and its version.
    pub base: (PathBuf, Version),
    pub port: u16,
    pub identity: Option<Identity>,
    /// How long a new release may take to answer.
    pub trial: Duration,
}

enum Ended {
    Stopped,
    Exited(i32),
    /// The release on trial did not answer.
    Unhealthy,
}

/// Lets the service finish (its standard input closes), then ends it.
async fn stop(child: &mut Child, input: ChildStdin) {
    drop(input);
    if tokio::time::timeout(Duration::from_secs(15), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
}

impl Supervisor {
    fn trial_copy(&self, version: &Version) -> PathBuf {
        self.store.dir.join(format!("before-{version}.sqlite3"))
    }

    /// The database as it is before `version` first opens it. A copy left
    /// by a trial that a power cut interrupted is the right one: kept.
    fn copy_database(&self, version: &Version) -> Result<(), String> {
        let copy = self.trial_copy(version);
        if copy.exists() || !self.db.exists() {
            return Ok(());
        }
        // Opened without `db::open`, which would migrate it.
        let conn = rusqlite::Connection::open(&self.db).map_err(|e| e.to_string())?;
        let partial = self.store.dir.join("partial.sqlite3");
        let _ = std::fs::remove_file(&partial);
        crate::db::backup(&conn, &partial)?;
        std::fs::rename(&partial, &copy).map_err(|e| e.to_string())
    }

    fn accept(&self, version: &Version) -> Result<(), String> {
        self.store.mark(version, true)?;
        self.store.remove_older(version);
        let copy = self.trial_copy(version);
        if copy.exists() {
            release::private_dir(&self.backups)?;
            let name = format!("before-update-{version}.sqlite3");
            std::fs::rename(&copy, self.backups.join(name)).map_err(|e| e.to_string())?;
            release::keep_newest(&self.backups, "before-update-", PRE_UPDATE_KEPT)?;
        }
        Ok(())
    }

    /// Undoes a failed trial. The copy goes last, so a crash in between
    /// repeats this instead of losing it.
    fn roll_back(&self, version: &Version) -> Result<(), String> {
        let copy = self.trial_copy(version);
        if copy.exists() {
            crate::db::restore(&copy, &self.db, crate::now_ms())?;
        }
        self.store.mark(version, false)?;
        let _ = std::fs::remove_file(&copy);
        Ok(())
    }

    async fn answers(&self, child: &mut Child) -> bool {
        let deadline = tokio::time::Instant::now() + self.trial;
        while tokio::time::Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            if crate::tls::healthy(self.port, self.identity.as_ref()).await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        false
    }

    async fn run_one(
        &self,
        binary: &Path,
        on_trial: Option<&Version>,
        stopping: &mut (impl Future<Output = ()> + Unpin),
    ) -> Result<Ended, String> {
        let mut child = Command::new(binary)
            .arg("serve")
            .env(SUPERVISED, "1")
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", binary.display()))?;
        // Held here: `Child::wait` would close it, which stops the service.
        let input = child.stdin.take().ok_or("the service has no input")?;
        if let Some(version) = on_trial {
            let answers = tokio::select! {
                a = self.answers(&mut child) => Some(a),
                () = &mut *stopping => None,
            };
            match answers {
                Some(true) => {
                    self.accept(version)?;
                    eprintln!("sotyware-server: updated to {version}");
                }
                Some(false) => {
                    stop(&mut child, input).await;
                    return Ok(Ended::Unhealthy);
                }
                // Still on trial at the next start.
                None => {
                    stop(&mut child, input).await;
                    return Ok(Ended::Stopped);
                }
            }
        }
        let exited = tokio::select! {
            s = child.wait() => Some(s),
            () = stopping => None,
        };
        match exited {
            Some(status) => Ok(Ended::Exited(
                status.map_err(|e| e.to_string())?.code().unwrap_or(1),
            )),
            None => {
                stop(&mut child, input).await;
                Ok(Ended::Stopped)
            }
        }
    }

    /// Runs the service until `stopping` ends (0) or it ends by itself
    /// (its exit code; Docker then starts the container again).
    pub async fn run(&self, stopping: impl Future<Output = ()>) -> Result<i32, String> {
        let mut stopping = std::pin::pin!(stopping);
        loop {
            let chosen = self.store.newest(&self.base.1);
            let (binary, trial) = match &chosen {
                Some(Installed {
                    version,
                    binary,
                    proven,
                }) => (binary.as_path(), (!proven).then_some(version)),
                None => (self.base.0.as_path(), None),
            };
            if let Some(version) = trial {
                eprintln!("sotyware-server: trying {version}");
                self.copy_database(version)?;
            }
            let ended = match self.run_one(binary, trial, &mut stopping).await {
                // A package that cannot even start fails its trial.
                Err(e) if trial.is_some() => {
                    eprintln!("sotyware-server: {e}");
                    Ended::Unhealthy
                }
                other => other?,
            };
            match (ended, trial) {
                (Ended::Stopped, _) => return Ok(0),
                (Ended::Unhealthy, Some(version)) => {
                    self.roll_back(version)?;
                    eprintln!(
                        "sotyware-server: {version} did not answer; the previous version and its database are back"
                    );
                }
                (Ended::Exited(EXIT_UPDATED), _) => {}
                (Ended::Exited(code), _) => return Ok(code),
                (Ended::Unhealthy, None) => return Ok(1),
            }
        }
    }
}
