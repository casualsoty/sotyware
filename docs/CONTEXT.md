# sotyware: session context

Read this at the start of every task. It is a summary: one line and a link
per subject. The linked documents hold the details, the dated test history
included, and win if anything here disagrees. Rules for agents:
[AGENTS.md](../AGENTS.md).

## What it is

A desktop app that runs in the background, lives in the system tray and opens
a dashboard window on demand. On Linux without a tray host it runs as a plain
window (dashboard-only mode). Built with Tauri 2 (Rust) and Svelte 5 +
TypeScript.

- **Version 0.1.15**, released on 2026-12-24 as `v0.1.15`
  ([status](status/status.md#release-0115-2026-12-24)). Earlier releases:
  `v0.1.14` 2026-12-23, `v0.1.13` 2026-12-21, `v0.1.12` 2026-12-18, `v0.1.11` 2026-12-15, `v0.1.10` 2026-12-14, `v0.1.9` 2026-12-10, `v0.1.8` 2026-12-03, `v0.1.7` 2026-12-02, `v0.1.6` 2026-11-26, `v0.1.5` and `v0.1.4` 2026-11-25, `v0.1.3`
  2026-11-19, `v0.1.2` 2026-11-17 (the first with sotyware accounts),
  `v0.1.1` 2026-11-16, `v0.1.0` 2026-11-15
  ([first release](status/status.md#first-release-v010-2026-11-15)).
- **Platforms:** code and builds target Windows, Linux and macOS (Apple
  Silicon and Intel; macOS built and tested only on GitHub's runners,
  ADR-037). The **releases target Windows 11 only**, and their installers
  have not yet been through the installation test; Windows 10 is not
  validated, Linux has run on a real desktop only driven without a
  person (GNOME on Wayland), and macOS not on a Mac a person used, so none
  is claimed as supported
  ([release.md](development/release.md#support-scope)).
- Release binaries are built with `npm run build:release`, which keeps the
  build machine's paths out (ADR-028), and published only by
  `.github/workflows/release.yml` in this public repository,
  `casualsoty/sotyware` (ADR-036, ADR-039).

## What works today

Each item: what it does, its decision record and where the details are.
What was tested where, and when, is in [status.md](status/status.md); what
does not work is in [limitations.md](status/limitations.md).

- **Desktop runtime** ([lifecycle.md](architecture/lifecycle.md),
  [single-instance.md](architecture/single-instance.md)): two operating
  modes chosen once at startup. **Tray mode**: tray icon with "Open
  Dashboard" and "Quit", close (✕) hides the dashboard, only "Quit" ends
  the process. **Dashboard-only mode** (Linux without a session bus,
  StatusNotifierWatcher or StatusNotifierHost): no tray, no hide, close
  quits (exit 0). Any other tray error: exit 1. Single instance in both
  modes: a second launch shows the existing dashboard and exits 0.
- **Desktop shell** ([frontend.md](architecture/frontend.md), ADR-035,
  ADR-040): sidebar with every feature and a search (Ctrl+K: pages,
  features, settings, storage accounts), Overview with a card per feature, Settings (Appearance, Features, About &
  updates), one token-based design system, System/Light/Dark theme; on
  Windows the page's own title bar; a remembered window placement that
  starts at half the primary work area (at least 900 × 540). Every number
  and date is written in en-US (`LOCALE` in `src/format.ts`). macOS: menu
  bar with ⌘Q and Edit, Dock click shows the dashboard (ADR-037,
  [macos.md](development/macos.md)).
- **Built-in features** ([features.md](architecture/features.md), ADR-015):
  Rust modules (`Feature` trait) in `features::builtin()`, run by the
  `FeatureRegistry` with per-feature error isolation, switched from
  Settings; each choice saved in `preferences.sqlite3`. Features:
  `backup-scheduler`, `update-check`, `folder-sync`, `autoclicker` (off by
  default), `notes-overlay` (off by default), `gold-coins`, `calendar`,
  `network`, `volume-mixer`. A corrupt or newer database
  is left untouched and defaults are used.
- **Cloud storage** ([cloud-storage.md](architecture/cloud-storage.md),
  [cloud-providers.md](architecture/cloud-providers.md), ADR-016 to
  ADR-022, ADR-029): storage accounts at Backblaze B2, Hetzner, a NAS on the local network
  (an S3 server on it, plain `http` accepted there, ADR-072,
  [user guide](user/nas.md)) or any S3-compatible service, one bucket each; keys only in the OS credential
  store (Windows Credential Manager, macOS login keychain, Linux Secret
  Service; no fallback, ADR-017), never returned to the page; connection
  check (`HeadBucket`, never `ListBuckets`), also once per account at
  startup (ADR-046); read-only browsing one folder level and page at a
  time with cursors kept in Rust; one download at a time through a save
  dialog opened by Rust, verified by size and stored SHA-256; upload
  batches of up to 100 files that never overwrite (ADR-021, ADR-025).
  Provider behaviour is a capability model with evidence (ADR-029).
- **File management** (ADR-026,
  [cloud-storage.md](architecture/cloud-storage.md#file-management)):
  folders, rename, copy, move, delete and restore as plans reviewed before
  anything changes; search, sort, filters, properties, previews, share
  links, several-item downloads, folder and drag-and-drop uploads (≤ 50,000
  files), favorites and recent items. Never overwrites; nothing above
  5 GiB is copied. Run against local test servers only.
- **Operation journal and recovery view** (ADR-030):
  `operations-journal.sqlite3` records every transfer and operation before
  it can change anything; what a crash leaves is shown under **Interrupted
  work**, inspected with reads only and dismissed by the user.
- **Storage usage, costs and snapshots** (ADR-041): a bucket measured by
  listing, history kept, 30-day cost *estimates* from versioned price lists
  in `src-tauri/pricing/`; the bucket's snapshots and sotyware backups,
  including deleting one backup snapshot.
- **Backups** (ADR-031, [backup.md](architecture/backup.md),
  [user guide](user/recovery.md)): jobs copying a bucket into an
  independent destination as content-addressed blobs plus one manifest per
  run; verification gates health; retention; restores that never
  overwrite; standalone `scripts/recovery/sotyware-restore.py`.
- **Guild Wars 2 backups** (ADR-065,
  [backup.md](architecture/backup.md#backups-of-folders-on-this-computer-guild-wars-2),
  [user guide](user/guild-wars-2-backup.md)): a backup job whose source is
  the game's add-ons, add-on loader and their settings (plus keybinds,
  graphics settings and screenshots if chosen) in three folders on this
  computer, kept in a bucket like any backup; run by hand or 30 s after
  the game closes (Windows). Stays on this computer (never synced). Run
  against local test servers only. Released in `v0.1.11` (2026-12-15).
- **sotyware accounts and encrypted sync** (ADR-032, ADR-042, ADR-044,
  ADR-045, [accounts.md](architecture/accounts.md),
  [privacy notice](user/privacy.md)): optional account; storage accounts
  and backup jobs synced in a vault encrypted under a random account key,
  notes and macros as encrypted items the vault refers to (ADR-056) and
  settings, favorites, the theme, note sets, usage history and each
  computer's folder syncs and backup runs as vault records (ADR-058,
  ADR-059), since `v0.1.8`; before 2027-01-02 only for accounts whose
  user turned it on (ADR-060, privacy notice),
  wrapped by a recovery key and sealed to each enrolled device; a password
  never unlocks it. An enrolled device syncs on events (startup, focus,
  local changes). The service (`server/`) runs at
  `https://accounts.sotyware.com` since 2026-11-17 on one Google Cloud
  free-tier VM, mail through Brevo, hourly encrypted backups to Backblaze
  B2 with Object Lock (ADR-047), installed by each release before it is
  published (ADR-061; [server.md](development/server.md),
  [server-setup.md](development/server-setup.md)). An external review is
  still open.
- **The account service on a NAS** (ADR-080,
  [user guide](user/nas-server.md)): the same server as one container on the
  home network, its own certificate pinned by fingerprint in **Account** ›
  **Server**, updated from there by its administrator with the release's
  signed package. Never run on a real NAS; production is still the VM.
- **Signed updates** (ADR-033, ADR-036, ADR-039,
  [updates.md](architecture/updates.md)): the latest GitHub release's
  minisign-signed `latest.json` is verified with the key in
  `src-tauri/update-key.pub` (version floor against replays), the package's
  signature and SHA-256 checked, installed only on **Update now** while
  nothing else runs. One update installed for real: the maintainer's
  Windows 11, 0.1.0 → 0.1.1
  ([status](status/status.md#the-first-update-through-the-app-010-to-011)).
- **Folder sync** (ADR-043, [folder-sync.md](architecture/folder-sync.md)):
  an account's bucket kept in step with a folder the user chose, both
  directions, in the background (file watcher plus a periodic listing,
  three-way comparison against the synced state, conflicts kept twice,
  deletions into the sync trash behind a deletion guard). Local test
  servers only.
- **Autoclicker and macros** (ADR-050,
  [automation.md](architecture/automation.md),
  [user guide](user/automation.md)): automatic clicking, recording mouse
  and keyboard into macros, an editor, playback, a library, profiles and
  global shortcuts (F8 emergency stop), sent and recorded by Rust through
  native APIs on Windows and Linux X11 only; every held key and button is
  released on every exit path. Feature `autoclicker`, off by default.
- **Gaming notes overlay** (ADR-052, ADR-053, ADR-055,
  [notes-overlay.md](architecture/notes-overlay.md),
  [user guide](user/notes-overlay.md)): a second, frameless, see-through,
  always-on-top window, interactive or passive (click-through, never
  stuck), with Markdown notes and checklists in `notes.sqlite3`, Guild Wars
  2 profession emojis, its own global shortcuts (Ctrl+Shift+F1 to F5), and
  notes for each program, brought back when that program's window comes to
  the front (Windows and X11 only). The dashboard's **Notes** page edits the
  same notes. Feature `notes-overlay`, off by default.
- **Coins** (ADR-063, ADR-071, [features.md](architecture/features.md#coins)):
  coins appear at random spots on the dashboard every 1 to 60 s (chosen
  by Rust); a click collects 10 Coins, shown in the sidebar. Signed in,
  Coins are the sotyware account's: each computer's wallet syncs as a
  per-device record that only grows, so no coin is lost or counted twice;
  signed out, they stay on the computer until the next sync with an
  account. Syncs from 2027-01-09 (privacy notice), earlier with **Sync these too** (ADR-067). Cannot be spent.
  The coin is a 3D model rendered in Blender, played as sprite sheets
  (falls in, waits, rises on hover, tossed when collected; ADR-075). Feature `gold-coins`
  (the currency was called gold until ADR-071; stored names keep it).
  Released in `v0.1.9` (2026-12-10).
- **Backpack** (ADR-074, [features.md](architecture/features.md#backpack)):
  a page of 40 slots showing what was collected, for now the Coins in one
  stack with no maximum, opened from the sidebar beside the Coins; stacks
  dragged to another slot, split with Alt held on release, merged by
  dropping on each other (also on the keyboard), a tooltip per item.
  Rust checks every move; the arrangement is kept in `backpack.sqlite3`,
  checked against the Coins on every read, not synced. Nothing is deleted.
  Released in `v0.1.12` (2026-12-18).
- **Calendar** (ADR-064, [calendar.md](architecture/calendar.md)): one
  day of the user's Google Calendar on the Overview, today first; events
  added, changed (never over a change made elsewhere: `etag`) and deleted
  there. Linked through Google's sign-in in the browser, answered on a
  port of 127.0.0.1; the token in the OS credential store and, signed in,
  in the encrypted vault from 2027-01-10 (privacy notice), earlier with **Sync these too** (ADR-067). Needs the
  maintainer's Google client compiled in
  ([google-calendar.md](development/google-calendar.md)); run against a
  fake Google only. Feature `calendar`. Released in `v0.1.10`
  (2026-12-14), without a Google client: it cannot be linked there yet.
- **Volume mixer** (ADR-066,
  [features.md](architecture/features.md#volume-mixer)): the default output
  device's volume and each program's on the **Volume Mixer** page (Ctrl+8),
  changed by dragging, the arrow keys or the mouse wheel (1 % a notch) and
  muted; read and set by Rust through Core Audio (Windows) or `pactl`
  (Linux, PulseAudio or PipeWire), else `wpctl` and `pw-dump` (PipeWire,
  ADR-068); none on macOS. Read when the page opens
  or gets focus, never in the background. Windows backend run on real audio
  once and the page tried in the app with a real wheel (Windows 11);
  Linux only against fakes. Feature
  `volume-mixer`. Released in `v0.1.11` (2026-12-15).
- **Network** (ADR-076, [features.md](architecture/features.md#network)):
  the **Network** page (Ctrl+5): live download and upload speed,
  interfaces with addresses, gateway and DNS, connections by program
  (Windows, Linux), data used per hour, day and month (counted once a
  minute, `network.sqlite3`), and, only on a click, the public address and
  a speed test, both from Cloudflare, and the route on the network map
  (computer, router, each step to the internet; Windows and Linux, ADR-077),
  also on a world map down to the city, from location data (DB-IP, 60 MB)
  the user may download (ADR-078). Nothing syncs, the feature's switch
  included (`features::LOCAL_ONLY`). Run in the app only on a
  Linux virtual display. Feature `network`.
- **Performance** (ADR-083, [features.md](architecture/features.md#performance)):
  the **Performance** page (Ctrl+7): processor time and memory of sotyware
  itself, browser engine included, now and during its last time in the
  background; read only while the page is open. A dashboard out of sight
  rests (on Windows its webview is told to; not run there yet), and a
  waiting coin stops moving without the focus or after 30 s. On Linux the
  processor draws the pages, not the graphics card (ADR-085).
- **Disk space** (ADR-079): Settings › About & updates shows the size of
  the program, its data, the location data and the webview's cache.
- **Feedback links** (ADR-049): GitHub issue forms and the privacy notice
  opened in the browser from Rust.

**No other product features exist.** Everything planned or discussed is in
[roadmap.md](status/roadmap.md); AGENTS.md lists what must never be
described as existing.

## Repository at a glance

```
src/                     Svelte frontend: App.svelte (shell), pages, typed command wrappers (*.ts), tests (*.test.ts)
src-tauri/src/           main.rs → lib.rs (builder, modes, lifecycle), tray.rs, title_bar.rs, window_state.rs, app_menu.rs, storage.rs (SQLite)
src-tauri/src/features/  built-in features: trait, registry, preferences, one module per feature
src-tauri/src/cloud/     cloud storage: providers, accounts, credentials, S3 adapter, dashboard commands, transfers, file management, usage
src-tauri/src/journal.rs operation journal;  backup/  account/  updates.rs  folder_sync/  automation/  overlay/  mixer/  network/  performance/
src-tauri/               tauri.conf.json, capabilities/, Cargo.toml, pricing/, patches/rfd (ADR-023)
server/                  account service (own crate and lock file)
scripts/                 release and isolation guards, release tools, icons, recovery tool
tests/desktop/           desktop drivers (Linux virtual display, Windows real and private desktop, Cloud Storage, autoclicker, overlay)
.github/workflows/       ci.yml, macos.yml, isolation-guard.yml (automatic); uptime.yml (every 15 min); release.yml, release-build.yml, desktop-*.yml (manual)
docs/                    architecture/, development/, status/, user/
```

Full map: [repository-map.md](architecture/repository-map.md).

## Entry points and boundaries

- Startup: `src-tauri/src/main.rs` → `sotyware_lib::run()` in `src-tauri/src/lib.rs`.
- The Linux tray backend is chosen in `src-tauri/Cargo.toml` (`tray-icon`
  with feature `ksni`, ADR-011), not in code.
- Showing the dashboard always goes through `show_dashboard()` in `lib.rs`;
  the dashboard is never created at runtime (only the notes overlay's window
  is), and destroyed only when the process ends.
- The mode is chosen in `select_mode()` from the tray result. Only
  `tray::unavailable_reason()` (Linux, typed `ksni`/`zbus` errors) may
  select dashboard-only mode; every other error stays fatal. No retries or
  polling.
- The frontend reaches Rust only through **191 custom commands** (listed in
  [overview.md](architecture/overview.md#components-and-boundaries)), one
  `allow-<command>` permission each, no `dialog:`/`fs:`/`updater:`
  permission and no custom events (progress goes over per-call channels),
  plus a few window calls granted at runtime (hide and theme in tray mode,
  the Windows title bar's controls, the overlay's drag and resize). No
  command returns a stored credential or accepts a local path; only the
  folder sync commands return one, the folder the user chose, and the
  Guild Wars 2 backup's, the game's folders (ADR-065).
- A new built-in feature is a module in `src-tauri/src/features/` plus one
  line in `builtin()`
  ([how](architecture/features.md#adding-a-built-in-feature)).
- Only `storage.rs` (and `src-tauri/src/storage/`) use SQLite; schema
  changes are appended to the migrations, never edited. Feature IDs are
  database keys: never change a released one.
- The single-instance plugin must stay the first plugin registered.
- Desktop tests run only a **test-profile build** that cannot reach the
  user's data (ADR-027).

Details: [overview.md](architecture/overview.md),
[decisions.md](architecture/decisions.md).

## Commands

```bash
npm ci
npm run tauri dev
npm run check && npm run build
npm run test:headless                      # rfd patch guard + release/isolation guards + frontend + Rust unit tests, no display needed
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm run build:test-profile && tests/desktop/run.sh   # desktop tests need a test-profile build (ADR-027); or: npm run test:desktop:virtual
npm run test:desktop:windows               # Windows, real desktop, moves the mouse
npm run test:desktop:windows:isolated      # Windows, private desktop, unattended (no tray)
```

**WSL:** non-interactive shells may pick up Windows `npm` from `/mnt/c` and
not find `node`/`cargo`. Fix `PATH` first:
[setup.md](development/setup.md#wsl2-notes). More:
[workflow.md](development/workflow.md).

## Tests

- Categories (headless, virtual display, private desktop, real desktop),
  every driver and how to run it: [testing.md](development/testing.md).
  CI: [testing.md](development/testing.md#ci).
- Results, with dates, commits and environments:
  [status.md](status/status.md) and its
  [validation matrix](status/status.md#validation-matrix).
- In short: unit and frontend tests run headless on Linux, Windows and both
  Macs in CI; the desktop drivers run the real binary on a Linux virtual
  display (Xvfb, stub tray host) and on native Windows 11; Cloud Storage,
  folder sync and file management ran against local test servers, and only
  downloads, uploads, browsing and the connection check also at Backblaze.
  Real GNOME on Wayland: driven by `tests/desktop/gnome.py`, no person. Never run: KDE, XFCE, a Linux desktop
  a person used, Windows 10, a Mac a person used, Hetzner.

## Platform limitations (summary)

Windows 11 is the primary runtime platform. Windows 10 and real Linux
desktops (GNOME, KDE, XFCE, Wayland) are not validated; the development
machine is WSL2 on Windows 11 (since 2026-12-03 also a temporary second
one, native Ubuntu 26.04.1 with GNOME on Wayland). Linux without a StatusNotifierWatcher
(vanilla GNOME) runs dashboard-only and not in the background (no XEmbed
fallback). Cloud credentials need the OS credential store, so Linux without
a Secret Service cannot store any. No autostart. Full list:
[limitations.md](status/limitations.md).

## Milestone and next steps

Milestone 0, proving the desktop runtime on Windows and Linux, is
implemented and validated natively on Windows 11 and in Linux simulation.
Next: the installation test of the published installers on a disposable
Windows 11, the manual check on Windows 11 and 10, then real Linux desktops.
Plans: [roadmap.md](status/roadmap.md); history:
[journal.md](status/journal.md).
