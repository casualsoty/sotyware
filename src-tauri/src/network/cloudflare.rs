//! The two things the Network page asks the internet for, only when the
//! user clicks (ADR-076): this connection's public addresses, and a speed
//! test. Both go to Cloudflare's speed test service over HTTPS, with
//! nothing in them but the request itself.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::model::{self, PublicAddress};

/// Cloudflare's speed test service.
pub const SERVICE: &str = "https://speed.cloudflare.com";

/// How a test runs; shorter in the tests.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    /// How long each direction is measured, the start included.
    pub phase: Duration,
    /// The start of a phase, when the connections speed up: not counted.
    pub warm_up: Duration,
    pub connections: usize,
    pub pings: usize,
    /// What one request carries. A phase asks for as many as it has time for.
    pub request_bytes: u64,
    /// Where a phase ends early, so a fast connection does not use
    /// gigabytes.
    pub max_bytes: u64,
}

pub const PLAN: Plan = Plan {
    phase: Duration::from_secs(10),
    warm_up: Duration::from_secs(2),
    connections: 4,
    pings: 12,
    request_bytes: 25_000_000,
    max_bytes: 1_000_000_000,
};

const TICK: Duration = Duration::from_millis(200);

/// What a running test reports, in order.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "phase")]
pub enum Progress {
    Latency,
    /// Bits per second now, and how much of the phase is done (0 to 1).
    Download {
        speed: f64,
        done: f64,
    },
    Upload {
        speed: f64,
        done: f64,
    },
}

/// What a test measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub download: f64,
    pub upload: f64,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    pub bytes: u64,
    pub server: Option<String>,
}

pub(super) fn client(local: Option<IpAddr>, https_only: bool) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .use_preconfigured_tls(crate::account::client::tls_config()?)
        .https_only(https_only)
        .redirect(reqwest::redirect::Policy::none())
        // Which of the two kinds of address the connection uses.
        .local_address(local)
        .connect_timeout(Duration::from_secs(8))
        // No read timeout: it would also run while an upload is sent, whose
        // answer comes only after its last byte, and fail every connection
        // slower than a request's bytes in that time. A phase ends on its
        // own clock and the small requests have their own limits.
        .user_agent(concat!("sotyware/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

fn transport(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "the test server did not answer in time".to_owned()
    } else if e.is_connect() {
        "the test server could not be reached; is this computer online?".to_owned()
    } else {
        "the connection to the test server broke".to_owned()
    }
}

fn check(r: &reqwest::Response) -> Result<(), String> {
    match r.status().as_u16() {
        200..=299 => Ok(()),
        429 => Err("the test server refuses more tests for now; try again later".to_owned()),
        s => Err(format!("the test server answered HTTP {s}")),
    }
}

/// Which of Cloudflare's sites answers for the route's target, and the
/// address this computer is seen under there; asked of the target itself,
/// since another address may lead to another site.
pub async fn edge(base: &str, https_only: bool) -> Result<PublicAddress, String> {
    trace(&client(None, https_only)?, base).await
}

async fn trace(client: &reqwest::Client, base: &str) -> Result<PublicAddress, String> {
    let r = client
        .get(format!("{base}/cdn-cgi/trace"))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| transport(&e))?;
    check(&r)?;
    let text = r.text().await.map_err(|e| transport(&e))?;
    model::parse_trace(&text).ok_or_else(|| "the answer held no address".to_owned())
}

/// The addresses this computer is seen under. Most connections have an
/// IPv4 one; `ipv6` is missing on many.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAddresses {
    pub ipv4: Option<PublicAddress>,
    pub ipv6: Option<PublicAddress>,
}

/// Asks once over IPv4 and once over IPv6.
pub async fn public_addresses(base: &str, https_only: bool) -> Result<PublicAddresses, String> {
    let v4 = client(Some(Ipv4Addr::UNSPECIFIED.into()), https_only)?;
    let v6 = client(Some(Ipv6Addr::UNSPECIFIED.into()), https_only)?;
    let (v4, v6) = futures_join(trace(&v4, base), trace(&v6, base)).await;
    match (v4, v6) {
        (Err(e), Err(_)) => Err(e),
        (v4, v6) => Ok(PublicAddresses {
            ipv4: v4.ok(),
            ipv6: v6.ok(),
        }),
    }
}

/// Both at once, without `tokio`'s macros.
async fn futures_join<A, B>(a: impl Future<Output = A>, b: impl Future<Output = B>) -> (A, B) {
    let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(move |cx| {
        if ra.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            ra = Some(v);
        }
        if rb.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            rb = Some(v);
        }
        match (ra.take(), rb.take()) {
            (Some(x), Some(y)) => Poll::Ready((x, y)),
            (x, y) => {
                (ra, rb) = (x, y);
                Poll::Pending
            }
        }
    })
    .await
}

const CHUNK: usize = 16 * 1024;
static ZEROS: [u8; CHUNK] = [0; CHUNK];

/// An upload's body: zeros, counted as the connection takes them.
struct Upload {
    left: u64,
    sent: Arc<AtomicU64>,
}

impl http_body::Body for Upload {
    type Data = &'static [u8];
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        if self.left == 0 {
            return Poll::Ready(None);
        }
        let n = self.left.min(CHUNK as u64);
        self.left -= n;
        self.sent.fetch_add(n, Ordering::Relaxed);
        Poll::Ready(Some(Ok(http_body::Frame::data(&ZEROS[..n as usize]))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> http_body::SizeHint {
        http_body::SizeHint::with_exact(self.left)
    }
}

async fn download_once(
    client: &reqwest::Client,
    base: &str,
    bytes: u64,
    counter: &AtomicU64,
) -> Result<(), String> {
    let mut r = client
        .get(format!("{base}/__down?bytes={bytes}"))
        .send()
        .await
        .map_err(|e| transport(&e))?;
    check(&r)?;
    while let Some(chunk) = r.chunk().await.map_err(|e| transport(&e))? {
        counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    Ok(())
}

async fn upload_once(
    client: &reqwest::Client,
    base: &str,
    bytes: u64,
    counter: &Arc<AtomicU64>,
) -> Result<(), String> {
    let r = client
        .post(format!("{base}/__up"))
        .body(reqwest::Body::wrap(Upload {
            left: bytes,
            sent: Arc::clone(counter),
        }))
        // The answer comes only after the whole body: a slow connection
        // needs the time.
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| transport(&e))?;
    check(&r)
}

/// Stops the connections' tasks however the phase ends, cancelled too.
struct Tasks(Vec<tokio::task::JoinHandle<Result<(), String>>>);

impl Drop for Tasks {
    fn drop(&mut self) {
        for t in &self.0 {
            t.abort();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Down,
    Up,
}

/// Measures one direction: (bits per second after the warm-up, bytes used).
async fn measure(
    client: &reqwest::Client,
    base: &str,
    plan: Plan,
    direction: Direction,
    report: &(dyn Fn(Progress) + Send + Sync),
) -> Result<(f64, u64), String> {
    let counter = Arc::new(AtomicU64::new(0));
    let mut tasks = Tasks(
        (0..plan.connections)
            .map(|_| {
                let (client, base, counter) =
                    (client.clone(), base.to_owned(), Arc::clone(&counter));
                tokio::spawn(async move {
                    loop {
                        match direction {
                            Direction::Down => {
                                download_once(&client, &base, plan.request_bytes, &counter).await?
                            }
                            Direction::Up => {
                                upload_once(&client, &base, plan.request_bytes, &counter).await?
                            }
                        }
                    }
                })
            })
            .collect(),
    );
    let started = Instant::now();
    // Where measuring began, and the last reading for the speed now.
    let mut from: Option<(Instant, u64)> = None;
    let mut last = (started, 0u64);
    loop {
        tokio::time::sleep(TICK.min(plan.phase / 10)).await;
        let (now, bytes) = (Instant::now(), counter.load(Ordering::Relaxed));
        let elapsed = now - started;
        if from.is_none() && elapsed >= plan.warm_up {
            from = Some((now, bytes));
        }
        let speed = model::bits_per_second(bytes - last.1, (now - last.0).as_secs_f64());
        last = (now, bytes);
        let done = (elapsed.as_secs_f64() / plan.phase.as_secs_f64()).min(1.0);
        report(match direction {
            Direction::Down => Progress::Download { speed, done },
            Direction::Up => Progress::Upload { speed, done },
        });
        // A connection that failed ends the test: what the others carry is
        // no longer the whole speed.
        if let Some(i) = tasks.0.iter().position(|t| t.is_finished()) {
            return match tasks.0.swap_remove(i).await {
                Ok(Err(e)) => Err(e),
                _ => Err("the test ended unexpectedly".to_owned()),
            };
        }
        if elapsed >= plan.phase || bytes >= plan.max_bytes {
            // The cap may come before the warm-up ends.
            let (t, b) = from.filter(|f| f.0 < now).unwrap_or((started, 0));
            let speed = model::bits_per_second(bytes - b, (now - t).as_secs_f64());
            if bytes == b {
                return Err("no data came through".to_owned());
            }
            return Ok((speed, bytes));
        }
    }
}

/// Runs a whole test: response time, download, upload.
pub async fn speed_test(
    base: &str,
    https_only: bool,
    plan: Plan,
    report: &(dyn Fn(Progress) + Send + Sync),
) -> Result<Measured, String> {
    let client = client(None, https_only)?;
    report(Progress::Latency);
    // The first request opens the connection the pings then use.
    let server = trace(&client, base).await?.server;
    let mut times = Vec::with_capacity(plan.pings);
    for _ in 0..plan.pings {
        let t = Instant::now();
        let r = client
            .get(format!("{base}/__down?bytes=0"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|e| transport(&e))?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        check(&r)?;
        // Read to its end, so the connection is used again.
        r.bytes().await.map_err(|e| transport(&e))?;
    }
    let (latency_ms, jitter_ms) = model::latency(&times).ok_or("no response time")?;
    let (download, down_bytes) = measure(&client, base, plan, Direction::Down, report).await?;
    let (upload, up_bytes) = measure(&client, base, plan, Direction::Up, report).await?;
    Ok(Measured {
        download,
        upload,
        latency_ms,
        jitter_ms,
        bytes: down_bytes + up_bytes,
        server,
    })
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use axum::extract::{DefaultBodyLimit, Query};
    use axum::http::StatusCode;
    use axum::routing::{get, post};

    use super::*;

    pub const SHORT: Plan = Plan {
        phase: Duration::from_millis(600),
        warm_up: Duration::from_millis(100),
        connections: 2,
        pings: 3,
        request_bytes: 200_000,
        max_bytes: u64::MAX,
    };

    /// A local stand-in for the service; `down` answers `/__down`.
    pub async fn server(down: StatusCode) -> String {
        let app = axum::Router::new()
            .route(
                "/cdn-cgi/trace",
                get(|| async { "ip=203.0.113.7\ncolo=CDG\nloc=FR\n" }),
            )
            .route(
                "/__down",
                get(move |Query(q): Query<HashMap<String, usize>>| async move {
                    let n = q["bytes"];
                    // Pings always work; a refusal is for data.
                    let status = if n == 0 { StatusCode::OK } else { down };
                    (status, vec![0u8; n])
                }),
            )
            .route("/__up", post(|_: axum::body::Bytes| async { "" }))
            .layer(DefaultBodyLimit::disable());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    /// The answer to an upload comes after its last byte, which on an
    /// ordinary connection takes longer than 10 s (seen 2026-12-22).
    #[tokio::test(flavor = "multi_thread")]
    async fn an_upload_may_wait_long_for_its_answer() {
        let app = axum::Router::new().route(
            "/__up",
            post(|_: axum::body::Bytes| async {
                tokio::time::sleep(Duration::from_secs(11)).await;
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = client(None, false).unwrap();
        let counter = Arc::new(AtomicU64::new(0));
        upload_once(&client, &base, 1_000, &counter).await.unwrap();
        assert_eq!(counter.load(Ordering::Relaxed), 1_000);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_test_measures_both_directions_in_order() {
        let base = server(StatusCode::OK).await;
        let seen = Mutex::new(Vec::new());
        let m = speed_test(&base, false, SHORT, &|p| seen.lock().unwrap().push(p))
            .await
            .unwrap();
        assert!(m.download > 0.0 && m.upload > 0.0 && m.latency_ms > 0.0);
        assert!(m.bytes > 0);
        assert_eq!(m.server.as_deref(), Some("CDG"));
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen[0], Progress::Latency);
        let first_up = seen
            .iter()
            .position(|p| matches!(p, Progress::Upload { .. }))
            .unwrap();
        assert!(first_up > 1);
        assert!(
            seen[1..first_up]
                .iter()
                .all(|p| matches!(p, Progress::Download { .. }))
        );
        assert!(matches!(seen.last(), Some(Progress::Upload { done, .. }) if *done == 1.0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_phase_ends_at_the_data_limit() {
        let base = server(StatusCode::OK).await;
        let plan = Plan {
            phase: Duration::from_secs(30),
            max_bytes: 1,
            ..SHORT
        };
        let t = Instant::now();
        // The first look is after TICK, inside the warm-up's reach.
        speed_test(&base, false, plan, &|_| {}).await.unwrap();
        assert!(t.elapsed() < Duration::from_secs(20));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_refusal_is_told_in_words() {
        let base = server(StatusCode::TOO_MANY_REQUESTS).await;
        let e = speed_test(&base, false, SHORT, &|_| {}).await.unwrap_err();
        assert!(e.contains("try again later"), "{e}");
        let e = speed_test("http://127.0.0.1:9", false, SHORT, &|_| {})
            .await
            .unwrap_err();
        assert!(e.contains("could not be reached"), "{e}");
        assert!(speed_test(&base, true, SHORT, &|_| {}).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn each_kind_of_address_is_asked_for_on_its_own() {
        // The server listens on IPv4 only: there is no IPv6 answer.
        let base = server(StatusCode::OK).await;
        let a = public_addresses(&base, false).await.unwrap();
        assert_eq!(a.ipv4.unwrap().ip, "203.0.113.7");
        assert_eq!(a.ipv6, None);
        assert!(public_addresses("http://127.0.0.1:9", false).await.is_err());
    }
}
