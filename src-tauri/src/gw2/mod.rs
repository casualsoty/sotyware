//! Guild Wars 2 backups (ADR-065): a backup job whose source is the game's
//! add-ons and their settings in three folders on this computer, kept in a
//! bucket in the backup format of ADR-031.
//!
//! - [`model`]: which files are kept, and the install folder named by the
//!   registry (pure).
//! - [`watch`]: a backup when the game's process ends (Windows), while the
//!   `backup-scheduler` feature runs.
//! - This module: where the folders are on this computer, and the two
//!   commands of the Backup page's Guild Wars 2 form.
//!
//! The backup itself is an ordinary job of [`crate::backup`]: its run,
//! verification, retention, health and restore are the same. Such a job is
//! never synced through the sotyware account: its paths are this
//! computer's.

pub mod model;
pub mod watch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use crate::backup::Backups;
use crate::backup::model::{FolderRoot, FolderSource, JobConfig, Location, Preset, Retention};
use crate::cloud::dashboard::{CloudAccounts, CommandError, ErrorKind};

/// Install folders tried when the registry names none (Steam's included).
const USUAL_INSTALLS: [&str; 4] = [
    r"C:\Program Files\Guild Wars 2",
    r"C:\Program Files (x86)\Guild Wars 2",
    r"C:\Program Files (x86)\Steam\steamapps\common\Guild Wars 2",
    r"C:\Program Files\Steam\steamapps\common\Guild Wars 2",
];

/// One of the game's folders as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFolder {
    pub path: String,
    pub exists: bool,
}

/// Where the game's folders are on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gw2Folders {
    /// The install folder (it holds `Gw2-64.exe`), if one was found.
    pub install: Option<String>,
    /// How it was found: `registry`, `usual-place`, or `none`.
    pub install_found: &'static str,
    /// `Documents/Guild Wars 2`.
    pub documents: Option<GameFolder>,
    /// `%APPDATA%/Guild Wars 2`.
    pub appdata: Option<GameFolder>,
    /// Why a backup cannot run when the game closes here; `None` where it
    /// can.
    pub after_close_unavailable: Option<String>,
}

fn has_game(dir: &Path) -> bool {
    dir.join(model::EXECUTABLE).is_file()
}

/// The install folder the registry names (`HKLM\SOFTWARE\ArenaNet\Guild
/// Wars 2`, value `Path`: the full path of `Gw2-64.exe`).
#[cfg(windows)]
fn registry_install() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SOFTWARE\ArenaNet\Guild Wars 2"), wide("Path"));
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: reads one string value into `buf`, whose size in bytes is
    // `len`; the strings are NUL-terminated.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    let chars = (len as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..chars]);
    model::install_from_registry(text.trim_end_matches('\0'))
}

#[cfg(not(windows))]
fn registry_install() -> Option<String> {
    None
}

/// The install folder and how it was found.
pub fn find_install() -> (Option<String>, &'static str) {
    if let Some(dir) = registry_install().filter(|d| has_game(Path::new(d))) {
        return (Some(dir), "registry");
    }
    match USUAL_INSTALLS.iter().find(|d| has_game(Path::new(d))) {
        Some(d) => (Some((*d).to_owned()), "usual-place"),
        None => (None, "none"),
    }
}

fn game_folder(base: tauri::Result<PathBuf>) -> Option<GameFolder> {
    let dir = base.ok()?.join(model::GAME_FOLDER);
    Some(GameFolder {
        exists: dir.is_dir(),
        path: dir.to_string_lossy().into_owned(),
    })
}

/// Where the game's folders are.
pub fn find_folders<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Gw2Folders {
    let (install, install_found) = find_install();
    Gw2Folders {
        install,
        install_found,
        documents: game_folder(app.path().document_dir()),
        // Tauri's configuration folder is %APPDATA% (Roaming) on Windows.
        appdata: game_folder(app.path().config_dir()),
        after_close_unavailable: watch::unavailable(),
    }
}

/// What the page sends to create or change a Guild Wars 2 backup.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Gw2JobInput {
    /// `None` for a new job.
    pub id: Option<String>,
    pub name: String,
    pub destination_account: String,
    pub destination_prefix: String,
    pub keybinds: bool,
    pub graphics: bool,
    pub screenshots: bool,
    pub after_game_closes: bool,
    pub retention: Retention,
    pub suspicious_percent: u8,
    /// Rust opens a folder dialog for the install folder.
    pub choose_install: bool,
}

/// The job a [`Gw2JobInput`] describes, with its folders.
pub fn job_from_input(
    input: Gw2JobInput,
    id: String,
    bucket: String,
    install: String,
    documents: Option<String>,
    appdata: Option<String>,
) -> JobConfig {
    let mut roots = vec![FolderRoot {
        name: model::INSTALL.into(),
        path: install,
        required: true,
    }];
    for (name, path) in [(model::DOCUMENTS, documents), (model::APPDATA, appdata)] {
        if let Some(path) = path {
            roots.push(FolderRoot {
                name: name.into(),
                path,
                required: false,
            });
        }
    }
    JobConfig {
        id,
        name: input.name.trim().to_owned(),
        source: Location::default(),
        folders: Some(FolderSource {
            preset: Preset::GuildWars2 {
                keybinds: input.keybinds,
                graphics: input.graphics,
                screenshots: input.screenshots,
                after_game_closes: input.after_game_closes,
            },
            roots,
        }),
        destination: Location {
            account: input.destination_account,
            bucket,
            prefix: input.destination_prefix,
        },
        // Run by hand and when the game closes, not on a schedule.
        interval_hours: 0,
        retention: input.retention,
        suspicious_percent: input.suspicious_percent,
    }
}

/// The install folder a job keeps.
fn install_of(job: &JobConfig) -> Option<String> {
    job.folders.as_ref().and_then(|f| {
        f.roots
            .iter()
            .find(|r| r.name == model::INSTALL)
            .map(|r| r.path.clone())
    })
}

#[cfg(desktop)]
async fn choose_install(window: &tauri::WebviewWindow) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Choose the Guild Wars 2 folder (the one with Gw2-64.exe)")
        .pick_folder(move |path| {
            let _ = tx.send(path);
        });
    rx.await.ok().flatten()?.into_path().ok()
}

#[cfg(not(desktop))]
async fn choose_install(_window: &tauri::WebviewWindow) -> Option<PathBuf> {
    None
}

// --------------------------------------------------------------- commands

/// Where the game's folders are on this computer. Allowed by
/// `allow-find-gw2-folders`.
#[tauri::command]
pub async fn find_gw2_folders(app: tauri::AppHandle) -> Result<Gw2Folders, CommandError> {
    crate::cloud::dashboard::blocking_pub(move || Ok(find_folders(&app))).await
}

/// Creates or changes a Guild Wars 2 backup. With `chooseInstall`, Rust
/// opens a folder dialog for the install folder first; `None` when the user
/// cancelled it. Allowed by `allow-save-gw2-backup-job`.
#[tauri::command]
pub async fn save_gw2_backup_job(
    window: tauri::WebviewWindow,
    backups: State<'_, Arc<Backups>>,
    accounts: State<'_, Arc<CloudAccounts>>,
    job: Gw2JobInput,
) -> Result<Option<JobConfig>, CommandError> {
    let chosen = if job.choose_install {
        match choose_install(&window).await {
            Some(dir) => Some(dir),
            None => return Ok(None),
        }
    } else {
        None
    };
    let app = window.app_handle().clone();
    let (b, a) = (Arc::clone(&backups), Arc::clone(&accounts));
    let config = crate::cloud::dashboard::blocking_pub(move || {
        let existing = b.jobs()?;
        let id = crate::backup::job_id(job.id.clone(), &job.name, &existing)?;
        let before = existing.iter().find(|j| j.id == id);
        if before.is_some_and(|j| j.folders.is_none()) {
            return Err(CommandError::new(
                ErrorKind::InvalidInput,
                "this backup is not a Guild Wars 2 backup",
            ));
        }
        let install = match chosen {
            Some(dir) if has_game(&dir) => dir.to_string_lossy().into_owned(),
            Some(_) => {
                return Err(CommandError::new(
                    ErrorKind::InvalidInput,
                    format!("this folder has no {}", model::EXECUTABLE),
                ));
            }
            None => match before.and_then(install_of).or_else(|| find_install().0) {
                Some(dir) => dir,
                None => {
                    return Err(CommandError::new(
                        ErrorKind::InvalidInput,
                        "Guild Wars 2 was not found on this computer; choose its folder",
                    ));
                }
            },
        };
        let folders = find_folders(&app);
        let bucket = crate::backup::account_bucket(&a, &job.destination_account)?;
        let config = job_from_input(
            job,
            id,
            bucket,
            install,
            folders.documents.map(|f| f.path),
            folders.appdata.map(|f| f.path),
        );
        b.save(&config)?;
        Ok(config)
    })
    .await?;
    watch::refresh();
    Ok(Some(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::model::validate;

    fn input() -> Gw2JobInput {
        Gw2JobInput {
            id: None,
            name: " Guild Wars 2 ".into(),
            destination_account: "b2".into(),
            destination_prefix: "gw2/".into(),
            keybinds: true,
            graphics: true,
            screenshots: false,
            after_game_closes: true,
            retention: Retention {
                keep_last: 10,
                keep_daily: 0,
                keep_weekly: 0,
            },
            suspicious_percent: 30,
            choose_install: false,
        }
    }

    fn abs(p: &str) -> String {
        if cfg!(windows) {
            format!(r"C:\{p}")
        } else {
            format!("/{p}")
        }
    }

    #[test]
    fn a_job_keeps_three_folders_and_only_the_install_is_required() {
        let job = job_from_input(
            input(),
            "guild-wars-2".into(),
            "bucket".into(),
            abs("gw2"),
            Some(abs("docs/Guild Wars 2")),
            Some(abs("roaming/Guild Wars 2")),
        );
        validate(&job).unwrap();
        assert_eq!(job.name, "Guild Wars 2");
        assert_eq!(job.interval_hours, 0);
        assert!(!crate::backup::model::same_account(&job));
        let f = job.folders.as_ref().unwrap();
        let roots: Vec<(&str, bool)> = f
            .roots
            .iter()
            .map(|r| (r.name.as_str(), r.required))
            .collect();
        assert_eq!(
            roots,
            [("install", true), ("documents", false), ("appdata", false)]
        );
        assert!(f.after_game_closes());
        assert!(f.includes("documents", "InputBinds/a.xml", false));
        assert!(!f.includes("documents", "Screens/a.jpg", false));
        assert_eq!(install_of(&job).as_deref(), Some(abs("gw2").as_str()));
    }

    #[test]
    fn a_job_without_its_folders_or_with_a_source_bucket_is_refused() {
        let mut job = job_from_input(
            input(),
            "gw2".into(),
            "bucket".into(),
            "relative".into(),
            None,
            None,
        );
        assert!(validate(&job).is_err(), "a relative path");
        job.folders.as_mut().unwrap().roots[0].path = abs("gw2");
        validate(&job).unwrap();
        job.source.account = "b2".into();
        job.source.bucket = "x".into();
        assert!(validate(&job).is_err(), "a source bucket");
    }
}

/// Reads this computer's registry: run on demand where the game is
/// installed (`cargo test --lib -- --ignored gw2::on_this_computer`).
#[cfg(all(test, windows))]
mod on_this_computer {
    #[test]
    #[ignore = "needs Guild Wars 2 installed"]
    fn the_install_folder_is_found_in_the_registry() {
        let (dir, how) = super::find_install();
        eprintln!("guild wars 2: {dir:?} ({how})");
        assert_eq!(how, "registry");
        assert!(super::has_game(std::path::Path::new(&dir.unwrap())));
    }

    /// The folders of this computer as a Guild Wars 2 backup would read
    /// them (`%USERPROFILE%\Documents`, `%APPDATA%`), every option on.
    pub(crate) fn folders() -> crate::backup::model::FolderSource {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let documents = std::env::var("SOTYWARE_IT_GW2_DOCUMENTS")
            .unwrap_or_else(|_| format!(r"{}\Documents\Guild Wars 2", env("USERPROFILE")));
        let job = super::job_from_input(
            super::Gw2JobInput {
                id: None,
                name: "Guild Wars 2".into(),
                destination_account: String::new(),
                destination_prefix: String::new(),
                keybinds: true,
                graphics: true,
                screenshots: true,
                after_game_closes: false,
                retention: Default::default(),
                suspicious_percent: 30,
                choose_install: false,
            },
            "guild-wars-2".into(),
            String::new(),
            super::find_install().0.expect("guild wars 2 is installed"),
            Some(documents),
            Some(format!(r"{}\Guild Wars 2", env("APPDATA"))),
        );
        job.folders.expect("folders")
    }

    /// Reads only: what a backup of this computer's folders would hold.
    #[test]
    #[ignore = "needs Guild Wars 2 installed"]
    fn what_a_backup_would_keep_here() {
        let f = folders();
        let listed = crate::backup::engine::list_folders(
            &f,
            &crate::backup::engine::Cancel::default(),
            crate::backup::engine::MAX_OBJECTS,
        )
        .unwrap();
        let mut by: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
        for l in &listed {
            let mut parts = l.key.splitn(3, '/');
            let head = format!(
                "{}/{}",
                parts.next().unwrap_or(""),
                parts.next().unwrap_or("")
            );
            let e = by.entry(head).or_default();
            e.0 += 1;
            e.1 += l.size;
        }
        for (k, (n, b)) in &by {
            eprintln!("{k}: {n} files, {:.1} MB", *b as f64 / 1e6);
        }
        let total: u64 = listed.iter().map(|l| l.size).sum();
        eprintln!(
            "total: {} files, {:.1} MB",
            listed.len(),
            total as f64 / 1e6
        );
        assert!(listed.iter().any(|l| l.key == "install/d3d11.dll"));
        assert!(
            !listed
                .iter()
                .any(|l| l.key.contains("cbtlogs") || l.key.ends_with("Gw2.dat"))
        );
    }
}
