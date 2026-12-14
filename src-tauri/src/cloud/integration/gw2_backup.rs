//! Opt-in: a Guild Wars 2 backup of this computer's real folders into the
//! Backblaze B2 test bucket (ADR-065,
//! docs/development/testing.md#guild-wars-2-backups-at-backblaze), run
//! through the backup engine as the app runs it, then removed.
//!
//! `backblaze_b2_gw2_backup` backs up `Documents/Guild Wars 2` and
//! `%APPDATA%/Guild Wars 2` as they are, with a small game folder made of
//! copies of the add-on loader and the add-ons' top-level files (the whole
//! game folder would pass the account's daily class B cap), into the new
//! run prefix `sotyware-it/gw2-validation/<run id>/`. It checks the
//! verification, a second run that sends nothing and no `HeadObject` per
//! file, and
//! a restore compared byte for byte with the files, then deletes every
//! version under the run prefix by version id and lists it again: nothing
//! may be left. Files are only read; the restore goes into a temporary
//! folder. It prints counts, never a name.
//!
//! Safety: nothing is sent unless `SOTYWARE_IT_B2_GW2_CONFIRM=gw2-backup`
//! is set besides `--ignored` and the account variables; the run prefix
//! must be empty before the first write; the cleanup runs even when a check
//! failed; every request is made once (no retries against the caps).
//! `gw2_backup_scenario_against_the_test_server` runs the same scenario
//! against the in-process server in every `cargo test`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::s3::{ClientOptions, S3Store};
use super::super::test_server::{TempDir, TestServer};
use super::{Requests, b2_store, versions};
use crate::backup::engine::{self, Cancel, Ctx, Progress, Source, Target};
use crate::backup::model::{FolderSource, JobConfig, Retention, RunState};

const CONFIRM_VAR: &str = "SOTYWARE_IT_B2_GW2_CONFIRM";
const CONFIRM_VALUE: &str = "gw2-backup";
const ROOT: &str = "sotyware-it/gw2-validation/";
/// The game folder's top-level add-on files copied at most.
const MAX_ADDONS: usize = 40;

fn job(install: &Path, documents: &Path, appdata: &Path) -> JobConfig {
    crate::gw2::job_from_input(
        crate::gw2::Gw2JobInput {
            id: None,
            name: "Guild Wars 2".into(),
            destination_account: "it-b2".into(),
            destination_prefix: String::new(),
            keybinds: true,
            graphics: true,
            screenshots: true,
            after_game_closes: false,
            retention: Retention::default(),
            suspicious_percent: 30,
            choose_install: false,
        },
        "guild-wars-2".into(),
        String::new(),
        install.to_string_lossy().into_owned(),
        Some(documents.to_string_lossy().into_owned()),
        Some(appdata.to_string_lossy().into_owned()),
    )
}

/// Every request's method, counted.
fn methods(requests: &[String]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for r in requests {
        let method = r.split(' ').next().unwrap_or_default().to_owned();
        *out.entry(method).or_insert(0) += 1;
    }
    out
}

/// What the scenario saw, for the caller to report.
struct Outcome {
    files: usize,
    bytes: u64,
    first: BTreeMap<String, usize>,
    second: BTreeMap<String, usize>,
    restore: BTreeMap<String, usize>,
}

/// Backs `folders` up to `bucket/prefix` twice, verifies, restores into a
/// temporary folder and compares. Panics on a failed check.
async fn scenario(
    store: &S3Store,
    requests: &Requests,
    bucket: &str,
    prefix: &str,
    job: &JobConfig,
) -> Outcome {
    let folders: &FolderSource = job.folders.as_ref().expect("a backup of folders");
    let spool = TempDir::new("gw2-it-spool");
    let cancel = Cancel::default();
    let mut progress = |_: Progress| {};
    let mut ctx = Ctx {
        dest: store,
        dest_bucket: bucket,
        dest_prefix: prefix,
        spool: &spool.path(""),
        cancel: &cancel,
        journal: None,
        progress: &mut progress,
    };
    let listed = engine::list_folders(folders, &cancel, engine::MAX_OBJECTS).unwrap();
    let bytes: u64 = listed.iter().map(|l| l.size).sum();
    assert!(!listed.is_empty(), "there is something to back up");
    requests.take();

    let first = engine::run(&mut ctx, &Source::Folders(folders), job).await;
    assert_eq!(
        first.state,
        RunState::Completed,
        "{:?} {:?}",
        first.error,
        first.object_errors
    );
    assert_eq!(first.stats.new as usize, listed.len());
    let key = first.snapshot.clone().expect("a snapshot");
    let v = engine::verify(&mut ctx, &key, false).await.unwrap();
    assert!(v.passed, "{v:?}");
    let first_requests = methods(&requests.take());

    let second = engine::run(&mut ctx, &Source::Folders(folders), job).await;
    assert_eq!(second.state, RunState::Completed, "{:?}", second.error);
    assert_eq!(
        second.stats.transferred, 0,
        "nothing changed, nothing is sent"
    );
    let key = second.snapshot.clone().expect("a second snapshot");
    let v = engine::verify(&mut ctx, &key, false).await.unwrap();
    assert!(v.passed, "{v:?}");
    let second_requests = methods(&requests.take());
    // The repository descriptor and the manifest's upload (its existence
    // check and its check afterwards): never one per file.
    assert!(
        second_requests.get("HEAD").copied().unwrap_or(0) <= 3
            && second_requests.get("PUT").copied().unwrap_or(0) == 1,
        "a run that changes nothing writes only its manifest: {second_requests:?}"
    );

    let target = TempDir::new("gw2-it-restore");
    let manifest = engine::read_manifest(&ctx, &key).await.unwrap();
    let restored = engine::restore(&mut ctx, &manifest, "", &Target::Local(&target.path("")))
        .await
        .unwrap();
    assert_eq!(restored.restored as usize, listed.len(), "{restored:?}");
    let restore_requests = methods(&requests.take());
    for l in &listed {
        let (root, rel) = l.key.split_once('/').unwrap();
        let original: PathBuf = folders
            .roots
            .iter()
            .find(|r| r.name == root)
            .map(|r| Path::new(&r.path).join(rel))
            .unwrap();
        let copy = target.path(&l.key);
        assert!(
            fs::read(&original).unwrap() == fs::read(&copy).unwrap(),
            "a restored file differs from its original"
        );
    }
    Outcome {
        files: listed.len(),
        bytes,
        first: first_requests,
        second: second_requests,
        restore: restore_requests,
    }
}

/// Deletes every version and delete marker under `prefix` by version id
/// (everything there is this run's: it was empty before), then lists it
/// again; returns how many were deleted and how many are left.
async fn cleanup(store: &S3Store, bucket: &str, prefix: &str) -> (usize, usize) {
    assert!(prefix.starts_with(ROOT) && prefix.len() > ROOT.len() + 1);
    let found = versions(store, bucket, prefix).await;
    for (key, version, _) in &found {
        if let Err(e) = store.delete_object(bucket, key, Some(version)).await {
            eprintln!("CLEANUP FAILED: one version: {e}");
        }
    }
    (found.len(), versions(store, bucket, prefix).await.len())
}

fn options() -> ClientOptions {
    ClientOptions {
        max_attempts: 1,
        ..ClientOptions::default()
    }
}

/// Copies the add-on loader and up to [`MAX_ADDONS`] top-level files of
/// `addons/` from the real game folder into `into`.
fn small_game_folder(real: &Path, into: &Path) {
    fs::create_dir_all(into.join("addons")).unwrap();
    fs::copy(real.join("d3d11.dll"), into.join("d3d11.dll")).unwrap();
    let mut names: Vec<_> = fs::read_dir(real.join("addons"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name())
        .collect();
    names.sort();
    for n in names.into_iter().take(MAX_ADDONS) {
        fs::copy(real.join("addons").join(&n), into.join("addons").join(&n)).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opt-in: writes to the Backblaze B2 test bucket; reads this computer's Guild Wars 2 folders; also needs SOTYWARE_IT_B2_GW2_CONFIRM"]
async fn backblaze_b2_gw2_backup() {
    if std::env::var(CONFIRM_VAR).ok().as_deref() != Some(CONFIRM_VALUE) {
        panic!(
            "set {CONFIRM_VAR}={CONFIRM_VALUE} to let this test write to the Backblaze B2 test bucket; nothing was sent"
        );
    }
    let (t, resolved, creds, _) = b2_store();
    let requests = Requests::default();
    let store = std::sync::Arc::new(
        S3Store::new(resolved, creds, options()).with_interceptor(requests.clone()),
    );
    let env = |k: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k}")));
    let real_install = PathBuf::from(
        crate::gw2::find_install()
            .0
            .expect("Guild Wars 2 is installed"),
    );
    let documents = env("USERPROFILE").join("Documents").join("Guild Wars 2");
    let appdata = env("APPDATA").join("Guild Wars 2");
    let game = TempDir::new("gw2-it-game");
    small_game_folder(&real_install, &game.path("Guild Wars 2"));
    let job = job(&game.path("Guild Wars 2"), &documents, &appdata);

    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        .to_string();
    let prefix = format!("{ROOT}{run}/");
    assert!(
        versions(&store, &t.bucket, &prefix).await.is_empty(),
        "the run prefix is new; nothing was sent"
    );
    let checks = {
        let (store, requests, bucket, prefix, job) = (
            std::sync::Arc::clone(&store),
            requests.clone(),
            t.bucket.clone(),
            prefix.clone(),
            job.clone(),
        );
        tokio::spawn(async move { scenario(&store, &requests, &bucket, &prefix, &job).await })
    };
    let result = checks.await;
    let (deleted, left) = cleanup(&store, &t.bucket, &prefix).await;
    println!("cleanup: {deleted} versions deleted, {left} left");
    match result {
        Ok(o) => println!(
            "gw2 backup: {} files, {:.1} MB; requests: first run and verification {:?}, second run and verification {:?}, restore {:?}",
            o.files,
            o.bytes as f64 / 1e6,
            o.first,
            o.second,
            o.restore
        ),
        Err(e) => {
            assert_eq!(left, 0, "the cleanup left versions behind");
            std::panic::resume_unwind(e.into_panic());
        }
    }
    assert_eq!(left, 0, "the cleanup left versions behind");
}

#[tokio::test(flavor = "multi_thread")]
async fn gw2_backup_scenario_against_the_test_server() {
    const BUCKET: &str = "gw2-it";
    let (server, _versions) = TestServer::start_versioned("key", "secret", &[(BUCKET, true)]).await;
    let requests = Requests::default();
    let store = S3Store::new(
        server.resolved("it", &[BUCKET]),
        server.credentials(),
        options(),
    )
    .with_interceptor(requests.clone());
    let files = TempDir::new("gw2-it-files");
    for (rel, size) in [
        ("Guild Wars 2/d3d11.dll", 7_000),
        ("Guild Wars 2/addons/arcdps.dll", 20_000),
        ("Guild Wars 2/Gw2.dat", 1_000),
        ("Documents/addons/blishhud/settings.json", 300),
        ("Documents/InputBinds/soty.xml", 200),
        ("Documents/Screens/gw001.jpg", 9_000),
        ("Roaming/GFXSettings.Gw2-64.exe.xml", 400),
        ("Roaming/Local.dat", 100),
    ] {
        let path = files.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![size as u8; size]).unwrap();
    }
    let job = job(
        &files.path("Guild Wars 2"),
        &files.path("Documents"),
        &files.path("Roaming"),
    );
    let prefix = format!("{ROOT}test/");
    let o = scenario(&store, &requests, BUCKET, &prefix, &job).await;
    assert_eq!(o.files, 6, "the game and the saved login are never kept");
    // Each new file: the upload's existence check and its check afterwards;
    // the repository descriptor (written on the first run) and the manifest
    // add five.
    assert!(
        o.first.get("HEAD").is_some_and(|&n| n <= 2 * 6 + 5),
        "{:?}",
        o.first
    );
    assert_eq!(cleanup(&store, BUCKET, &prefix).await.1, 0);
}
