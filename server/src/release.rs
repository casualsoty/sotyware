//! Releases of the service installed from the app (ADR-080). A package is
//! accepted only with the signed manifest of a sotyware release
//! (`latest.json`, ADR-033, the key in `src-tauri/update-key.pub`), whose
//! `linux-x86_64-server` entry names its SHA-256. It is checked when it
//! arrives and again before every start, so a file changed on the disk
//! never runs.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The platform key of the service's package in the manifest.
pub const TARGET: &str = "linux-x86_64-server";

const BINARY: &str = "sotyware-server";
const MANIFEST: &str = "latest.json";
const SIGNATURE: &str = "latest.json.sig";
/// Marks a release that answered after its first start.
const PROVEN: &str = "proven";
/// Marks a release that did not; it is never started again.
const FAILED: &str = "failed";

/// The release key's public half, compiled in. A debug build takes the
/// one a test names instead.
pub fn production_key() -> Option<String> {
    #[cfg(debug_assertions)]
    if let Ok(k) = std::env::var("SOTYWARE_UPDATE_PUBKEY")
        && !k.is_empty()
    {
        return Some(k);
    }
    include_str!("../../src-tauri/update-key.pub")
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
}

#[derive(Deserialize)]
struct Manifest {
    format: String,
    #[serde(rename = "formatVersion")]
    format_version: u32,
    channel: String,
    version: Version,
    platforms: std::collections::BTreeMap<String, Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    sha256: String,
}

fn minisign_text(value: &str) -> Result<String, String> {
    let t = value.trim();
    if t.starts_with("untrusted comment:") {
        return Ok(t.to_owned());
    }
    B64.decode(t)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| "the key or signature is not readable".to_owned())
}

/// The version `manifest` describes, if the release key signed it and it
/// names exactly this package.
pub fn verify(
    manifest: &[u8],
    signature: &str,
    package: &[u8],
    key: &str,
) -> Result<Version, String> {
    let key = minisign_verify::PublicKey::decode(&minisign_text(key)?)
        .map_err(|_| "the release key is not readable".to_owned())?;
    let unsigned = || "the update is not signed by sotyware's release key".to_owned();
    let signature =
        minisign_verify::Signature::decode(&minisign_text(signature)?).map_err(|_| unsigned())?;
    key.verify(manifest, &signature, false)
        .map_err(|_| unsigned())?;
    let m: Manifest = serde_json::from_slice(manifest)
        .map_err(|e| format!("the update's description is not valid: {e}"))?;
    if m.format != "sotyware-update" || m.format_version != 1 || m.channel != "stable" {
        return Err("the update's description is of another kind".into());
    }
    let entry = m
        .platforms
        .get(TARGET)
        .ok_or("this release has no package for the server")?;
    let got: String = Sha256::digest(package)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !got.eq_ignore_ascii_case(&entry.sha256) {
        return Err("the package does not match its signed description".into());
    }
    Ok(m.version)
}

/// Creates a folder only this user can open.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
        .map_err(|e| format!("cannot create {}: {e}", dir.display()))
}

/// Removes all but the `keep` last files of `dir` whose name starts with
/// `prefix`, by modification time.
pub fn keep_newest(dir: &Path, prefix: &str, keep: usize) -> Result<(), String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(extra) {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The installed releases: `<dir>/<version>/`.
#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
    pub key: String,
}

/// An installed release whose files were just verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: Version,
    pub binary: PathBuf,
    /// Whether it answered after an earlier start.
    pub proven: bool,
}

impl Store {
    fn folder(&self, version: &Version) -> PathBuf {
        self.dir.join(version.to_string())
    }

    /// Verifies and installs a release newer than `running`. It is started
    /// by the supervisor, not here.
    pub fn install(
        &self,
        manifest: &[u8],
        signature: &str,
        package: &[u8],
        running: &Version,
    ) -> Result<Version, String> {
        let version = verify(manifest, signature, package, &self.key)?;
        if version <= *running {
            return Err(format!(
                "version {version} is not newer than the running {running}"
            ));
        }
        private_dir(&self.dir)?;
        let incoming = self.dir.join("incoming");
        let _ = std::fs::remove_dir_all(&incoming);
        private_dir(&incoming)?;
        let write = |name: &str, bytes: &[u8], mode: u32| -> std::io::Result<()> {
            use std::io::Write;
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, mode);
            #[cfg(not(unix))]
            let _ = mode;
            let mut f = o.open(incoming.join(name))?;
            f.write_all(bytes)?;
            f.sync_all()
        };
        write(MANIFEST, manifest, 0o600)
            .and_then(|()| write(SIGNATURE, signature.as_bytes(), 0o600))
            .and_then(|()| write(BINARY, package, 0o700))
            .map_err(|e| format!("cannot store the update: {e}"))?;
        // One that failed before may be sent again.
        let folder = self.folder(&version);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::rename(&incoming, &folder).map_err(|e| format!("cannot store the update: {e}"))?;
        Ok(version)
    }

    fn read(&self, folder: &Path) -> Result<Installed, String> {
        let file = |name: &str| std::fs::read(folder.join(name)).map_err(|e| e.to_string());
        let signature = String::from_utf8(file(SIGNATURE)?).map_err(|e| e.to_string())?;
        let version = verify(&file(MANIFEST)?, &signature, &file(BINARY)?, &self.key)?;
        if self.folder(&version) != folder {
            return Err("it is in another version's folder".into());
        }
        Ok(Installed {
            version,
            binary: folder.join(BINARY),
            proven: folder.join(PROVEN).exists(),
        })
    }

    /// The newest release newer than `than` that verifies and did not fail.
    pub fn newest(&self, than: &Version) -> Option<Installed> {
        std::fs::read_dir(&self.dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p.join(FAILED).exists()
                    && p.file_name()
                        .and_then(|n| Version::parse(n.to_str()?).ok())
                        .is_some_and(|v| v > *than)
            })
            .filter_map(|p| {
                self.read(&p)
                    .inspect_err(|e| {
                        eprintln!("sotyware-server: {} is not used: {e}", p.display());
                    })
                    .ok()
            })
            .max_by(|a, b| a.version.cmp(&b.version))
    }

    pub fn mark(&self, version: &Version, proven: bool) -> Result<(), String> {
        let name = if proven { PROVEN } else { FAILED };
        std::fs::write(self.folder(version).join(name), b"").map_err(|e| e.to_string())
    }

    /// Removes the releases older than `version`, which has proven itself.
    pub fn remove_older(&self, version: &Version) {
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if e.file_name()
                .to_str()
                .and_then(|n| Version::parse(n).ok())
                .is_some_and(|v| v < *version)
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}
