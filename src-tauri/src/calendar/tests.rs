//! The calendar against a fake Google (axum, in process): the sign-in
//! through the loopback redirect with PKCE, reading a day, editing with
//! etags, a link Google no longer accepts, unlinking, and the link synced
//! between two computers of a sotyware account.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State as AxState};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::google::GoogleConfig;
use super::model::{self, EventDraft};
use super::*;
use crate::cloud::keyring::MemorySecretStore;

#[derive(Default)]
struct Fake {
    challenge: String,
    refresh_ok: bool,
    revoked: Vec<String>,
    refreshes: usize,
    events: BTreeMap<String, Value>,
    etag: u64,
}

type Shared = Arc<Mutex<Fake>>;

fn form_of(body: &str) -> HashMap<String, String> {
    body.split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| {
            let v = v.replace('+', " ");
            let mut out = Vec::new();
            let b = v.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' {
                    out.push(u8::from_str_radix(&v[i + 1..i + 3], 16).unwrap());
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            (k.to_owned(), String::from_utf8(out).unwrap())
        })
        .collect()
}

async fn token(AxState(f): AxState<Shared>, body: String) -> Response {
    let p = form_of(&body);
    let mut f = f.lock().unwrap();
    assert_eq!(p["client_id"], "client");
    match p["grant_type"].as_str() {
        "authorization_code" => {
            let ok = p["code"] == "good-code"
                && model::pkce(p["code_verifier"].clone()).challenge == f.challenge
                && p["redirect_uri"].starts_with("http://127.0.0.1:");
            if !ok {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(json!({ "error": "invalid_grant" })),
                )
                    .into_response();
            }
            f.refresh_ok = true;
            axum::Json(
                json!({ "access_token": "at-0", "expires_in": 3600, "refresh_token": "rt-1" }),
            )
            .into_response()
        }
        "refresh_token" if f.refresh_ok && p["refresh_token"] == "rt-1" => {
            f.refreshes += 1;
            axum::Json(json!({ "access_token": format!("at-{}", f.refreshes), "expires_in": 3600 }))
                .into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant" })),
        )
            .into_response(),
    }
}

async fn revoke(AxState(f): AxState<Shared>, body: String) -> StatusCode {
    let mut f = f.lock().unwrap();
    f.revoked.push(form_of(&body)["token"].clone());
    f.refresh_ok = false;
    StatusCode::OK
}

fn authorized(h: &HeaderMap) -> bool {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Bearer at-"))
}

async fn primary(h: HeaderMap) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(json!({ "id": "me@example.com" })).into_response()
}

async fn calendar_list(h: HeaderMap) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(json!({ "items": [
        { "id": "me@example.com", "summary": "me@example.com", "primary": true, "accessRole": "owner", "backgroundColor": "#4986e7" },
        { "id": "team#1", "summary": "Team", "selected": true, "accessRole": "reader" },
        { "id": "broken", "summary": "Broken", "selected": true, "accessRole": "reader" },
    ]}))
    .into_response()
}

async fn list_events(
    AxState(f): AxState<Shared>,
    Path(cal): Path<String>,
    h: HeaderMap,
) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match cal.as_str() {
        "me@example.com" => {
            let f = f.lock().unwrap();
            axum::Json(json!({ "items": f.events.values().cloned().collect::<Vec<_>>() }))
                .into_response()
        }
        "team#1" => axum::Json(json!({ "items": [
            { "id": "t1", "summary": "Team day", "start": { "date": "2026-12-11" }, "end": { "date": "2026-12-12" }, "organizer": { "email": "team" } },
        ]}))
        .into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn stamp(f: &mut Fake, id: &str, mut body: Value) -> Value {
    f.etag += 1;
    body["id"] = json!(id);
    body["etag"] = json!(format!("\"{}\"", f.etag));
    body["organizer"] = json!({ "self": true });
    // What PATCH's nulls clear.
    for side in ["start", "end"] {
        if let Some(o) = body[side].as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
    }
    f.events.insert(id.to_owned(), body.clone());
    body
}

async fn insert(
    AxState(f): AxState<Shared>,
    Path(cal): Path<String>,
    h: HeaderMap,
    body: String,
) -> Response {
    assert_eq!(cal, "me@example.com");
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut f = f.lock().unwrap();
    let id = format!("e{}", f.events.len() + 1);
    let saved = stamp(&mut f, &id, serde_json::from_str(&body).unwrap());
    axum::Json(saved).into_response()
}

fn precondition(f: &Fake, id: &str, h: &HeaderMap) -> Option<StatusCode> {
    let Some(ev) = f.events.get(id) else {
        return Some(StatusCode::NOT_FOUND);
    };
    let sent = h.get("if-match").and_then(|v| v.to_str().ok());
    (sent != ev["etag"].as_str()).then_some(StatusCode::PRECONDITION_FAILED)
}

async fn patch(
    AxState(f): AxState<Shared>,
    Path((_, id)): Path<(String, String)>,
    h: HeaderMap,
    body: String,
) -> Response {
    let mut f = f.lock().unwrap();
    if let Some(s) = precondition(&f, &id, &h) {
        return s.into_response();
    }
    let mut ev = f.events[&id].clone();
    let change: Value = serde_json::from_str(&body).unwrap();
    for (k, v) in change.as_object().unwrap() {
        ev[k] = v.clone();
    }
    axum::Json(stamp(&mut f, &id, ev)).into_response()
}

async fn delete(
    AxState(f): AxState<Shared>,
    Path((_, id)): Path<(String, String)>,
    h: HeaderMap,
) -> StatusCode {
    let mut f = f.lock().unwrap();
    if let Some(s) = precondition(&f, &id, &h) {
        return s;
    }
    f.events.remove(&id);
    StatusCode::NO_CONTENT
}

async fn fake_google() -> (GoogleConfig, Shared) {
    let fake: Shared = Arc::default();
    let app = Router::new()
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .route("/api/users/me/calendarList/primary", get(primary))
        .route("/api/users/me/calendarList", get(calendar_list))
        .route("/api/calendars/{cal}/events", get(list_events).post(insert))
        .route(
            "/api/calendars/{cal}/events/{id}",
            axum::routing::patch(patch).delete(delete),
        )
        .with_state(Arc::clone(&fake));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = GoogleConfig {
        client_id: "client".into(),
        client_secret: "public".into(),
        auth_url: "https://accounts.example/auth".into(),
        token_url: format!("{base}/token"),
        revoke_url: format!("{base}/revoke"),
        api_url: format!("{base}/api"),
    };
    (config, fake)
}

/// A request to the redirect address, as the browser sends it.
async fn browser_get(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    out
}

fn query_of(url: &str) -> HashMap<String, String> {
    form_of(url.split_once('?').unwrap().1)
}

/// What the browser does after the sign-in page: `answer` given the
/// sign-in's state.
type Browser = Arc<dyn Fn(String, String) -> String + Send + Sync>;

fn calendar_with(config: GoogleConfig, fake: Shared, browser: Browser) -> Arc<Calendar> {
    let cal = Calendar::new(
        Some(config),
        Arc::new(MemorySecretStore::default()),
        Box::new(move |url: &str| {
            let q = query_of(url);
            assert_eq!(q["scope"], model::SCOPES);
            assert_eq!(q["code_challenge_method"], "S256");
            fake.lock().unwrap().challenge = q["code_challenge"].clone();
            let answer = browser(q["redirect_uri"].clone(), q["state"].clone());
            tokio::spawn(async move {
                // A browser's idle pre-connection first: it must not hold
                // up the answer.
                let host = answer
                    .strip_prefix("http://")
                    .unwrap()
                    .split('/')
                    .next()
                    .unwrap()
                    .to_owned();
                let _idle = tokio::net::TcpStream::connect(&host).await.unwrap();
                let wrong =
                    browser_get(&format!("http://{host}/?state=guess&code=good-code")).await;
                assert!(wrong.starts_with("HTTP/1.1 404"), "{wrong}");
                let page = browser_get(&answer).await;
                assert!(page.contains("Google Calendar"), "{page}");
                drop(_idle);
            });
            Ok(())
        }),
    );
    cal.set_enabled(true);
    cal
}

fn granting() -> Browser {
    Arc::new(|redirect, state| format!("{redirect}?state={state}&code=good-code&scope=x"))
}

const MIN: &str = "2026-12-11T00:00:00+01:00";
const MAX: &str = "2026-12-12T00:00:00+01:00";

fn lunch() -> EventDraft {
    EventDraft {
        summary: "Lunch".into(),
        location: "Canteen".into(),
        description: String::new(),
        all_day: false,
        start: "2026-12-11T12:00:00+01:00".into(),
        end: "2026-12-11T13:00:00+01:00".into(),
        time_zone: "Europe/Paris".into(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_calendar_is_read_and_edited_without_overwriting_changes() {
    let (config, fake) = fake_google().await;
    let cal = calendar_with(config, Arc::clone(&fake), granting());
    let edits = Arc::new(Mutex::new(0));
    let e = Arc::clone(&edits);
    cal.on_edit(move || *e.lock().unwrap() += 1);
    assert_eq!(cal.status().email, None);
    assert!(cal.events(MIN, MAX).await.is_err(), "nothing linked");

    let status = cal.link().await.unwrap();
    assert_eq!(status.email.as_deref(), Some("me@example.com"));
    assert!(!status.linking && !status.needs_relink);
    assert_eq!(*edits.lock().unwrap(), 1, "linking starts a sync");

    let added = cal
        .save_event("me@example.com", None, None, &lunch())
        .await
        .unwrap();
    assert_eq!((added.summary.as_str(), added.editable), ("Lunch", true));
    let day = cal.events(MIN, MAX).await.unwrap();
    assert_eq!(day.calendars.len(), 3);
    assert_eq!(day.failed, ["Broken"]);
    let ids: Vec<_> = day
        .events
        .iter()
        .map(|e| (e.id.as_str(), e.editable))
        .collect();
    assert_eq!(ids, [("t1", false), ("e1", true)], "all-day first");

    // Made all-day: the time fields are cleared.
    let mut d = lunch();
    d.all_day = true;
    d.start = "2026-12-11".into();
    d.end = "2026-12-12".into();
    let changed = cal
        .save_event("me@example.com", Some("e1"), Some(&added.etag), &d)
        .await
        .unwrap();
    assert!(changed.all_day);
    assert_ne!(changed.etag, added.etag);
    // A change with the old etag (changed elsewhere meanwhile) is refused.
    let stale = cal
        .save_event("me@example.com", Some("e1"), Some(&added.etag), &lunch())
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::RemoteChanged);
    let stale = cal
        .delete_event("me@example.com", "e1", &added.etag)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::RemoteChanged);
    cal.delete_event("me@example.com", "e1", &changed.etag)
        .await
        .unwrap();
    assert!(fake.lock().unwrap().events.is_empty());

    // Switched off, nothing is read or changed.
    cal.set_enabled(false);
    assert!(cal.events(MIN, MAX).await.is_err());
    cal.set_enabled(true);

    let status = cal.unlink().await.unwrap();
    assert_eq!(status.email, None);
    assert_eq!(fake.lock().unwrap().revoked, ["rt-1"]);
    assert_eq!(*edits.lock().unwrap(), 2);
    assert_eq!(
        cal.events(MIN, MAX).await.unwrap_err().kind,
        ErrorKind::InvalidInput
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_google_no_longer_accepts_asks_to_link_again() {
    let (config, fake) = fake_google().await;
    let cal = calendar_with(config, Arc::clone(&fake), granting());
    cal.link().await.unwrap();
    // Revoked at Google (from its own settings, say) and the access token
    // gone.
    fake.lock().unwrap().refresh_ok = false;
    *cal.access() = None;
    let e = cal.events(MIN, MAX).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidCredentials);
    assert!(cal.status().needs_relink);
    cal.link().await.unwrap();
    assert!(!cal.status().needs_relink);
    assert!(cal.events(MIN, MAX).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_or_cancelled_sign_in_links_nothing() {
    let (config, fake) = fake_google().await;
    let refusing: Browser =
        Arc::new(|redirect, state| format!("{redirect}?error=access_denied&state={state}"));
    let cal = calendar_with(config.clone(), Arc::clone(&fake), refusing);
    let e = cal.link().await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::AccessDenied);
    assert_eq!(cal.status().email, None);

    // A browser that never comes back: cancelled by the user. A second
    // sign-in meanwhile is refused.
    let never = Calendar::new(
        Some(config),
        Arc::new(MemorySecretStore::default()),
        Box::new(|_: &str| Ok(())),
    );
    let waiting = tokio::spawn({
        let never = Arc::clone(&never);
        async move { never.link().await }
    });
    while !never.status().linking {
        tokio::task::yield_now().await;
    }
    assert_eq!(never.link().await.unwrap_err().kind, ErrorKind::Busy);
    never.cancel_link();
    let e = waiting.await.unwrap().unwrap_err();
    assert!(e.message.contains("cancelled"), "{}", e.message);
    assert!(!never.status().linking);
}

#[test]
fn without_a_google_client_nothing_can_be_linked() {
    let cal = Calendar::new(
        None,
        Arc::new(MemorySecretStore::default()),
        Box::new(|_: &str| panic!("no browser")),
    );
    assert!(!cal.status().configured);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let e = rt.block_on(cal.link()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidConfiguration);
}

#[test]
fn a_synced_link_replaces_this_one_and_its_removal_only_removes_that_link() {
    let cal = Calendar::new(
        None,
        Arc::new(MemorySecretStore::default()),
        Box::new(|_: &str| Ok(())),
    );
    let a = json!({ "refreshToken": "rt-a", "email": "a@example.com", "linkedAtMs": 1 });
    let b = json!({ "refreshToken": "rt-b", "email": "b@example.com", "linkedAtMs": 2 });
    cal.apply_synced_link(&a).unwrap();
    assert_eq!(cal.synced_link().unwrap(), Some(a.clone()));
    cal.apply_synced_link(&b).unwrap();
    // Another computer removing the link it knew (a) leaves b.
    cal.remove_synced_link(&a).unwrap();
    assert_eq!(cal.status().email.as_deref(), Some("b@example.com"));
    cal.remove_synced_link(&b).unwrap();
    assert_eq!(cal.synced_link().unwrap(), None);
    assert!(cal.apply_synced_link(&json!({ "email": "x" })).is_err());
}
