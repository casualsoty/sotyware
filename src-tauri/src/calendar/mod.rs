//! The calendar (ADR-064): today's events from the user's Google Calendar
//! on the Overview page, added, changed and deleted from there.
//!
//! - *Linking.* `calendar_link` opens Google's sign-in in the browser
//!   (OAuth 2.0 for installed apps: PKCE, a redirect to a port on
//!   127.0.0.1 opened for this sign-in only). Google's answer carries a
//!   code that Rust exchanges for a refresh token. The page never sees a
//!   token or a code.
//! - *The link* (the refresh token and the Google account's address) is
//!   kept in the OS credential store (entry `google-calendar`), never in a
//!   file. Access tokens stay in memory.
//! - *With the sotyware account* the link is a setting record
//!   (`calendar-link:google`, [`crate::account::settings::CalendarLink`])
//!   in the end-to-end encrypted vault, so the account's other computers
//!   show the same calendar without linking again, and unlinking on one
//!   unlinks it on all. It syncs from [`SYNC_FROM_MS`], 30 days after the
//!   privacy notice announced it.
//! - *Editing* goes straight to Google with the event's `etag`: an event
//!   changed meanwhile elsewhere is refused, never overwritten.
//!
//! Only the feature `calendar` reads and edits events; linking, unlinking
//! and the status work whether or not it runs.

pub mod google;
pub mod model;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::Poll;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use tauri::State;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::cloud::dashboard::{CommandError, ErrorKind};
use crate::cloud::keyring::SecretStore;
use google::{ApiError, Google, GoogleConfig, events_path};
use model::{CalendarInfo, Event, EventDraft, Redirect};

/// From when the link syncs with the sotyware account: 2027-01-10 00:00
/// UTC, 30 days after the privacy notice announced it on 2026-12-11, as
/// the notice promises for every change (ADR-064).
pub const SYNC_FROM_MS: i64 = 1_799_539_200_000;

/// The credential store entry that holds the link.
const SECRET: &str = "google-calendar";
/// How long the browser has to come back from Google's sign-in.
const LINK_TIMEOUT: Duration = Duration::from_secs(300);
/// How long one request to the redirect port may take to arrive.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// An access token this close to its end is refreshed first.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// The link to one Google account, as stored.
#[derive(Clone)]
pub struct Link {
    pub refresh: Zeroizing<String>,
    pub email: String,
    pub linked_at_ms: i64,
}

impl Link {
    fn to_json(&self) -> Value {
        json!({
            "refreshToken": self.refresh.as_str(),
            "email": self.email,
            "linkedAtMs": self.linked_at_ms,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let refresh = v["refreshToken"].as_str().filter(|t| !t.is_empty())?;
        Some(Self {
            refresh: Zeroizing::new(refresh.to_owned()),
            email: v["email"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(320)
                .collect(),
            linked_at_ms: v["linkedAtMs"].as_i64().unwrap_or(0),
        })
    }
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarStatus {
    /// The `calendar` feature runs.
    pub enabled: bool,
    /// This build has a Google client, so a calendar can be linked.
    pub configured: bool,
    /// The Google account linked, if any.
    pub email: Option<String>,
    pub linked_at_ms: Option<i64>,
    /// A sign-in is waiting for the browser.
    pub linking: bool,
    /// Google no longer accepts the link (revoked, expired, password
    /// changed): link again.
    pub needs_relink: bool,
    /// From when the link syncs with the sotyware account.
    pub syncs_from_ms: i64,
    /// The credential store could not be read.
    pub storage_error: Option<String>,
}

/// One day's events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayEvents {
    pub calendars: Vec<CalendarInfo>,
    pub events: Vec<Event>,
    /// Calendars whose events could not be read, by name.
    pub failed: Vec<String>,
}

struct Access {
    token: Zeroizing<String>,
    until: Instant,
    refresh: Zeroizing<String>,
}

type Opener = dyn Fn(&str) -> Result<(), String> + Send + Sync;

/// The calendar: managed state.
pub struct Calendar {
    google: Option<Result<Google, String>>,
    secrets: Arc<dyn SecretStore>,
    enabled: AtomicBool,
    /// The stored link, once read (`None` = not read yet).
    link: Mutex<Option<Option<Link>>>,
    /// The access token, its end and the refresh token it came from (a
    /// token of a link replaced meanwhile is never used).
    access: Mutex<Option<Access>>,
    linking: Mutex<Option<Arc<Notify>>>,
    needs_relink: AtomicBool,
    on_edit: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    sync_from: AtomicI64,
    open: Box<Opener>,
}

/// The link the `calendar` feature turns the calendar on and off through;
/// set once in `run()`.
pub static LINK: OnceLock<Arc<Calendar>> = OnceLock::new();

fn secret_error(e: impl std::fmt::Display) -> CommandError {
    CommandError::new(ErrorKind::CredentialStore, e.to_string())
}

fn api_error(what: &str, e: &ApiError) -> CommandError {
    let (kind, why) = match e.status {
        0 => (ErrorKind::Network, "Google could not be reached".to_owned()),
        1 => (
            ErrorKind::Timeout,
            "Google did not answer in time".to_owned(),
        ),
        401 => (
            ErrorKind::InvalidCredentials,
            "Google no longer accepts the link; link your calendar again".to_owned(),
        ),
        403 => (
            ErrorKind::AccessDenied,
            "Google refused: you may not change this calendar or event".to_owned(),
        ),
        404 | 410 => (
            ErrorKind::ObjectNotFound,
            "the event is gone from Google Calendar".to_owned(),
        ),
        412 => (
            ErrorKind::RemoteChanged,
            "the event was changed elsewhere meanwhile; it was left as it is. Reload and try again"
                .to_owned(),
        ),
        s => (
            ErrorKind::Provider,
            format!("Google answered HTTP {s} {}", e.code),
        ),
    };
    CommandError::new(kind, format!("{what}: {why}"))
}

/// Races `fut` against `cancel`; `None` when cancelled first.
async fn until_cancelled<T>(fut: impl Future<Output = T>, cancel: &Notify) -> Option<T> {
    let mut fut = std::pin::pin!(fut);
    let mut cancelled = std::pin::pin!(cancel.notified());
    std::future::poll_fn(|cx| {
        if let Poll::Ready(v) = fut.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        if cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

const PAGE_LINKED: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>sotyware</title></head>\
<body style=\"font-family:system-ui,sans-serif;margin:3rem\"><h1>Google Calendar is linked</h1>\
<p>You can close this tab and go back to sotyware.</p></body></html>";
const PAGE_REFUSED: &str = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>sotyware</title></head>\
<body style=\"font-family:system-ui,sans-serif;margin:3rem\"><h1>Google Calendar was not linked</h1>\
<p>You can close this tab. sotyware shows what happened.</p></body></html>";

/// Answers one request to the redirect port and says what it was.
async fn serve_one(mut stream: tokio::net::TcpStream, state: &str) -> Redirect {
    let mut head = Vec::with_capacity(2_048);
    let mut buf = [0u8; 1_024];
    let read = tokio::time::timeout(REQUEST_TIMEOUT, async {
        while head.len() < 16_384 && !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
    })
    .await;
    if read.is_err() {
        return Redirect::Other;
    }
    let got = model::parse_redirect(&String::from_utf8_lossy(&head), state);
    let (status, body) = match &got {
        Redirect::Code(_) => ("200 OK", PAGE_LINKED),
        Redirect::Denied(_) => ("200 OK", PAGE_REFUSED),
        Redirect::Other => ("404 Not Found", ""),
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.shutdown().await;
    got
}

/// Waits for Google's answer on `listener`. Each connection is served on
/// its own, so a browser's idle pre-connection cannot hold up the answer.
async fn wait_for_answer(listener: tokio::net::TcpListener, state: String) -> Redirect {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Redirect>(4);
    let acceptor = tokio::spawn(async move {
        let state = Arc::new(state);
        while let Ok((stream, _)) = listener.accept().await {
            let (tx, state) = (tx.clone(), Arc::clone(&state));
            tokio::spawn(async move {
                let got = serve_one(stream, &state).await;
                if got != Redirect::Other {
                    let _ = tx.send(got).await;
                }
            });
        }
    });
    let got = rx.recv().await.unwrap_or(Redirect::Other);
    acceptor.abort();
    got
}

impl Calendar {
    pub fn new(
        config: Option<GoogleConfig>,
        secrets: Arc<dyn SecretStore>,
        open: Box<Opener>,
    ) -> Arc<Self> {
        Arc::new(Self {
            google: config.map(Google::new),
            secrets,
            enabled: AtomicBool::new(false),
            link: Mutex::new(None),
            access: Mutex::new(None),
            linking: Mutex::new(None),
            needs_relink: AtomicBool::new(false),
            on_edit: Mutex::new(None),
            sync_from: AtomicI64::new(SYNC_FROM_MS),
            open,
        })
    }

    /// Called after the user links or unlinks (not after a sync applies
    /// another computer's link): starts the account's sync.
    fn access(&self) -> std::sync::MutexGuard<'_, Option<Access>> {
        self.access.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn on_edit(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.on_edit.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    fn edited(&self) {
        if let Some(f) = self
            .on_edit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            f();
        }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
    }

    pub fn sync_from_ms(&self) -> i64 {
        self.sync_from.load(Ordering::SeqCst)
    }

    /// Stores a link as linking would, without Google (tests).
    #[cfg(test)]
    pub fn set_link(&self, link: Option<Link>) {
        if let Err(e) = self.store(link) {
            panic!("{}", e.message);
        }
        *self.access() = None;
        self.edited();
    }

    /// Replaces [`SYNC_FROM_MS`] (tests).
    #[cfg(test)]
    pub fn set_sync_from(&self, ms: i64) {
        self.sync_from.store(ms, Ordering::SeqCst);
    }

    fn google(&self) -> Result<&Google, CommandError> {
        match &self.google {
            None => Err(CommandError::new(
                ErrorKind::InvalidConfiguration,
                "this build of sotyware has no Google client, so a calendar cannot be linked",
            )),
            Some(Err(e)) => Err(CommandError::new(
                ErrorKind::InvalidConfiguration,
                e.clone(),
            )),
            Some(Ok(g)) => Ok(g),
        }
    }

    /// The stored link, read from the credential store once.
    pub fn stored(&self) -> Result<Option<Link>, CommandError> {
        let mut cached = self.link.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = cached.as_ref() {
            return Ok(l.clone());
        }
        let link = self
            .secrets
            .get(SECRET)
            .map_err(secret_error)?
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| Link::from_json(&v));
        *cached = Some(link.clone());
        Ok(link)
    }

    fn store(&self, link: Option<Link>) -> Result<(), CommandError> {
        let mut cached = self.link.lock().unwrap_or_else(|e| e.into_inner());
        match &link {
            Some(l) => self
                .secrets
                .set(SECRET, &Zeroizing::new(l.to_json().to_string()))
                .map_err(secret_error)?,
            None => self.secrets.delete(SECRET).map_err(secret_error)?,
        }
        *cached = Some(link);
        self.needs_relink.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub fn status(&self) -> CalendarStatus {
        let (link, storage_error) = match self.stored() {
            Ok(l) => (l, None),
            Err(e) => (None, Some(e.message)),
        };
        CalendarStatus {
            enabled: self.enabled.load(Ordering::SeqCst),
            configured: matches!(self.google, Some(Ok(_))),
            email: link.as_ref().map(|l| l.email.clone()),
            linked_at_ms: link.as_ref().map(|l| l.linked_at_ms),
            linking: self
                .linking
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some(),
            needs_relink: link.is_some() && self.needs_relink.load(Ordering::SeqCst),
            syncs_from_ms: self.sync_from_ms(),
            storage_error,
        }
    }

    /// Links a Google account: Google's sign-in in the browser, its answer
    /// on a port of 127.0.0.1, the code exchanged for a refresh token.
    /// Replaces the link there was. Ends when the browser comes back, the
    /// user cancels, or after five minutes.
    pub async fn link(&self) -> Result<CalendarStatus, CommandError> {
        let google = self.google()?;
        let cancel = {
            let mut linking = self.linking.lock().unwrap_or_else(|e| e.into_inner());
            if linking.is_some() {
                return Err(CommandError::new(
                    ErrorKind::Busy,
                    "a sign-in to Google is already waiting for the browser",
                ));
            }
            let n = Arc::new(Notify::new());
            *linking = Some(Arc::clone(&n));
            n
        };
        struct Done<'a>(&'a Mutex<Option<Arc<Notify>>>);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
        let done = Done(&self.linking);

        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| {
                CommandError::new(
                    ErrorKind::Other,
                    format!("no port could be opened for Google's answer: {e}"),
                )
            })?;
        let port = listener
            .local_addr()
            .map_err(|e| CommandError::new(ErrorKind::Other, e.to_string()))?
            .port();
        let redirect = format!("http://127.0.0.1:{port}/");
        let pkce = model::pkce(format!(
            "{}{}",
            crate::account::crypto::random_id(),
            crate::account::crypto::random_id()
        ));
        let state = crate::account::crypto::random_id();
        let url = model::auth_url(
            &google.config.auth_url,
            &google.config.client_id,
            &redirect,
            &pkce.challenge,
            &state,
        );
        (self.open)(&url).map_err(|e| CommandError::new(ErrorKind::Other, e))?;

        let answer = until_cancelled(
            tokio::time::timeout(LINK_TIMEOUT, wait_for_answer(listener, state)),
            &cancel,
        )
        .await;
        let code = match answer {
            None => {
                return Err(CommandError::new(ErrorKind::Other, "linking was cancelled"));
            }
            Some(Err(_)) => {
                return Err(CommandError::new(
                    ErrorKind::Timeout,
                    "the browser did not come back from Google within five minutes; try again",
                ));
            }
            Some(Ok(Redirect::Code(code))) => Zeroizing::new(code),
            Some(Ok(Redirect::Denied(e))) => {
                let why = if e == "access_denied" {
                    "access was not granted in the browser".to_owned()
                } else {
                    format!("Google refused the sign-in ({e})")
                };
                return Err(CommandError::new(ErrorKind::AccessDenied, why));
            }
            Some(Ok(Redirect::Other)) => {
                return Err(CommandError::new(ErrorKind::Other, "Google did not answer"));
            }
        };
        let tokens = google
            .exchange(&code, &pkce.verifier, &redirect)
            .await
            .map_err(|e| api_error("Google did not complete the sign-in", &e))?;
        let Some(refresh) = tokens.refresh else {
            return Err(CommandError::new(
                ErrorKind::Provider,
                "Google gave no lasting access; try linking again",
            ));
        };
        // The primary calendar's id is the Google account's address.
        let primary = google
            .call(
                &tokens.access,
                reqwest::Method::GET,
                "/users/me/calendarList/primary",
                None,
                None,
            )
            .await
            .map_err(|e| api_error("the calendar could not be read", &e))?
            .unwrap_or(Value::Null);
        let link = Link {
            refresh,
            email: primary["id"].as_str().unwrap_or("").to_owned(),
            linked_at_ms: crate::journal::now_ms(),
        };
        let refresh = link.refresh.clone();
        self.store(Some(link))?;
        *self.access() = Some(Access {
            token: tokens.access,
            until: Instant::now() + tokens.expires_in,
            refresh,
        });
        drop(done);
        self.edited();
        Ok(self.status())
    }

    /// Ends a sign-in waiting for the browser; nothing if none is.
    pub fn cancel_link(&self) {
        if let Some(n) = self
            .linking
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            n.notify_one();
        }
    }

    /// Forgets the link here (and, through the account's sync, on the
    /// account's other computers) after asking Google to end it.
    pub async fn unlink(&self) -> Result<CalendarStatus, CommandError> {
        let Some(link) = self.stored()? else {
            return Ok(self.status());
        };
        if let Some(Ok(google)) = &self.google
            && let Err(e) = google.revoke(&link.refresh).await
        {
            // Already revoked or expired: nothing to end at Google.
            eprintln!(
                "sotyware: google did not revoke the calendar link: HTTP {} {}",
                e.status, e.code
            );
        }
        self.store(None)?;
        *self.access() = None;
        self.edited();
        Ok(self.status())
    }

    /// The link as the account's sync exports it.
    pub fn synced_link(&self) -> Result<Option<Value>, String> {
        Ok(self.stored().map_err(|e| e.message)?.map(|l| l.to_json()))
    }

    /// Takes the link another computer of the account made.
    pub fn apply_synced_link(&self, data: &Value) -> Result<(), String> {
        let link = Link::from_json(data).ok_or("it is malformed")?;
        if self
            .stored()
            .map_err(|e| e.message)?
            .is_some_and(|l| l.refresh == link.refresh && l.email == link.email)
        {
            return Ok(());
        }
        self.store(Some(link)).map_err(|e| e.message)?;
        *self.access() = None;
        Ok(())
    }

    /// Forgets the link another computer of the account unlinked, if it
    /// is still the one here.
    pub fn remove_synced_link(&self, data: &Value) -> Result<(), String> {
        let Some(gone) = Link::from_json(data) else {
            return Ok(());
        };
        if !self
            .stored()
            .map_err(|e| e.message)?
            .is_some_and(|l| l.refresh == gone.refresh)
        {
            return Ok(());
        }
        self.store(None).map_err(|e| e.message)?;
        *self.access() = None;
        Ok(())
    }

    fn require_enabled(&self) -> Result<(), CommandError> {
        if self.enabled.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(CommandError::new(
                ErrorKind::InvalidInput,
                "the calendar is turned off in Settings › Features",
            ))
        }
    }

    /// An access token, refreshed when needed.
    async fn access_token(&self) -> Result<Zeroizing<String>, CommandError> {
        let google = self.google()?;
        let link = self.stored()?.ok_or_else(|| {
            CommandError::new(ErrorKind::InvalidInput, "no Google Calendar is linked")
        })?;
        if let Some(a) = self.access().as_ref()
            && a.refresh == link.refresh
            && Instant::now() + EXPIRY_MARGIN < a.until
        {
            return Ok(a.token.clone());
        }
        // Two reads at once may both refresh: harmless, Google gives each
        // a token.
        let tokens = match google.refresh(&link.refresh).await {
            Ok(t) => t,
            Err(e) => {
                if e.status == 400 || e.status == 401 {
                    self.needs_relink.store(true, Ordering::SeqCst);
                    return Err(CommandError::new(
                        ErrorKind::InvalidCredentials,
                        "Google no longer accepts the link; link your calendar again",
                    ));
                }
                return Err(api_error("the calendar could not be reached", &e));
            }
        };
        self.needs_relink.store(false, Ordering::SeqCst);
        let mut access = self.access();
        // Unless the link changed meanwhile.
        if self.stored()?.is_some_and(|l| l.refresh == link.refresh) {
            *access = Some(Access {
                token: tokens.access.clone(),
                until: Instant::now() + tokens.expires_in,
                refresh: link.refresh,
            });
        }
        Ok(tokens.access)
    }

    /// One API call with a fresh token; once more with a new one if Google
    /// says the token ended early.
    async fn call(
        &self,
        what: &str,
        method: reqwest::Method,
        path: &str,
        etag: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Option<Value>, CommandError> {
        let google = self.google()?;
        for attempt in 0..2 {
            let token = self.access_token().await?;
            match google.call(&token, method.clone(), path, etag, body).await {
                Err(e) if e.status == 401 && attempt == 0 => {
                    *self.access() = None;
                }
                Err(e) => return Err(api_error(what, &e)),
                Ok(v) => return Ok(v),
            }
        }
        Err(CommandError::new(ErrorKind::InvalidCredentials, what))
    }

    /// The events between `min` and `max` (the page's day, RFC 3339) of
    /// the calendars the user shows in Google Calendar.
    pub async fn events(&self, min: &str, max: &str) -> Result<DayEvents, CommandError> {
        self.require_enabled()?;
        model::check_range(min, max).map_err(|e| CommandError::new(ErrorKind::InvalidInput, e))?;
        let list = self
            .call(
                "the calendars could not be read",
                reqwest::Method::GET,
                "/users/me/calendarList?minAccessRole=reader&maxResults=250",
                None,
                None,
            )
            .await?
            .unwrap_or(Value::Null);
        let calendars = model::parse_calendars(&list);
        let mut events = Vec::new();
        let mut failed = Vec::new();
        let query = model::form(&[
            ("timeMin", min),
            ("timeMax", max),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", &model::MAX_EVENTS.to_string()),
        ]);
        for cal in &calendars {
            let path = format!("{}?{query}", events_path(&cal.id, None));
            match self
                .call("events", reqwest::Method::GET, &path, None, None)
                .await
            {
                Ok(page) => events.extend(model::parse_events(cal, &page.unwrap_or(Value::Null))),
                // Without access to anything, the whole read failed.
                Err(e) if e.kind == ErrorKind::InvalidCredentials => return Err(e),
                Err(_) => failed.push(cal.name.clone()),
            }
        }
        model::sort_events(&mut events);
        Ok(DayEvents {
            calendars,
            events,
            failed,
        })
    }

    /// Adds an event (`event` none) or changes one (with the `etag` it was
    /// read with).
    pub async fn save_event(
        &self,
        calendar: &str,
        event: Option<&str>,
        etag: Option<&str>,
        draft: &EventDraft,
    ) -> Result<Event, CommandError> {
        self.require_enabled()?;
        let invalid = |e: String| CommandError::new(ErrorKind::InvalidInput, e);
        model::check_id("calendar", calendar).map_err(invalid)?;
        if let Some(e) = event {
            model::check_id("event", e).map_err(invalid)?;
        }
        let body = model::draft_body(draft, event.is_some()).map_err(invalid)?;
        let (method, what) = match event {
            Some(_) => (reqwest::Method::PATCH, "the event could not be saved"),
            None => (reqwest::Method::POST, "the event could not be added"),
        };
        let saved = self
            .call(
                what,
                method,
                &events_path(calendar, event),
                etag,
                Some(&body),
            )
            .await?
            .unwrap_or(Value::Null);
        // Google answers with the event; read it as a list of one. Its
        // calendar is writable, or Google would have refused.
        let cal = CalendarInfo {
            id: calendar.to_owned(),
            name: String::new(),
            color: None,
            writable: true,
            primary: false,
        };
        model::parse_events(&cal, &json!({ "items": [saved] }))
            .pop()
            .ok_or_else(|| {
                CommandError::new(ErrorKind::Provider, "Google's answer could not be read")
            })
    }

    /// Deletes an event, if it is still as it was read (`etag`).
    pub async fn delete_event(
        &self,
        calendar: &str,
        event: &str,
        etag: &str,
    ) -> Result<(), CommandError> {
        self.require_enabled()?;
        let invalid = |e: String| CommandError::new(ErrorKind::InvalidInput, e);
        model::check_id("calendar", calendar).map_err(invalid)?;
        model::check_id("event", event).map_err(invalid)?;
        self.call(
            "the event could not be deleted",
            reqwest::Method::DELETE,
            &events_path(calendar, Some(event)),
            Some(etag),
            None,
        )
        .await
        .map(|_| ())
    }
}

type Calendars<'a> = State<'a, Arc<Calendar>>;

/// Allowed by `allow-calendar-status`. Reads the credential store the
/// first time.
#[tauri::command]
pub async fn calendar_status(state: Calendars<'_>) -> Result<CalendarStatus, CommandError> {
    let cal = Arc::clone(&state);
    tokio::task::spawn_blocking(move || cal.status())
        .await
        .map_err(|e| CommandError::new(ErrorKind::Other, e.to_string()))
}

/// Allowed by `allow-calendar-link`.
#[tauri::command]
pub async fn calendar_link(state: Calendars<'_>) -> Result<CalendarStatus, CommandError> {
    state.link().await
}

/// Allowed by `allow-calendar-cancel-link`.
#[tauri::command]
pub fn calendar_cancel_link(state: Calendars<'_>) {
    state.cancel_link();
}

/// Allowed by `allow-calendar-unlink`.
#[tauri::command]
pub async fn calendar_unlink(state: Calendars<'_>) -> Result<CalendarStatus, CommandError> {
    state.unlink().await
}

/// Allowed by `allow-calendar-events`.
#[tauri::command]
pub async fn calendar_events(
    state: Calendars<'_>,
    time_min: String,
    time_max: String,
) -> Result<DayEvents, CommandError> {
    state.events(&time_min, &time_max).await
}

/// Allowed by `allow-calendar-save-event`.
#[tauri::command]
pub async fn calendar_save_event(
    state: Calendars<'_>,
    calendar_id: String,
    event_id: Option<String>,
    etag: Option<String>,
    draft: EventDraft,
) -> Result<Event, CommandError> {
    state
        .save_event(&calendar_id, event_id.as_deref(), etag.as_deref(), &draft)
        .await
}

/// Allowed by `allow-calendar-delete-event`.
#[tauri::command]
pub async fn calendar_delete_event(
    state: Calendars<'_>,
    calendar_id: String,
    event_id: String,
    etag: String,
) -> Result<(), CommandError> {
    state.delete_event(&calendar_id, &event_id, &etag).await
}
