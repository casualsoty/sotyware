//! Pure rules of the calendar (ADR-064): the Google sign-in's addresses and
//! its answer on the loopback redirect, what Google's events and calendars
//! say, and the checks on an event the user edits. No I/O here.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// What sotyware asks Google for: the list of the user's calendars (read
/// only) and their events (read and write). Nothing else: not the user's
/// profile, mail or contacts.
pub const SCOPES: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly \
                          https://www.googleapis.com/auth/calendar.events";

/// The most calendars read for one day, and events per calendar.
pub const MAX_CALENDARS: usize = 20;
pub const MAX_EVENTS: usize = 250;
/// The longest range one read covers.
pub const MAX_RANGE_S: i64 = 31 * 86_400;

/// Field limits for an event the user edits (Google's own are larger).
pub const MAX_SUMMARY: usize = 1_024;
pub const MAX_LOCATION: usize = 1_024;
pub const MAX_DESCRIPTION: usize = 8_192;

/// Percent-encodes everything but RFC 3986's unreserved characters.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `application/x-www-form-urlencoded` (also a URL's query).
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Decodes `%XX` and `+`; `None` for a broken escape or text that is not
/// UTF-8.
fn decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = value.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// A PKCE pair (RFC 7636): the verifier stays in Rust, the challenge goes
/// in the sign-in address.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

/// The pair for a verifier of unreserved characters (43 to 128 of them).
pub fn pkce(verifier: String) -> Pkce {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Pkce {
        verifier,
        challenge,
    }
}

/// The address of Google's sign-in and consent page.
pub fn auth_url(
    endpoint: &str,
    client_id: &str,
    redirect: &str,
    challenge: &str,
    state: &str,
) -> String {
    let query = form(&[
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
        // A refresh token, every time: the link must outlive the hour an
        // access token lasts, and Google gives one again only on consent.
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]);
    format!("{endpoint}?{query}")
}

/// What one request to the loopback redirect says.
#[derive(Debug, PartialEq, Eq)]
pub enum Redirect {
    /// Google's answer with an authorization code for this sign-in.
    Code(String),
    /// Google's answer that the user (or Google) refused: its error code.
    Denied(String),
    /// Anything else: another path, another sign-in's `state`, a browser's
    /// favicon request. Answered and ignored.
    Other,
}

/// Reads the request line of one request to the redirect address
/// (`GET /?state=…&code=… HTTP/1.1`). Only an answer that carries this
/// sign-in's `state` counts, so a page that guesses the port cannot end
/// the sign-in.
pub fn parse_redirect(head: &str, state: &str) -> Redirect {
    let line = head.lines().next().unwrap_or("");
    let mut parts = line.split(' ');
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return Redirect::Other;
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" {
        return Redirect::Other;
    }
    let mut got_state = None;
    let mut code = None;
    let mut error = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let Some(v) = decode(v) else {
            return Redirect::Other;
        };
        match k {
            "state" => got_state = Some(v),
            "code" => code = Some(v),
            "error" => error = Some(v),
            _ => {}
        }
    }
    if got_state.as_deref() != Some(state) {
        return Redirect::Other;
    }
    match (code, error) {
        (_, Some(e)) => Redirect::Denied(e),
        (Some(c), None) if !c.is_empty() => Redirect::Code(c),
        _ => Redirect::Other,
    }
}

/// One of the user's calendars, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    pub id: String,
    pub name: String,
    /// `#rrggbb`, or `None` when Google gives none.
    pub color: Option<String>,
    /// The user may add and change events (owner or writer).
    pub writable: bool,
    pub primary: bool,
}

fn color(v: &Value) -> Option<String> {
    let c = v.as_str()?;
    (c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| c.to_ascii_lowercase())
}

/// The calendars shown: the ones the user shows in Google Calendar
/// (`selected`) and the primary one, primary first, at most
/// [`MAX_CALENDARS`]. Entries without an id are skipped.
pub fn parse_calendars(list: &Value) -> Vec<CalendarInfo> {
    let mut out: Vec<CalendarInfo> = list["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|c| {
            let id = c["id"].as_str().filter(|s| !s.is_empty())?;
            let primary = c["primary"].as_bool() == Some(true);
            if !primary && c["selected"].as_bool() != Some(true) {
                return None;
            }
            let name = c["summaryOverride"]
                .as_str()
                .or(c["summary"].as_str())
                .unwrap_or(id);
            Some(CalendarInfo {
                id: id.to_owned(),
                name: name.to_owned(),
                color: color(&c["backgroundColor"]),
                writable: matches!(c["accessRole"].as_str(), Some("owner" | "writer")),
                primary,
            })
        })
        .collect();
    out.sort_by_key(|c| !c.primary);
    out.truncate(MAX_CALENDARS);
    out
}

/// One event, as the page shows and edits it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub calendar_id: String,
    /// Sent back with a change or a deletion (`If-Match`): a change made
    /// meanwhile elsewhere is never overwritten.
    pub etag: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub all_day: bool,
    /// RFC 3339 with an offset, or `YYYY-MM-DD` for an all-day event
    /// (`end` is then the day after the last one, as Google has it).
    pub start: String,
    pub end: String,
    /// The event's page in Google Calendar, when Google gives one.
    pub html_link: Option<String>,
    /// One occurrence of a repeating event (a change applies to it only).
    pub recurring: bool,
    /// The user may change and delete it here.
    pub editable: bool,
}

/// When an event starts or ends: `(value, all day)`.
fn when(v: &Value) -> Option<(String, bool)> {
    if let Some(d) = v["date"].as_str() {
        return parse_date(d).map(|_| (d.to_owned(), true));
    }
    let t = v["dateTime"].as_str()?;
    parse_rfc3339(t).map(|_| (t.to_owned(), false))
}

/// Whether the user may change an event of a calendar they can write:
/// one this calendar organises (not an invitation's copy, unless guests
/// may change it), of the plain kind (not a birthday, working location or
/// an event Gmail made) and not locked.
fn editable(e: &Value, writable: bool) -> bool {
    writable
        && e["locked"].as_bool() != Some(true)
        && matches!(e["eventType"].as_str(), None | Some("default"))
        && (e["organizer"].is_null()
            || e["organizer"]["self"].as_bool() == Some(true)
            || e["guestsCanModify"].as_bool() == Some(true))
}

/// The events of one calendar's page of `events.list`. Cancelled events
/// and those whose times cannot be read are skipped.
pub fn parse_events(calendar: &CalendarInfo, page: &Value) -> Vec<Event> {
    let s = |v: &Value| v.as_str().unwrap_or("").to_owned();
    page["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|e| e["status"].as_str() != Some("cancelled"))
        .filter_map(|e| {
            let id = e["id"].as_str().filter(|s| !s.is_empty())?;
            let (start, all_day) = when(&e["start"])?;
            let (end, end_all_day) = when(&e["end"])?;
            if all_day != end_all_day {
                return None;
            }
            Some(Event {
                id: id.to_owned(),
                calendar_id: calendar.id.clone(),
                etag: s(&e["etag"]),
                summary: s(&e["summary"]),
                location: s(&e["location"]),
                description: s(&e["description"]),
                all_day,
                start,
                end,
                html_link: e["htmlLink"]
                    .as_str()
                    .filter(|u| u.starts_with("https://"))
                    .map(str::to_owned),
                recurring: e["recurringEventId"].is_string(),
                editable: editable(e, calendar.writable),
            })
        })
        .collect()
}

/// A day's events in the order the page lists them: all-day events
/// first, then by start, then by end.
pub fn sort_events(events: &mut [Event]) {
    events.sort_by_cached_key(|e| {
        let start = if e.all_day {
            i64::MIN
        } else {
            parse_rfc3339(&e.start).unwrap_or(0)
        };
        let end = parse_rfc3339(&e.end).unwrap_or(0);
        (start, end, e.summary.clone())
    });
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `YYYY-MM-DD` as days since 1970-01-01.
pub fn parse_date(s: &str) -> Option<i64> {
    if s.len() != 10 || &s[4..5] != "-" || &s[7..8] != "-" {
        return None;
    }
    let (y, m, d) = (digits(&s[..4])?, digits(&s[5..7])?, digits(&s[8..10])?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days_in_month = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days_in_month)
        .contains(&d)
        .then(|| days_from_civil(y, m, d))
}

/// An RFC 3339 time with an offset (`2026-12-11T09:30:00+01:00`, `…Z`,
/// seconds and fractions optional) as seconds since the epoch.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    if !s.is_ascii() || s.len() < 17 {
        return None;
    }
    let (date, rest) = s.split_at(10);
    let days = parse_date(date)?;
    let rest = rest.strip_prefix(['T', 't'])?;
    let (time, offset_s) = if let Some(t) = rest.strip_suffix(['Z', 'z']) {
        (t, 0)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (t, off) = rest.split_at(at);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let off = &off[1..];
        if off.len() != 5 || &off[2..3] != ":" {
            return None;
        }
        let (h, m) = (digits(&off[..2])?, digits(&off[3..])?);
        if h > 23 || m > 59 {
            return None;
        }
        (t, sign * (h * 3600 + m * 60))
    };
    let (hm, sec) = match time.len() {
        5 => (time, "00"),
        n if n >= 8 && &time[5..6] == ":" => {
            let sec = &time[6..];
            let (whole, frac) = sec.split_once('.').unwrap_or((sec, "0"));
            digits(frac)?;
            (&time[..5], whole)
        }
        _ => return None,
    };
    if &hm[2..3] != ":" {
        return None;
    }
    let (h, m, sec) = (digits(&hm[..2])?, digits(&hm[3..])?, digits(sec)?);
    if h > 23 || m > 59 || sec > 60 {
        return None;
    }
    Some(days * 86_400 + h * 3600 + m * 60 + sec - offset_s)
}

/// Checks the range of one read: two RFC 3339 times, in order, at most
/// [`MAX_RANGE_S`] apart.
pub fn check_range(min: &str, max: &str) -> Result<(), String> {
    let (Some(a), Some(b)) = (parse_rfc3339(min), parse_rfc3339(max)) else {
        return Err("the day's start and end must be RFC 3339 times".into());
    };
    if b <= a || b - a > MAX_RANGE_S {
        return Err("the day must end after it starts, at most 31 days later".into());
    }
    Ok(())
}

/// A calendar or event id the page sends back: what Google gave, so short
/// and printable. It goes into a URL's path percent-encoded.
pub fn check_id(what: &str, id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 1_024 || id.chars().any(char::is_control) {
        return Err(format!("the {what} id is not valid"));
    }
    Ok(())
}

/// An event as the user edited it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDraft {
    pub summary: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub description: String,
    pub all_day: bool,
    /// As in [`Event`]: RFC 3339 with an offset, or `YYYY-MM-DD` (the end
    /// then the day after the last one).
    pub start: String,
    pub end: String,
    /// The IANA time zone the user entered the times in (the computer's),
    /// so a repeating event keeps its local time; may be empty.
    #[serde(default)]
    pub time_zone: String,
}

fn check_len(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.chars().count() > max {
        return Err(format!("the {what} is longer than {max} characters"));
    }
    Ok(())
}

fn valid_time_zone(tz: &str) -> bool {
    tz.len() <= 64
        && tz
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'))
}

/// The JSON Google takes for `draft`, after checking it. For a change
/// (`patch`), the other form of start and end is cleared, so an event can
/// turn from timed to all-day and back.
pub fn draft_body(draft: &EventDraft, patch: bool) -> Result<Value, String> {
    let summary = draft.summary.trim();
    if summary.is_empty() {
        return Err("the event needs a title".into());
    }
    check_len("title", summary, MAX_SUMMARY)?;
    check_len("location", &draft.location, MAX_LOCATION)?;
    check_len("description", &draft.description, MAX_DESCRIPTION)?;
    if !valid_time_zone(&draft.time_zone) {
        return Err("the time zone is not valid".into());
    }
    let (start, end) = if draft.all_day {
        let (Some(a), Some(b)) = (parse_date(&draft.start), parse_date(&draft.end)) else {
            return Err("an all-day event's days must be dates (YYYY-MM-DD)".into());
        };
        if b <= a {
            return Err("the event must end after it starts".into());
        }
        let day = |d: &str| {
            if patch {
                json!({ "date": d, "dateTime": null, "timeZone": null })
            } else {
                json!({ "date": d })
            }
        };
        (day(&draft.start), day(&draft.end))
    } else {
        let (Some(a), Some(b)) = (parse_rfc3339(&draft.start), parse_rfc3339(&draft.end)) else {
            return Err("the event's times must be RFC 3339 times".into());
        };
        if b <= a {
            return Err("the event must end after it starts".into());
        }
        let at = |t: &str| {
            let mut v = json!({ "dateTime": t });
            if !draft.time_zone.is_empty() {
                v["timeZone"] = json!(draft.time_zone);
            }
            if patch {
                v["date"] = Value::Null;
            }
            v
        };
        (at(&draft.start), at(&draft.end))
    };
    Ok(json!({
        "summary": summary,
        "location": draft.location.trim(),
        "description": draft.description,
        "start": start,
        "end": end,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pkce_challenge_is_rfc_7636s_example() {
        let p = pkce("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(p.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn the_sign_in_address_asks_for_the_calendar_scopes_only_and_a_refresh_token() {
        let url = auth_url("https://a/auth", "id&x", "http://127.0.0.1:5/", "ch", "st");
        assert!(url.starts_with("https://a/auth?client_id=id%26x&redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2F&response_type=code&scope="));
        assert!(url.contains("calendar.calendarlist.readonly%20https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.events&"));
        assert!(url.ends_with("&code_challenge=ch&code_challenge_method=S256&state=st&access_type=offline&prompt=consent"));
    }

    #[test]
    fn only_an_answer_with_this_sign_ins_state_counts() {
        let head = "GET /?state=s%201&code=4%2F0Ab&scope=x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(parse_redirect(head, "s 1"), Redirect::Code("4/0Ab".into()));
        assert_eq!(parse_redirect(head, "other"), Redirect::Other);
        assert_eq!(
            parse_redirect("GET /?error=access_denied&state=s HTTP/1.1", "s"),
            Redirect::Denied("access_denied".into())
        );
        assert_eq!(
            parse_redirect("GET /favicon.ico HTTP/1.1", "s"),
            Redirect::Other
        );
        assert_eq!(
            parse_redirect("POST /?state=s&code=c HTTP/1.1", "s"),
            Redirect::Other
        );
        assert_eq!(
            parse_redirect("GET /?state=s&code= HTTP/1.1", "s"),
            Redirect::Other
        );
        assert_eq!(
            parse_redirect("GET /?state=s&code=%G0 HTTP/1.1", "s"),
            Redirect::Other
        );
        assert_eq!(parse_redirect("", "s"), Redirect::Other);
    }

    #[test]
    fn times_are_read_with_their_offset() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_rfc3339("1969-12-31T23:00-01:00"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-12-11T09:30:15.123Z"),
            Some(1_796_981_415)
        );
        assert_eq!(parse_rfc3339("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        for bad in [
            "2023-02-29T00:00:00Z",
            "2026-12-11T24:00:00Z",
            "2026-12-11 09:30:00Z",
            "2026-12-11T09:30:00",
            "2026-12-11T09:30:00+0100",
            "2026-13-01T00:00:00Z",
            "2026-12-11T9:30:00Z",
            "2026-12-11",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad}");
        }
        assert_eq!(parse_date("2026-12-11"), Some(20_798));
        assert_eq!(parse_date("2026-02-30"), None);
    }

    #[test]
    fn a_read_covers_one_ordered_range_of_at_most_31_days() {
        assert!(check_range("2026-12-11T00:00:00+01:00", "2026-12-12T00:00:00+01:00").is_ok());
        assert!(check_range("2026-12-12T00:00:00Z", "2026-12-11T00:00:00Z").is_err());
        assert!(check_range("2026-12-01T00:00:00Z", "2027-01-02T00:00:00Z").is_err());
        assert!(check_range("today", "2026-12-11T00:00:00Z").is_err());
    }

    fn cal(writable: bool) -> CalendarInfo {
        CalendarInfo {
            id: "me@example.com".into(),
            name: "Me".into(),
            color: None,
            writable,
            primary: true,
        }
    }

    #[test]
    fn calendars_shown_are_the_primary_and_the_selected_ones() {
        let list = json!({ "items": [
            { "id": "team", "summary": "Team", "selected": true, "accessRole": "reader", "backgroundColor": "#9FE1E7" },
            { "id": "hidden", "summary": "Hidden", "accessRole": "owner" },
            { "id": "me@example.com", "summary": "me@example.com", "summaryOverride": "Me", "primary": true, "accessRole": "owner", "backgroundColor": "red" },
            { "summary": "no id", "selected": true },
        ]});
        let got = parse_calendars(&list);
        assert_eq!(
            got,
            vec![
                CalendarInfo {
                    id: "me@example.com".into(),
                    name: "Me".into(),
                    color: None,
                    writable: true,
                    primary: true
                },
                CalendarInfo {
                    id: "team".into(),
                    name: "Team".into(),
                    color: Some("#9fe1e7".into()),
                    writable: false,
                    primary: false
                },
            ]
        );
    }

    #[test]
    fn events_say_what_the_user_may_change() {
        let page = json!({ "items": [
            { "id": "a", "etag": "\"1\"", "summary": "Stand-up", "start": { "dateTime": "2026-12-11T09:00:00+01:00" }, "end": { "dateTime": "2026-12-11T09:15:00+01:00" }, "organizer": { "self": true }, "htmlLink": "https://www.google.com/calendar/event?eid=a" },
            { "id": "b", "summary": "Invite", "start": { "dateTime": "2026-12-11T10:00:00Z" }, "end": { "dateTime": "2026-12-11T11:00:00Z" }, "organizer": { "email": "x@y" } },
            { "id": "c", "summary": "Holiday", "start": { "date": "2026-12-11" }, "end": { "date": "2026-12-12" }, "recurringEventId": "r", "htmlLink": "javascript:alert(1)" },
            { "id": "d", "summary": "Birthday", "eventType": "birthday", "start": { "date": "2026-12-11" }, "end": { "date": "2026-12-12" } },
            { "id": "e", "status": "cancelled", "start": { "date": "2026-12-11" }, "end": { "date": "2026-12-12" } },
            { "id": "f", "summary": "Broken", "start": { "date": "2026-12-11" }, "end": { "dateTime": "2026-12-12T00:00:00Z" } },
        ]});
        let got = parse_events(&cal(true), &page);
        let ids: Vec<_> = got.iter().map(|e| (e.id.as_str(), e.editable)).collect();
        assert_eq!(ids, [("a", true), ("b", false), ("c", true), ("d", false)]);
        assert_eq!(got[0].etag, "\"1\"");
        assert!(got[0].html_link.is_some());
        assert!(got[2].all_day && got[2].recurring && got[2].html_link.is_none());
        assert!(parse_events(&cal(false), &page).iter().all(|e| !e.editable));
        let mut sorted = got;
        sort_events(&mut sorted);
        let order: Vec<_> = sorted.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            order[..2].iter().filter(|i| ["c", "d"].contains(i)).count(),
            2
        );
        assert_eq!(&order[2..], ["a", "b"]);
    }

    fn draft(all_day: bool, start: &str, end: &str) -> EventDraft {
        EventDraft {
            summary: " Lunch ".into(),
            location: String::new(),
            description: String::new(),
            all_day,
            start: start.into(),
            end: end.into(),
            time_zone: "Europe/Paris".into(),
        }
    }

    #[test]
    fn an_edited_event_is_checked_before_it_reaches_google() {
        let body = draft_body(
            &draft(
                false,
                "2026-12-11T12:00:00+01:00",
                "2026-12-11T13:00:00+01:00",
            ),
            false,
        )
        .unwrap();
        assert_eq!(body["summary"], "Lunch");
        assert_eq!(
            body["start"],
            json!({ "dateTime": "2026-12-11T12:00:00+01:00", "timeZone": "Europe/Paris" })
        );
        let patch = draft_body(&draft(true, "2026-12-11", "2026-12-12"), true).unwrap();
        assert_eq!(
            patch["end"],
            json!({ "date": "2026-12-12", "dateTime": null, "timeZone": null })
        );
        assert!(draft_body(&draft(true, "2026-12-11", "2026-12-11"), false).is_err());
        assert!(
            draft_body(
                &draft(false, "2026-12-11T13:00:00Z", "2026-12-11T12:00:00Z"),
                false
            )
            .is_err()
        );
        assert!(draft_body(&draft(false, "2026-12-11", "2026-12-12"), false).is_err());
        let mut d = draft(true, "2026-12-11", "2026-12-12");
        d.summary = "  ".into();
        assert!(draft_body(&d, false).is_err());
        d.summary = "x".into();
        d.time_zone = "Europe/Paris\"".into();
        assert!(draft_body(&d, false).is_err());
        d.time_zone = String::new();
        d.description = "x".repeat(MAX_DESCRIPTION + 1);
        assert!(draft_body(&d, false).is_err());
        assert!(check_id("event", "abc_20261211T090000Z").is_ok());
        assert!(check_id("event", "a\nb").is_err());
        assert!(check_id("event", "").is_err());
    }
}
