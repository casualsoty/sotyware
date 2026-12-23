//! Where addresses roughly are (ADR-078): DB-IP's free city database,
//! downloaded once the user asks for it, kept in one file on this computer
//! and only ever read here. No address leaves the computer to be located.

use std::fs::File;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::cloudflare;

/// Where DB-IP publishes a new file each month (CC BY 4.0).
pub const SERVICE: &str = "https://download.db-ip.com/free";
/// The link its licence asks for.
pub const SOURCE: &str = "https://db-ip.com";
/// What its files say they are.
const DATABASE_TYPE: &str = "DBIP-City-Lite";
/// How the name of every file kept here starts, unfinished ones too.
pub const FILES: &str = "network-locations";
const PREFIX: &str = "network-locations-";
const SUFFIX: &str = ".mmdb";
const DOWNLOAD: &str = "network-locations.download";
const UNPACKED: &str = "network-locations.unpacked";
/// Several times today's sizes (59 and 125 MB): a wrong file ends there.
const MAX_DOWNLOAD: u64 = 300_000_000;
const MAX_UNPACKED: u64 = 700_000_000;
/// How long the server may send nothing.
const STALLED: Duration = Duration::from_secs(30);
/// How often a waiting download looks whether it was cancelled.
const TICK: Duration = Duration::from_millis(300);
pub const CANCELLED: &str = "the download was cancelled";

/// Roughly where an address is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
    pub city: Option<String>,
    /// Two letters.
    pub country: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// `2026-12`.
    pub month: String,
    pub bytes: u64,
    /// A later month has begun, so newer data is probably out.
    pub outdated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloading {
    pub received: u64,
    pub total: Option<u64>,
}

/// What `location_data_status` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationStatus {
    pub installed: Option<Installed>,
    pub downloading: Option<Downloading>,
}

/// A running download, seen by the page and by whoever cancels it.
#[derive(Default)]
pub struct Transfer {
    cancelled: AtomicBool,
    received: AtomicU64,
    /// 0: not known.
    total: AtomicU64,
}

impl Transfer {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(CANCELLED.to_owned())
        } else {
            Ok(())
        }
    }

    pub fn progress(&self) -> Downloading {
        let total = self.total.load(Ordering::Relaxed);
        Downloading {
            received: self.received.load(Ordering::Relaxed),
            total: (total > 0).then_some(total),
        }
    }
}

/// The month of a time (UTC) and the one before it, as `YYYY-MM`.
fn months(now_ms: i64) -> [String; 2] {
    // Civil from days (proleptic Gregorian), years starting in March.
    let days = now_ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mp = (5 * (doe - (365 * yoe + yoe / 4 - yoe / 100)) + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let before = if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    };
    [(year, month), before].map(|(y, m)| format!("{y:04}-{m:02}"))
}

/// The month in one of our file names.
fn month_in(name: &str) -> Option<&str> {
    let m = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (m.len() == 7 && m.as_bytes()[4] == b'-' && digits(m.get(..4)?) && digits(m.get(5..)?))
        .then_some(m)
}

/// The data on this computer, in the app's own data folder.
pub struct Locations {
    folder: Result<PathBuf, String>,
    /// Held while files are replaced or read.
    files: Mutex<()>,
}

impl Locations {
    pub fn new(folder: Result<PathBuf, String>) -> Self {
        Self {
            folder,
            files: Mutex::default(),
        }
    }

    fn folder(&self) -> Result<&Path, String> {
        self.folder.as_deref().map_err(Clone::clone)
    }

    /// Every month kept, newest first; normally one.
    fn kept(&self) -> Result<Vec<(String, PathBuf)>, String> {
        let folder = self.folder()?;
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("the location data could not be read: {e}")),
        };
        let mut kept: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                Some((month_in(name.to_str()?)?.to_owned(), e.path()))
            })
            .collect();
        kept.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(kept)
    }

    pub fn installed(&self, now_ms: i64) -> Result<Option<Installed>, String> {
        let Some((month, path)) = self.kept()?.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(Installed {
            bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            outdated: month < months(now_ms)[0],
            month,
        }))
    }

    /// Removes the data and what an interrupted download left.
    pub fn delete(&self) -> Result<(), String> {
        let _files = super::lock(&self.files);
        for (_, path) in self.kept()? {
            std::fs::remove_file(path)
                .map_err(|e| format!("the location data could not be deleted: {e}"))?;
        }
        self.clean();
        Ok(())
    }

    fn clean(&self) {
        if let Ok(folder) = self.folder() {
            for name in [DOWNLOAD, UNPACKED] {
                let _ = std::fs::remove_file(folder.join(name));
            }
        }
    }

    /// Where each address is, as far as the data tells; `None` for one that
    /// is no public address.
    pub fn locate(&self, addresses: &[String]) -> Result<Vec<Option<Place>>, String> {
        let _files = super::lock(&self.files);
        let (_, path) = self
            .kept()?
            .into_iter()
            .next()
            .ok_or("the location data is not downloaded")?;
        // Read whole and dropped again: only for as long as it is asked.
        let reader = maxminddb::Reader::open_readfile(path)
            .map_err(|e| format!("the location data is damaged: {e}"))?;
        Ok(addresses
            .iter()
            .map(|a| place(&reader, a.parse().ok()?))
            .collect())
    }

    /// Downloads this month's data, or last month's while this one's is not
    /// out, and replaces what is there once the new file is complete.
    pub async fn download(
        &self,
        base: &str,
        https_only: bool,
        now_ms: i64,
        transfer: &Transfer,
    ) -> Result<(), String> {
        let result = self.fetch(base, https_only, now_ms, transfer).await;
        self.clean();
        result
    }

    async fn fetch(
        &self,
        base: &str,
        https_only: bool,
        now_ms: i64,
        transfer: &Transfer,
    ) -> Result<(), String> {
        let folder = self.folder()?;
        std::fs::create_dir_all(folder).map_err(|e| unwritable(&e))?;
        let client = cloudflare::client(None, https_only)?;
        for month in months(now_ms) {
            if self.kept()?.first().is_some_and(|(kept, _)| *kept >= month) {
                return Ok(());
            }
            transfer.check()?;
            let answer = client
                .get(format!("{base}/dbip-city-lite-{month}.mmdb.gz"))
                // Until the answer starts; its body has `STALLED`.
                .send();
            let answer = tokio::time::timeout(STALLED, answer)
                .await
                .map_err(|_| "the server did not answer in time".to_owned())?
                .map_err(|_| "DB-IP's server could not be reached; is this computer online?")?;
            match answer.status().as_u16() {
                200 => {}
                404 => continue,
                s => return Err(format!("DB-IP's server answered HTTP {s}")),
            }
            receive(answer, &folder.join(DOWNLOAD), transfer).await?;
            // Unpacking 125 MB takes about a second.
            let done = tokio::task::block_in_place(|| self.install(folder, &month, transfer));
            return done;
        }
        Err("DB-IP has no data for this month or the last".to_owned())
    }

    fn install(&self, folder: &Path, month: &str, transfer: &Transfer) -> Result<(), String> {
        let unpacked = folder.join(UNPACKED);
        unpack(&folder.join(DOWNLOAD), &unpacked, transfer)?;
        let reader = maxminddb::Reader::open_readfile(&unpacked)
            .map_err(|e| format!("DB-IP sent a damaged file: {e}"))?;
        if !reader.metadata().database_type.starts_with(DATABASE_TYPE) {
            return Err("DB-IP sent another kind of file".to_owned());
        }
        drop(reader);
        transfer.check()?;
        let _files = super::lock(&self.files);
        let older = self.kept()?;
        std::fs::rename(&unpacked, folder.join(format!("{PREFIX}{month}{SUFFIX}")))
            .map_err(|e| unwritable(&e))?;
        for (_, path) in older {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

fn unwritable(e: &std::io::Error) -> String {
    format!("the location data could not be saved: {e}")
}

async fn receive(
    mut answer: reqwest::Response,
    to: &Path,
    transfer: &Transfer,
) -> Result<(), String> {
    let expected = answer.content_length();
    transfer
        .total
        .store(expected.unwrap_or(0), Ordering::Relaxed);
    let mut file = File::create(to).map_err(|e| unwritable(&e))?;
    let mut last = Instant::now();
    let mut received = 0u64;
    loop {
        transfer.check()?;
        let chunk = match tokio::time::timeout(TICK, answer.chunk()).await {
            Err(_) if last.elapsed() < STALLED => continue,
            Err(_) => return Err("DB-IP's server stopped sending".to_owned()),
            Ok(chunk) => chunk.map_err(|_| "the connection to DB-IP's server broke")?,
        };
        let Some(chunk) = chunk else { break };
        last = Instant::now();
        received += chunk.len() as u64;
        if received > MAX_DOWNLOAD {
            return Err("DB-IP sent far more than expected".to_owned());
        }
        file.write_all(&chunk).map_err(|e| unwritable(&e))?;
        transfer.received.store(received, Ordering::Relaxed);
    }
    if expected.is_some_and(|n| n != received) {
        return Err("the connection to DB-IP's server broke".to_owned());
    }
    Ok(())
}

fn unpack(from: &Path, to: &Path, transfer: &Transfer) -> Result<(), String> {
    let file = File::open(from).map_err(|e| unwritable(&e))?;
    let mut packed = flate2::read::GzDecoder::new(std::io::BufReader::new(file));
    let mut out = File::create(to).map_err(|e| unwritable(&e))?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        transfer.check()?;
        let n = packed
            .read(&mut buffer)
            .map_err(|_| "DB-IP sent a damaged file")?;
        if n == 0 {
            return out.sync_all().map_err(|e| unwritable(&e));
        }
        size += n as u64;
        if size > MAX_UNPACKED {
            return Err("DB-IP sent far more than expected".to_owned());
        }
        out.write_all(&buffer[..n]).map_err(|e| unwritable(&e))?;
    }
}

fn place(reader: &maxminddb::Reader<Vec<u8>>, ip: IpAddr) -> Option<Place> {
    let found = reader.lookup(ip).ok()?;
    let record: maxminddb::geoip2::City<'_> = found.decode().ok()??;
    let (latitude, longitude) = (record.location.latitude?, record.location.longitude?);
    // 0, 0 stands for "unknown" (private addresses).
    let known = (-90.0..=90.0).contains(&latitude)
        && (-180.0..=180.0).contains(&longitude)
        && (latitude, longitude) != (0.0, 0.0);
    let text = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(str::to_owned);
    known.then(|| Place {
        latitude,
        longitude,
        city: text(record.city.names.english),
        country: text(record.country.iso_code).filter(|c| c != "ZZ"),
    })
}

#[cfg(test)]
pub mod tests {
    use axum::http::StatusCode;

    use super::*;

    /// 2026-12-23.
    pub const NOW: i64 = 1_798_000_000_000;

    /// The smallest database: 203.0.113.0/24 is in London.
    fn database(kind: &str) -> Vec<u8> {
        fn text(s: &str) -> Vec<u8> {
            let mut out = vec![0x40 | s.len() as u8];
            out.extend(s.as_bytes());
            out
        }
        fn double(v: f64) -> Vec<u8> {
            let mut out = vec![0x68];
            out.extend(v.to_be_bytes());
            out
        }
        fn map(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
            let mut out = vec![0xe0 | entries.len() as u8];
            for (k, v) in entries {
                out.extend(text(k));
                out.extend(v);
            }
            out
        }
        let u16_ = |v: u16| [vec![0xa2], v.to_be_bytes().to_vec()].concat();
        let u32_ = |v: u32| [vec![0xc4], v.to_be_bytes().to_vec()].concat();
        // Extended types: an empty array, a u64.
        let array = vec![0x00, 0x04];
        let u64_ = |v: u64| [vec![0x08, 0x02], v.to_be_bytes().to_vec()].concat();

        const NODES: u32 = 24;
        let network = u32::from_be_bytes([203, 0, 113, 0]);
        let mut out = Vec::new();
        for i in 0..NODES {
            let bit = (network >> (31 - i)) & 1;
            let next = if i + 1 == NODES { NODES + 16 } else { i + 1 };
            let sides = if bit == 0 {
                [next, NODES]
            } else {
                [NODES, next]
            };
            for side in sides {
                out.extend(&side.to_be_bytes()[1..]);
            }
        }
        out.extend([0; 16]);
        let names = map(&[("names", map(&[("en", text("London"))]))]);
        out.extend(map(&[
            ("city", names),
            ("country", map(&[("iso_code", text("GB"))])),
            (
                "location",
                map(&[("latitude", double(51.5)), ("longitude", double(-0.1))]),
            ),
        ]));
        out.extend(b"\xab\xcd\xefMaxMind.com");
        out.extend(map(&[
            ("binary_format_major_version", u16_(2)),
            ("binary_format_minor_version", u16_(0)),
            ("build_epoch", u64_(1_796_000_000)),
            ("database_type", text(kind)),
            ("description", map(&[])),
            ("ip_version", u16_(4)),
            ("languages", array),
            ("node_count", u32_(NODES)),
            ("record_size", u16_(24)),
        ]));
        out
    }

    fn packed(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// A stand-in for DB-IP that has one month.
    pub async fn server(month: &'static str, kind: &str) -> String {
        serve(month, packed(&database(kind))).await
    }

    async fn serve(month: &'static str, body: Vec<u8>) -> String {
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            let found = uri.path() == format!("/dbip-city-lite-{month}.mmdb.gz");
            let answer = if found {
                (StatusCode::OK, body.clone())
            } else {
                (StatusCode::NOT_FOUND, Vec::new())
            };
            async move { answer }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    /// A folder of its own, removed at the end.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("sotyware-locations-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn months_go_back_over_a_new_year() {
        assert_eq!(months(NOW), ["2026-12", "2026-11"]);
        assert_eq!(months(1_798_761_600_000), ["2027-01", "2026-12"]);
        assert_eq!(months(951_782_400_000), ["2000-02", "2000-01"]);
        assert_eq!(months(951_868_800_000), ["2000-03", "2000-02"]);
        assert_eq!(month_in("network-locations-2026-12.mmdb"), Some("2026-12"));
        assert_eq!(month_in("network-locations-..%2F..mmdb"), None);
        assert_eq!(month_in("network.sqlite3"), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn downloaded_data_locates_public_addresses_until_deleted() {
        let folder = Folder::new("whole");
        let l = Locations::new(Ok(folder.0.clone()));
        assert_eq!(l.installed(NOW).unwrap(), None);
        assert!(l.locate(&[]).unwrap_err().contains("not downloaded"));

        // December's is not out yet: November's is taken.
        let base = server("2026-11", "DBIP-City-Lite").await;
        let t = Transfer::default();
        l.download(&base, false, NOW, &t).await.unwrap();
        let kept = l.installed(NOW).unwrap().unwrap();
        assert_eq!((kept.month.as_str(), kept.outdated), ("2026-11", true));
        assert_eq!(folder.names(), ["network-locations-2026-11.mmdb"]);
        assert_eq!(t.progress().total, Some(t.progress().received));

        let found = l
            .locate(&["203.0.113.9", "192.168.1.1", "nonsense"].map(String::from))
            .unwrap();
        let london = Place {
            latitude: 51.5,
            longitude: -0.1,
            city: Some("London".into()),
            country: Some("GB".into()),
        };
        assert_eq!(found, [Some(london), None, None]);

        // Then it is, and replaces the older one.
        let base = server("2026-12", "DBIP-City-Lite").await;
        l.download(&base, false, NOW, &Transfer::default())
            .await
            .unwrap();
        assert!(!l.installed(NOW).unwrap().unwrap().outdated);
        assert_eq!(folder.names(), ["network-locations-2026-12.mmdb"]);

        l.delete().unwrap();
        assert!(folder.names().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_bad_or_cancelled_download_leaves_what_was_there() {
        let folder = Folder::new("bad");
        let l = Locations::new(Ok(folder.0.clone()));
        let good = server("2026-11", "DBIP-City-Lite").await;
        l.download(&good, false, NOW, &Transfer::default())
            .await
            .unwrap();
        let cut = packed(&database("DBIP-City-Lite"));
        for (base, why) in [
            (server("2026-12", "Other").await, "another kind"),
            (serve("2026-12", b"<html>".to_vec()).await, "damaged"),
            (serve("2026-12", cut[..90].to_vec()).await, "damaged"),
        ] {
            let e = l
                .download(&base, false, NOW, &Transfer::default())
                .await
                .unwrap_err();
            assert!(e.contains(why), "{e}");
            assert_eq!(folder.names(), ["network-locations-2026-11.mmdb"]);
        }
        let cancelled = Transfer::default();
        cancelled.cancel();
        let base = server("2026-12", "DBIP-City-Lite").await;
        let e = l.download(&base, false, NOW, &cancelled).await.unwrap_err();
        assert_eq!(e, CANCELLED);
        let none = Locations::new(Ok(folder.0.join("empty")));
        let old = server("2020-01", "DBIP-City-Lite").await;
        let e = none
            .download(&old, false, NOW, &Transfer::default())
            .await
            .unwrap_err();
        assert!(e.contains("no data"), "{e}");
    }

    /// `src/network.ts` parses exactly these shapes.
    #[test]
    fn the_page_receives_these_shapes() {
        let s = LocationStatus {
            installed: Some(Installed {
                month: "2026-12".into(),
                bytes: 5,
                outdated: false,
            }),
            downloading: Some(Downloading {
                received: 1,
                total: None,
            }),
        };
        assert_eq!(
            serde_json::to_value(s).unwrap(),
            serde_json::json!({
                "installed": { "month": "2026-12", "bytes": 5, "outdated": false },
                "downloading": { "received": 1, "total": null },
            })
        );
        let p = Place {
            latitude: 1.5,
            longitude: 2.5,
            city: None,
            country: None,
        };
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            serde_json::json!({ "latitude": 1.5, "longitude": 2.5, "city": null, "country": null })
        );
    }

    /// DB-IP's real file, only when asked for by hand: 59 MB.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "downloads 59 MB from DB-IP"]
    async fn the_real_data_is_downloaded() {
        let folder = Folder::new("real");
        let l = Locations::new(Ok(folder.0.clone()));
        let started = Instant::now();
        l.download(
            SERVICE,
            true,
            crate::journal::now_ms(),
            &Transfer::default(),
        )
        .await
        .unwrap();
        println!("{:?} in {:?}", l.installed(NOW), started.elapsed());
        let started = Instant::now();
        let found = l
            .locate(&["1.1.1.1", "8.8.8.8", "195.66.224.1", "192.168.1.1"].map(String::from))
            .unwrap();
        println!("{found:?} in {:?}", started.elapsed());
        assert!(found[2].is_some() && found[3].is_none());
    }
}
