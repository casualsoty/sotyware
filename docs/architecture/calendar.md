# Calendar

ADR-064. The Overview page shows one day of the user's Google Calendar,
today first, and lets them add, change and delete events. Code:
`src-tauri/src/calendar/` (`model.rs` pure rules, `google.rs` HTTPS to
Google, `mod.rs` the `Calendar` managed state and the commands,
`tests.rs` against a fake Google), the feature
`src-tauri/src/features/calendar.rs`, the setting source
`account::settings::CalendarLink`; the page side `src/calendar.ts` and
`src/CalendarCard.svelte`.

## Linking

1. The card's **Link Google Calendar** calls `calendar_link`.
2. Rust opens a TCP port on 127.0.0.1 (any free one), makes a PKCE
   verifier (two 128-bit random ids) and a random `state`, and opens
   Google's sign-in in the default browser
   (`github_page::open_in_browser`; a test-profile build records the
   address in its profile instead) with `access_type=offline` and
   `prompt=consent`, so Google gives a refresh token every time.
3. The user signs in and consents in the browser. Google redirects the
   browser to `http://127.0.0.1:<port>/?state=…&code=…` (or `error=…`).
   Rust answers each connection on its own task: a request with another
   `state`, another path or nothing at all gets a 404 and is ignored; the
   one with this sign-in's `state` gets a short page ("Google Calendar is
   linked, you can close this tab") and ends the wait. The port closes.
4. Rust exchanges the code (with the verifier) for tokens, reads the
   primary calendar (its id is the Google account's address) and stores
   the link.

The command waits until then; `calendar_cancel_link` ends a waiting
sign-in, and after five minutes it ends by itself. One sign-in at a time.

## Where the link is

| What | Where |
| --- | --- |
| Refresh token, Google address, when linked | OS credential store, entry `google-calendar` (same namespace as the storage credentials and the account's secrets; a test profile's own) |
| Access token | memory only, refreshed a minute before it ends |
| Synced copy | vault record `calendar-link:google` (`{ "refreshToken", "email", "linkedAtMs" }`), end-to-end encrypted, from 2027-01-10, earlier with **Sync these too** (ADR-067) ([accounts.md](accounts.md#settings)) |

A link taken from another computer replaces this one; a deleted record
removes the link here only if it is still the same one. **Unlink** asks
Google to revoke the refresh token (best effort) and forgets it; through
the sync it is gone on the account's other computers too.

When Google refuses the refresh token (revoked in the Google account,
expired, password changed), the status says `needsRelink` and the card
offers **Link again**.

## Reading a day

`calendar_events(timeMin, timeMax)`: the page sends its local day as
RFC 3339 times with the offset (at most 31 days apart). Rust reads the
calendar list and keeps the primary calendar and those the user shows in
Google Calendar (`selected`), at most 20; then each one's events in that
range (`singleEvents=true`, so a repeating event is its occurrences; at
most 250). Cancelled events and those whose times cannot be read are
left out. All-day events come first, then by start. A calendar whose
events cannot be read is named in `failed`; a refused link fails the
whole read.

The card shows each event's time (or "All day"), title, location and its
calendar's colour, with arrows to the previous and next day and
**Today**. It reads again when the dashboard becomes visible (and moves
to the new day if it was showing today).

## Editing

| Command | Google request |
| --- | --- |
| `calendar_save_event` without an event id | `POST /calendars/{id}/events` |
| `calendar_save_event` with an event id and etag | `PATCH /calendars/{id}/events/{event}` with `If-Match` |
| `calendar_delete_event` | `DELETE /calendars/{id}/events/{event}` with `If-Match` |

The draft is checked in Rust (`model::draft_body`): a title, at most 1,024
characters for title and location, 8,192 for the description, dates
(`YYYY-MM-DD`, end exclusive) or RFC 3339 times, the end after the start,
an IANA time zone (the computer's, so a repeating event keeps its local
time). A change sets the other form of start and end to null, so an event
can turn all-day and back. Google's answer `412` (changed elsewhere since
it was read) is reported as `remote-changed`: nothing is overwritten, the
user reloads.

An event is editable when its calendar's access role is owner or writer,
the event is organised by that calendar (`organizer.self`) or its guests
may change it, it is of the default type (not a birthday, working
location or an event from Gmail) and not locked. The others open read
only.

## Commands

| Command | What |
| --- | --- |
| `calendar_status` | enabled, configured, the linked address, linking, needs relinking, when the link syncs, a credential store error |
| `calendar_link` | the sign-in above; the new status |
| `calendar_cancel_link` | ends a waiting sign-in |
| `calendar_unlink` | revoke and forget; the new status |
| `calendar_events` | `{ calendars, events, failed }` of a range |
| `calendar_save_event` | the event as Google saved it |
| `calendar_delete_event` | nothing |

Errors are `CommandError`s with the cloud kinds: `invalid-configuration`
(no Google client in this build), `busy` (a sign-in waits),
`access-denied` (consent refused, or Google refused a change),
`invalid-credentials` (link refused: link again), `remote-changed`,
`object-not-found`, `network`, `timeout`, `provider` (Google's status and
error code, never its message), `credential-store*`.

## The Google client

The OAuth client is the maintainer's, compiled in from
`SOTYWARE_GOOGLE_CLIENT_ID` / `SOTYWARE_GOOGLE_CLIENT_SECRET`; how to make
it: [google-calendar.md](../development/google-calendar.md). Debug and
test-profile builds also take, when they start, `SOTYWARE_GOOGLE_CLIENT_ID`,
`SOTYWARE_GOOGLE_CLIENT_SECRET` and the addresses
`SOTYWARE_GOOGLE_AUTH_URL`, `_TOKEN_URL`, `_REVOKE_URL`, `_API_URL`
(HTTPS, or HTTP to a loopback address).

## Feature

`calendar` ("Calendar", on by default): while it runs the card shows and
events can be read and edited. Switched off, the card is hidden and no
event is read or changed; the link stays.
