//! How much space sotyware takes on the disk (ADR-079), for Settings ›
//! About & updates: the program and what it keeps in its own folders.
//! Measured when the page asks, reading names and sizes only. Folders the
//! user chose (sync folders, downloads) are theirs and not counted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{Manager, Runtime, State};

/// Sizes of the files, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSize {
    /// `None`: the program's own file could not be found or read.
    pub program: Option<u64>,
    /// Databases and unfinished backups: settings, notes, macros, history.
    pub data: u64,
    /// The Network page's downloaded location data (ADR-078).
    pub locations: u64,
    /// What the webview keeps, mostly its cache.
    pub webview: u64,
}

/// Where to look; managed state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskUsage {
    program: Vec<PathBuf>,
    /// Outer folders only, each once.
    folders: Vec<PathBuf>,
}

/// The files that are the program. An installed program's folder can be one
/// it shares (`/usr/bin`, a downloads folder), so that is never measured
/// whole: its file, its uninstaller and its licences are.
fn program_paths(
    exe: &Path,
    app_image: Option<PathBuf>,
    licenses: Option<PathBuf>,
) -> Vec<PathBuf> {
    // The mounted image shows its unpacked content; on the disk is one file.
    if let Some(image) = app_image {
        return vec![image];
    }
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app") && p.join("Contents").is_dir());
    if let Some(bundle) = bundle {
        return vec![bundle.to_path_buf()];
    }
    let mut paths = vec![exe.to_path_buf()];
    if cfg!(windows) {
        paths.push(exe.with_file_name("uninstall.exe"));
    }
    paths.extend(licenses);
    paths
}

/// Leaves out folders inside others: on Windows the cache folder is the
/// data folder.
fn outer(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for f in folders {
        if out.iter().any(|o| f.starts_with(o)) {
            continue;
        }
        out.retain(|o| !o.starts_with(&f));
        out.push(f);
    }
    out
}

/// The size of a file, or of every file in a folder. Links are not
/// followed; what cannot be read, or goes away meanwhile, counts nothing.
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total = 0;
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // Of the entry itself, not of what a link leads to.
            match entry.metadata() {
                Ok(m) if m.is_dir() => folders.push(entry.path()),
                Ok(m) if m.is_file() => total += m.len(),
                _ => {}
            }
        }
    }
    total
}

impl DiskUsage {
    /// `folders`: where this run keeps its data.
    pub fn new<R: Runtime>(app: &impl Manager<R>, folders: Vec<PathBuf>) -> Arc<Self> {
        let image = cfg!(target_os = "linux")
            .then(|| std::env::var_os("APPIMAGE"))
            .flatten()
            .map(PathBuf::from);
        let licenses = app.path().resource_dir().ok().map(|d| d.join("licenses"));
        let program = std::env::current_exe()
            .map(|exe| program_paths(&exe, image, licenses))
            .unwrap_or_default();
        Arc::new(Self {
            program,
            folders: outer(folders),
        })
    }

    fn measure(&self) -> AppSize {
        let program: u64 = self.program.iter().map(|p| size_of(p)).sum();
        let mut size = AppSize {
            program: (program > 0).then_some(program),
            ..AppSize::default()
        };
        for folder in &self.folders {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let bytes = size_of(&entry.path());
                if name.starts_with(crate::network::location::FILES) {
                    size.locations += bytes;
                } else if name.contains(".sqlite3") || name == "backup-spool" {
                    size.data += bytes;
                } else {
                    size.webview += bytes;
                }
            }
        }
        size
    }
}

/// Where the webview keeps files outside the data folder: macOS only, and
/// the cache folder elsewhere if there is one.
#[cfg(not(feature = "test-profile"))]
pub fn webview_folders<R: Runtime>(app: &impl Manager<R>) -> Vec<PathBuf> {
    let mut folders: Vec<_> = app.path().app_cache_dir().into_iter().collect();
    if cfg!(target_os = "macos")
        && let Ok(home) = app.path().home_dir()
    {
        folders.push(home.join("Library/WebKit").join(&app.config().identifier));
    }
    folders
}

/// Allowed by `allow-app-size`.
#[tauri::command]
pub async fn app_size(usage: State<'_, Arc<DiskUsage>>) -> Result<AppSize, String> {
    let usage = Arc::clone(&usage);
    tokio::task::spawn_blocking(move || usage.measure())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("sotyware-size-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, bytes: usize) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![0; bytes]).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn files_are_counted_once_and_by_what_they_are() {
        let f = Folder::new("kinds");
        let exe = f.file("bin/sotyware", 1000);
        f.file("bin/another-program", 5000);
        f.file("lib/licenses/a.txt", 10);
        f.file("data/notes.sqlite3", 100);
        f.file("data/notes.sqlite3-wal", 20);
        f.file("data/backup-spool/part", 3);
        f.file("data/network-locations-2026-12.mmdb", 400);
        f.file("data/WebKitCache/deep/er/x", 7);
        f.file("data/hsts-storage.sqlite", 1);
        let data = f.0.join("data");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&f.0, data.join("link")).unwrap();
        let usage = DiskUsage {
            program: program_paths(&exe, None, Some(f.0.join("lib/licenses"))),
            // As on Windows: the same folder twice, and one inside it.
            folders: outer(vec![data.join("WebKitCache"), data.clone(), data]),
        };
        assert_eq!(
            usage.measure(),
            AppSize {
                program: Some(1010),
                data: 123,
                locations: 400,
                webview: 8,
            }
        );
    }

    #[test]
    fn a_bundle_or_an_image_is_the_whole_program() {
        let f = Folder::new("bundle");
        let exe = f.file("sotyware.app/Contents/MacOS/sotyware", 50);
        f.file("sotyware.app/Contents/Resources/icon.icns", 5);
        let bundle = program_paths(&exe, None, Some(f.0.clone()));
        assert_eq!(bundle, [f.0.join("sotyware.app")]);
        assert_eq!(size_of(&bundle[0]), 55);
        let image = f.file("sotyware.AppImage", 30);
        assert_eq!(program_paths(&exe, Some(image.clone()), None), [image]);
    }

    #[test]
    fn nothing_there_is_no_error() {
        let usage = DiskUsage {
            program: vec!["/nowhere/sotyware".into()],
            folders: vec!["/nowhere/data".into()],
        };
        assert_eq!(usage.measure(), AppSize::default());
    }

    /// `src/diskUsage.ts` parses exactly this shape.
    #[test]
    fn the_page_receives_this_shape() {
        assert_eq!(
            serde_json::to_value(AppSize::default()).unwrap(),
            serde_json::json!({ "program": null, "data": 0, "locations": 0, "webview": 0 })
        );
    }
}
