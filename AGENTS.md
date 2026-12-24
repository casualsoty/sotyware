# AGENTS.md

Canonical instructions for every coding agent (and human) working on sotyware.
Tool-specific files such as `CLAUDE.md` point here and must not add competing
rules. Start each task by reading [docs/CONTEXT.md](docs/CONTEXT.md).

## Project identity

- **Name:** `sotyware`, always lowercase, also at the start of a sentence and in UI
  text. Bundle identifier `com.sotyware.desktop`; Cargo package and binary
  `sotyware`; Rust library `sotyware_lib` ([why](docs/architecture/decisions.md#adr-007-library-crate-named-sotyware_lib)).
- **Purpose:** a desktop app that runs continuously in the background, stays
  lightweight, lives in the system tray and opens a dashboard window on demand.
  Where Linux has no tray host, it runs as a plain window instead
  (dashboard-only mode).
- **Platforms:** code and builds target Windows, Linux and macOS (Apple
  Silicon and Intel, ADR-037), and every change must keep all three working
  ([cross-platform.md](docs/development/cross-platform.md)); macOS is built
  and tested only on GitHub's hosted runners ([macos.md](docs/development/macos.md)).
  **Release support** is narrower: the releases, `v0.1.0` (published
  2026-11-15), `v0.1.1` (2026-11-16), `v0.1.2` (2026-11-17), `v0.1.3`
  (2026-11-19), `v0.1.4` (2026-11-25), `v0.1.5` (2026-11-25), `v0.1.6`
  (2026-11-26), `v0.1.7` (2026-12-02), `v0.1.8` (2026-12-03), `v0.1.9`
  (2026-12-10), `v0.1.10` (2026-12-14), `v0.1.11` (2026-12-15), `v0.1.12`
  (2026-12-18), `v0.1.13` (2026-12-21), `v0.1.14` (2026-12-23) and
  `v0.1.15` (2026-12-24), target
  Windows 11 only, and their
  installers have not yet been through the installation test; Windows 10 is not validated, Linux has
  run on a real desktop only driven by a script without a person
  (GNOME on Wayland, 2026-12-09), and macOS never on a Mac a person used, so
  none of them may be described as supported
  ([release.md](docs/development/release.md#support-scope)).
- **Current scope:** the desktop runtime (window, tray, lifecycle, single
  instance), built-in features enabled from the dashboard, cloud storage
  (accounts, browsing, downloads, uploads that never overwrite, file
  management as reviewed plans, ADR-026), the operation journal and
  recovery view (ADR-030), backups (ADR-031), optional sotyware accounts
  with end-to-end encrypted sync (ADR-032, notes and macros too: ADR-056,
  settings and per-computer state: ADR-058, ADR-059, turned on per account before 2027-01-02: ADR-060; service at
  `https://accounts.sotyware.com` since 2026-11-17, ADR-045, used by builds
  from `main` and `v0.1.2` onwards), signed updates from this public
  repository's GitHub Releases (ADR-033, ADR-036, ADR-039), the desktop
  shell (ADR-035, ADR-040), storage usage and costs (ADR-041), automatic
  account sync (ADR-042), folder sync (ADR-043), the autoclicker and macros
  (ADR-050), the gaming notes overlay with notes for each program
  (ADR-052, ADR-053, ADR-055), Coins collected on the dashboard
  (ADR-063, named gold until ADR-071) and the Backpack that shows them
  in slots the user arranges (ADR-074), today's Google Calendar on the Overview, linked through
  the browser and editable there (ADR-064), Guild Wars 2 add-on
  backups, a backup job that reads folders on this computer (ADR-065),
  a volume mixer for the output's and each program's volume (ADR-066),
  and the Network page, whose data never syncs (ADR-076), with a map of
  the way to the internet (ADR-077), also on a world map from location data
  the user may download (ADR-078), a Performance page with what sotyware
  itself uses (ADR-083), and the account service on a NAS at home
  (ADR-080; never run on a real one, production is still the VM).
  One line per feature, with links:
  [docs/CONTEXT.md](docs/CONTEXT.md#what-works-today). No other product
  features exist yet. What was tested where:
  [docs/status/status.md](docs/status/status.md).

### Terminology

| Term | Meaning |
| --- | --- |
| dashboard | the main webview window, label `main` (`DASHBOARD_LABEL`), the only one `tauri.conf.json` declares (the notes overlay's is created at runtime) |
| tray | the system tray icon and its menu |
| hide | make the dashboard invisible; process keeps running |
| close | the window manager's close (✕, Alt+F4); sotyware turns it into hide in tray mode, into quit in dashboard-only mode (the notes overlay's close always hides it) |
| quit | end the process; the tray "Quit" does this, and close in dashboard-only mode |
| tray mode | the tray icon exists; the normal, background-running mode (`OperatingMode::Tray`) |
| dashboard-only mode | Linux without a reachable tray host: no tray, no hide, close quits (`OperatingMode::DashboardOnly`) |
| open / show | `show_dashboard()`: un-minimize, show, focus the existing window |
| primary instance / second launch | the running process / a later start that hands over and exits |
| feature | a built-in Rust module implementing `Feature`, listed in `features::builtin()` and run by the `FeatureRegistry`; not a third-party plugin |
| enable / disable (a feature) | start it / stop it through the registry's lifecycle (`set_feature_enabled`) |
| feature preference | the user's saved enable/disable choice for one feature, keyed by its ID, in `preferences.sqlite3`; absent until the user switches the feature |
| storage account | one set of credentials at one cloud storage provider (`AccountConfig`, kebab-case ID); two keys at the same provider are two accounts |
| provider profile | what sotyware knows about one S3-compatible provider, as data (`ProviderProfile`); not code |
| plan (file operation) | what a copy, move, rename, delete or restore would do, computed by Rust with reads only and shown for review before anything changes (`PlanSummary`, ADR-026) |
| delete marker | what a delete adds on a versioned bucket instead of removing the object; the versions stay and the file can be restored |
| operation journal | `operations-journal.sqlite3`: each upload, download temporary file, staging folder and file operation is recorded before it can change anything and removed once its outcome is confirmed; what is left after a crash is shown in the recovery view (ADR-030) |
| backup job / snapshot | a configured copy of an account's bucket (or folder) into another destination / one completed run's manifest (`snapshots/<job>/<time>-<id>.json`) listing every object and its content blob (ADR-031) |
| vault / account key / recovery key | the end-to-end encrypted sync document / the random key that encrypts it / the 256-bit key shown once that can unwrap the account key on a new computer (ADR-032) |
| enrolled device | a computer whose sealed copy of the account key is stored at the service (unlocked with the recovery key or approved by another enrolled device) |
| sync item / blob | a note's text or a macro document synced through the sotyware account beside the vault / its encrypted content: chunks stored as immutable items at the service, with its own key, SHA-256 and chunk ids in the vault record (ADR-056) |
| provider capability | one behaviour a provider may or may not have (conditional writes, delete markers, …) with its evidence: documented, verified at the provider, assumed from Amazon S3, or unknown (ADR-029) |
| test profile | a directory a desktop test creates for one run; a test-profile build (Cargo feature `test-profile`) refuses to start without one and keeps its databases, webview data and credentials (own namespace) inside it (ADR-027) |
| sync / sync folder (folder sync) | one storage account's bucket kept in step with one folder on this computer, in both directions, in the background (`SyncConfig`, ADR-043) / that folder, chosen by the user, marked by `.sotyware-sync/root.json`; not the vault sync of the sotyware account |
| synced state | per path, what the sync folder and the bucket last agreed on (local stamp, SHA-256, ETag); the base of folder sync's three-way comparison |
| sync trash / deletion guard | `.sotyware-sync/trash/<day>/`: files folder sync removed here because they were deleted in the bucket, kept 30 days / the rule that holds a pass's deletions for the user's answer when they are many (≥ 1,000, or ≥ 50 and more than half of the synced files) |
| autoclicker / session (automation) | the built-in feature `autoclicker` and its page (ADR-050) / the one thing that may run at a time: the clicker, a recording or a macro's playback |
| macro / action | a recorded or written sequence of input with its timing and playback settings, stored as a versioned JSON document (`Macro`) / one step of it (`Action`: move, button, click, scroll, key, keys, wait, pause), done its delay after the previous one |
| profile (automation) | a named set of the clicker's configuration, shortcuts and a macro to play (`Profile`); the default profile is the one sotyware starts with |
| binding / emergency stop | a shortcut that can be switched off without forgetting its keys (`Binding`, a `Chord` like `Ctrl+Alt+KeyR`) / the binding shared by every profile that stops whatever runs and releases what it held |
| input backend | the platform's implementation of `automation::input::Backend` (Windows: SendInput, low-level hooks, RegisterHotKey; X11: XTest, RECORD, XGrabKey) |
| notes overlay / note | the built-in feature `notes-overlay` and its window, label `overlay` (`OVERLAY_LABEL`), created at runtime (ADR-052) / one titled Markdown text in it (`Note`, in `notes.sqlite3`) |
| interactive / passive (overlay) | the overlay takes clicks and, when asked, the keyboard / clicks go through it to the window below and it never takes the keyboard (`Mode`); switched by its shortcut, never stuck |
| open note / note set (overlay) | a note with a tab in the overlay; closing the tab keeps the note / the open notes and the one shown (`NoteSet`): the general set, and one per program (ADR-055) |
| program (overlay) / window in front | a game or other program the overlay keeps a note set for, recognised by its file name and optionally part of its window title (`Program`, in the overlay's settings) / the window that has the keyboard, as the input backend reports it (`FrontWindow`, `Backend::watch_front`); sotyware's own windows never count |
| Coins / coin / wallet | the currency collected on the dashboard, always written with a capital C, only collected, never spent (ADR-063; called gold until ADR-071, a name kept only where it is stored or synced: `gold.sqlite3`, the `gold:` records, the feature id `gold-coins`) / one clickable coin worth 10 Coins, chosen by Rust (`coins_next_coin`), collected once (`coins_collect`) / this computer's Coins in one sotyware account: a random id and an amount that only grows, synced as a per-device record (`gold:`); Coins collected signed out are *unsynced* until the next sync moves them into the wallet |
| Backpack / slot / stack | the inventory page showing what the user collected, for now only Coins (`Backpack`, ADR-074) / one of its 40 places / an amount of one item in one slot, with no maximum; moved, split (Alt) and merged by the user, never deleted |
| calendar / link (calendar) | the built-in feature `calendar` and the Overview's calendar card (ADR-064) / the refresh token Google gave for one Google account, with its address, in the OS credential store (entry `google-calendar`) and, from 2027-01-10, the vault record `calendar-link:google`; never a sotyware account or a storage account |
| volume mixer / channel | the built-in feature `volume-mixer` and its **Volume Mixer** page (ADR-066) / one volume in it: the default output device's (`output`) or one program's, all its audio streams together (`app:<key>`) |
| Network page / interface / network card | the built-in feature `network` and its page (ADR-076) / one network interface as the system lists it / a physical one, the only kind whose traffic counts towards the total and the history |
| network map / route / step | the Network page's drawing of the way from this computer to the internet (ADR-077) / what a trace found on the user's click / one router on it, or the target (`Hop`) |
| Performance page / in the background, out of sight | what sotyware's own processes use (ADR-083) / the dashboard hidden or minimized; its webview then rests (`dashboard_rest`) |
| location data / site | DB-IP's city database, downloaded on the user's click, `network-locations-<month>.mmdb` (ADR-078) / the one of Cloudflare's data centres that answered a trace, named by an airport's code |
| own server / fingerprint / administrator | an account service the user runs, chosen per computer under Account › Server (ADR-080) / the SHA-256 of its certificate, the only one the app then accepts / the one account that may update it |
| update manifest / version floor | `sotyware-update.json`, the minisign-signed description of a release (version, channel, per-platform installer URL, signature and SHA-256) / the highest version a verified manifest ever offered this installation; anything lower is refused as a replay (ADR-033) |

Use these words consistently in code, UI, commits and docs. Docs use British
spelling ("behaviour").

## Technology stack

Declared ranges are in the manifests; resolved versions are from the lockfiles
(`package-lock.json`, `src-tauri/Cargo.lock`) as of 2026-11-15 (rfd built from a local patched copy, ADR-023).

| Component | Declared | Resolved |
| --- | --- | --- |
| Tauri (Rust crate, feature `tray-icon`) | `2` | 2.12.5 |
| tauri-build | `2` | 2.7.4 |
| tauri-plugin-single-instance (desktop targets only) | `2` | 2.5.5 |
| tauri-plugin-dialog (desktop targets only; Rust-side save dialog for cloud downloads, no frontend permission) | `2` | 2.8.4 (with `rfd` 0.17.2: GTK 3 on Linux, common item dialog on Windows; **built from `src-tauri/patches/rfd`** through `[patch.crates-io]`, Windows dialog paths read as `OsString`, ADR-023; `tauri-plugin-fs` 2.7.1 as its dependency, not registered) |
| Rust | edition 2024, `rust-version = "1.90"` | developed with 1.99.1 |
| `serde` (feature `derive`; already in the tree through Tauri) | `1` | 1.0.229 |
| `rusqlite` (feature `bundled`, no default features; feature preferences) | `0.41` | 0.41.1 |
| `libsqlite3-sys` (through `rusqlite`; compiles the bundled SQLite) | through `rusqlite` | 0.39.1 (SQLite 3.54.1) |
| `@tauri-apps/api` (only runtime JS dependency) | `^2.12.4` | 2.12.4 |
| `@tauri-apps/cli` | `^2.12.4` | 2.12.4 |
| Svelte | `^5.57.3` | 5.57.3 |
| `@sveltejs/vite-plugin-svelte` | `^7.3.1` | 7.3.1 |
| Vitest (frontend tests) | `^4.1.12` | 4.1.12 |
| happy-dom (DOM for Vitest) | `^21.0.4` | 21.0.4 |
| svelte-check | `^4.7.8` | 4.7.8 |
| TypeScript | `~6.0.3` | 6.0.3 |
| Vite | `^8.3.7` | 8.3.7 |
| Node.js | `^20.19 \|\| ^22.12 \|\| >=24` (dependency `engines`) | developed with 24.22.0 |
| Package manager | npm (lockfile v3) | developed with 11.19.1 |
| `tray-icon` (through Tauri; Linux-only direct dependency adds feature `ksni`) | `0.25` | 0.25.1 |
| `ksni` (Linux tray backend, pure Rust over `zbus` 5.19.0) | through `tray-icon`; also a Linux-only direct dependency `0.3` (no features, to name its error types) | 0.3.7 |
| `zbus` (Linux only) | through `ksni` and the single-instance plugin; also a Linux-only direct dependency `5` (no features, to name its error types) | 5.19.0 |
| `aws-sdk-s3` (no default features; `rt-tokio`, `http-1x`; cloud storage proof of concept) | `1` | 1.102.0 (newest supporting Rust 1.90) |
| `aws-smithy-http-client` (feature `rustls-ring`: rustls on ring, not aws-lc-rs) | `1` | 1.1.9 |
| `tokio` (`fs`, `io-util`, `net`, `sync`, `rt`, `time`; already in the tree through Tauri; `net` for the calendar's loopback redirect, ADR-064, already compiled through reqwest and hyper) | `1` | 1.54.1 |
| `http-body` (the upload request body's `Body` trait, ADR-021; already in the tree through `aws-sdk-s3` and hyper) | `1` | 1.1.0 |
| `sha2` (already in the tree through Tauri) | `0.10` | 0.10.9 |
| `serde_json` (already in the tree through Tauri; backup manifests and job configurations, ADR-031, and the recorder) | `1` | 1.0.154 |
| Vault cryptography (ADR-032, RustCrypto): `chacha20poly1305` (XChaCha20-Poly1305; `alloc`, `getrandom`), `crypto_box` (X25519 sealed boxes; `seal`, `salsa20`, `getrandom`), `hkdf` (already in the tree), `zeroize`, `base64` (already in the tree) | `0.10`, `0.9`, `0.12`, `1`, `0.23` | 0.10.1, 0.9.1, 0.12.4, 1.9.1, 0.23.1 |
| Account service client (ADR-032): `reqwest` (already in the tree through Tauri; `json`, `rustls-no-provider`: the TLS config is built with ring, never aws-lc-rs), `rustls` (`ring`, `std`, `tls12`), `rustls-native-certs` (both already in the tree) | `0.13`, `0.23`, `0.8` | 0.13.5, 0.23.46, 0.8.5 |
| `sotyware-server` (path `../server`) and `axum` (dev only: the end-to-end account tests run the service in process; it brings the service's `lettre` tree into the desktop lock file, ADR-044) | path, `0.8` | 0.1.0, 0.8.9 |
| `aws-smithy-runtime-api`, `aws-smithy-types` (optional, only with the off-by-default feature `request-recorder`, ADR-024; already in the tree; also dev-only for `hook_assumptions.rs`) | `1`, `1` | 1.11.3, 1.4.3 |
| `tauri-plugin-updater` (desktop targets only, no default features, `rustls-tls`: rustls without a provider, sotyware passes its ring-based TLS configuration; driven from Rust only, ADR-033) | `2` | 2.14.1 |
| `minisign-verify` (the update manifest's signature, ADR-033; already in the tree through the updater) | `0.3` | 0.3.0 |
| `notify` (desktop targets only, no default features but `macos_fsevent`: folder sync's file watcher, ADR-043; adds `notify-types`, `inotify`, `inotify-sys`, `kqueue`, `kqueue-sys`, `objc2-core-services`) | `8` | 8.2.2 |
| `netdev` (desktop targets only, no default features but `gateway`, `apple-system-configuration-extra`: the Network page's interfaces, ADR-076; adds `mac-addr`, `netlink-packet-core`, `netlink-packet-route`, `netlink-sys`, `objc2-system-configuration`) | `0.48` | 0.48.1 |
| `tauri-plugin-opener` (desktop targets only: folder sync's "Open folder" through its `open_path` and the feedback buttons through its `open_url` (feedback, bug reports, privacy notice: ADR-049), called from Rust; not registered, no `opener:` permission, ADR-043; adds `open`, `is-wsl`, `is-docker`) | `2` | 2.7.3 |
| `rustix` (Unix only, `fs`, `std`: folder sync's free space, `statvfs`; Linux only also `event`, `pipe`: the autoclicker's X11 shortcut thread, ADR-050, and `process`: the pidfds an exit waits on, ADR-062; already in the tree with all five) / `windows-sys` (Windows only, `Win32_Storage_FileSystem`: free space and the hidden attribute; `Win32_Foundation`, `Win32_Graphics_Gdi`, `Win32_System_LibraryLoader`, `Win32_System_Threading`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`: the autoclicker's input backend, ADR-050; `Win32_UI_Accessibility`: its WinEvent hooks for the window in front, ADR-055; `Win32_System_Registry`: the Guild Wars 2 install folder (`RegGetValueW`), ADR-065; `Win32_NetworkManagement_IpHelper`, `Win32_NetworkManagement_Ndis`, `Win32_Networking_WinSock`: network counters and connections, ADR-076, and pings, ADR-077; `Win32_System_Diagnostics_ToolHelp`, `Win32_System_ProcessStatus`, `Win32_System_SystemInformation`: sotyware's own processes, ADR-083; every feature already compiled in the tree) | `1` / `0.61` | 1.1.6 / 0.61.2 |
| `windows` (Windows only: the volume mixer's Core Audio COM interfaces, ADR-066; features `Win32_Devices_FunctionDiscovery`, `Win32_Foundation`, `Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_Threading`, `Win32_System_Variant`, `Win32_UI_Shell_PropertiesSystem`; already in the tree through webview2-com and tao) | `0.62` | 0.62.2 |
| `libc` (Linux: the ICMP socket's error queue for the Network page's route, ADR-077; macOS: this process's processor time and memory, ADR-083; already in the tree) | `0.2` | 0.2.191 |
| `webview2-com` (Windows only: the hidden dashboard's memory target, ADR-083; already in the tree through wry) | `0.39` | 0.39.1 |
| `maxminddb` (no features: reads the Network page's location data, ADR-078; adds `ipnetwork`) | `0.34` | 0.34.1 |
| `flate2` (already in the tree through Tauri: unpacks that download) | `1` | 1.1.11 |
| `x11-dl` (Linux only: the autoclicker's X11 backend, ADR-050; loads libX11, libXtst, libXrandr at runtime; already in the tree through tao and wry) | `2` | 2.21.0 |
| `semver` (update versions and the version floor, ADR-033; already in the tree through Tauri) | `1` | 1.0.28 |
| `minisign` (dev only: signs test manifests and packages with keys generated in the tests) and `tauri` feature `test` (dev only: the mock runtime that drives the updater plugin in tests) | `0.7`, `2` | 0.7.9, 2.12.5 |
| `keyring-core` (cloud account credentials, ADR-017) | `1` | 1.0.1 |
| `windows-native-keyring-store` (Windows only, no default features: Credential Manager) | `1` | 1.1.0 |
| `apple-native-keyring-store` (macOS only, no default features, `keychain`: the login keychain, ADR-037) | `1` | 1.0.2 |
| `security-framework` (macOS only, no default features: names the Keychain's error type; already in the tree) | `3` | 3.7.0 |
| `zbus-secret-service-keyring-store` (Linux only, `rt-async-io-crypto-rust`: Secret Service on the existing `zbus`) | `1` | 1.0.1 |
| `secret-service` (Linux only, through the store above; also a direct dependency without features, to name its error type) | `5` | 5.1.0 |
| `s3s` + `s3s-fs` (dev only: in-process S3 test server), `hyper-util` (dev only), `digest` (dev only, pinned `=0.11.0-rc.4` for `s3s`) | `0.12` | 0.12.0 |
| `hyper` (dev only, already in the tree: the test server's per-request service, which reads a request it refused with 412 to its end) | `1` | 1.12.0 |
| `http` (dev only, already in the tree: the test server's `ListMultipartUploads` route) | `1` | 1.5.0 |
| `bytes`, `futures-core` (dev only, already in the tree: the test server's slow, stalled or cut-off object bodies) | `1`, `0.3` | 1.12.1, 0.3.34 |
| Linux webview / tray | WebKitGTK 4.1 / StatusNotifierItem via `ksni` (libayatana-appindicator3 is not loaded) | system packages / crate |
| **Account service** (`server/`, own `Cargo.lock`, ADR-032): `axum` (http1, json, tokio, query), `tokio`, `serde`, `serde_json`, `rusqlite` (bundled, backup), `argon2` (Argon2id), `getrandom`, `sha2`, `subtle`, `base64`, `lettre` (no default features; `smtp-transport`, `builder`, `hostname`, `tokio1-rustls`, `ring`, `rustls-native-certs`: SMTP over rustls on ring, ADR-044; adds `rustls` 0.23.46, `tokio-rustls` 0.26.6, `rustls-native-certs` 0.8.5, `hostname` 0.4.2); for a NAS (ADR-080) also direct: `rustls` 0.23.46 and `tokio-rustls` 0.26.6 (ring), `rcgen` `0.14` 0.14.12 (its certificate), `minisign-verify` `0.3` and `semver` `1` (updates); dev: `minisign` `0.7`, `tower`, `http-body-util`, `tokio` (`io-util`: the test SMTP server) | `0.8`, `1`, `1`, `1`, `0.41`, `0.5`, `0.3`, `0.10`, `2`, `0.22`, `0.11.23`; `0.5`, `0.1`, `1` | 0.8.9, 1.54.1, 1.0.229, 1.0.154, 0.41.1, 0.5.3, 0.3.4, 0.10.9, 2.6.1, 0.22.1, 0.11.23; 0.5.3, 0.1.5, 1.54.1 |
| Windows webview | WebView2 | system |

Re-check this table against the lockfiles when you change dependencies.

## Architecture

Implemented today (details in [docs/architecture/](docs/architecture/overview.md)):

- **Entry point:** `src-tauri/src/main.rs` → `sotyware_lib::run()` in
  `src-tauri/src/lib.rs`.
- **Runtime:** `run()` builds the Tauri app: single-instance plugin (first, desktop
  only) → `FeatureRegistry` from `features::builtin()` (managed state) →
  `build()` → feature preferences loaded from SQLite (managed state, before the
  event loop) → `app.run()`: window `main` from `tauri.conf.json` (created
  hidden) → `setup` creates the tray, picks the `OperatingMode`
  (`select_mode`), starts the features that are enabled (stored choice, else
  default), then gives the dashboard its chrome (Windows: `title_bar`) and its
  place (`window_state`: saved, else half the primary work area, at least
  900 × 540, centred) and
  shows it (ADR-040) → event loop. `RunEvent::Exit` stops the running
  features, closes the preferences and saves the window placement.
- **Operating modes:** tray mode when the tray is created. Dashboard-only mode
  when `tray::unavailable_reason()` recognises a missing Linux tray host (no
  session bus, no StatusNotifierWatcher, no StatusNotifierHost). Any other tray
  error → `exit(1)`. Platform checks stay in `unavailable_reason()`; other code
  sees only the mode.
- **Window lifecycle:** the dashboard's close is turned into hide in tray
  mode and into `exit(0)` in dashboard-only mode (the notes overlay's close
  hides it in both); implicit exits (`ExitRequested { code: None }`) are
  blocked; only `exit(code)` ends the process.
- **Tray:** `src-tauri/src/tray.rs`, "Open Dashboard" → `show_dashboard()`,
  "Quit" → `exit(0)`. Exists in tray mode only.
- **Single instance:** second launch hands over to the primary, which calls
  `show_dashboard()`; the new process exits 0. Same in both modes.
- **Built-in features:** `src-tauri/src/features/` (`Feature` trait, `builtin()`
  list, `FeatureRegistry` with states registered/disabled/initializing/running/
  failed/stopping, per-feature error isolation; the `backup-scheduler` and
  `update-check` features; the `example` feature was removed 2026-11-15). Details
  and how to add a feature: [features.md](docs/architecture/features.md).
- **Feature preferences:** each user switch is saved in `preferences.sqlite3`
  in Tauri's `app_local_data_dir()`; startup uses the stored choice, else
  `enabled_by_default`. Policy in `src-tauri/src/features/preferences.rs`
  (`FeaturePreferences`, `PreferenceStore` trait), SQLite only in
  `src-tauri/src/storage.rs` (schema version `PRAGMA user_version`,
  append-only `MIGRATIONS`). Loaded in `run()` between `build()` and `run()`;
  the registry never touches storage
  ([ADR-015](docs/architecture/decisions.md#adr-015-feature-preferences-are-stored-in-sqlite-behind-a-narrow-store-trait)).
- **Cloud storage:**
  `src-tauri/src/cloud/`: provider profiles as data (`backblaze-b2`,
  `hetzner`, `nas`: an S3 server on a NAS on the local network, plain
  `http` accepted there, ADR-072, `s3-compatible`), accounts without secrets (`AccountConfig`,
  `Accounts`, `AccountStore`; SQLite `cloud-accounts.sqlite3` in
  `storage.rs`), credentials by account id in the OS credential store only
  (`CredentialStore` trait, `OsCredentialStore` in `cloud/keyring.rs`:
  Windows Credential Manager, Linux Secret Service; no fallback; environment
  variables only in test builds), and one S3 adapter (`S3Store`,
  `aws-sdk-s3`) with end-to-end SHA-256 and a transfer queue per account.
  Its upload (`S3Store::upload` in `cloud/s3/upload.rs`) refuses an existing key, re-hashes what it sends,
  has one commit point for cancellation, aborts failed multipart uploads
  (after awaiting, at most 5 s, a cancelled part that was handed over
  completely, [ADR-025](docs/architecture/decisions.md#adr-025-a-cancelled-part-that-was-handed-over-completely-is-awaited-before-the-abort)),
  verifies by `HeadObject` and times out on stalls instead of the read
  timeout ([ADR-021](docs/architecture/decisions.md#adr-021-uploads-have-one-commit-point-re-hash-what-they-send-verify-by-head-and-time-out-on-stalls-not-on-duration)).
  The dashboard reaches only the account part, through `cloud/dashboard.rs`
  (`CloudAccounts`, managed state loaded in `run()` before the event loop, no
  credential read at startup): list, add, edit, remove accounts and a
  connection check (`S3Store::check_bucket`: `HeadBucket`, at most one
  `ListObjectsV2` of one key; never `ListBuckets`). Credential-store and
  SQLite work runs in `spawn_blocking`. Read-only browsing of an account's
  configured bucket goes through `cloud/browser.rs` (`list_cloud_folder`:
  one `ListObjectsV2` page of one folder level, delimiter `/`; the
  provider's continuation token stays in Rust behind a cursor tied to the
  account, bucket and prefix). No command deletes or otherwise changes
  objects, or returns a credential. One file at a time can be downloaded
  through `cloud/download.rs` (`download_cloud_file`, `cancel_cloud_download`,
  `retry_cloud_download`; `CloudDownloads` managed state, one slot): Rust
  opens the native save dialog (`tauri-plugin-dialog`; the frontend never
  sends a path), `S3Store::download` streams into a temporary file next to
  the destination, verifies size and stored SHA-256, then moves it into
  place; progress goes over a Tauri `Channel` passed with the command;
  quitting cancels a running download. Upload batches go through
  `cloud/upload.rs` (`upload_cloud_files`, `cancel_cloud_upload`,
  `retry_cloud_upload`; `CloudUploads` managed state, its own slot, one
  batch at a time beside one download): Rust opens the native multi-file
  dialog (the page sends only the destination folder and never receives a
  path), checks up to 100 files before sending anything (invalid ones are
  skipped with a reason), then uploads them one after another through
  `S3Store::upload` after a `HeadObject` that skips existing objects; events
  with `seq` and one final summary go over a per-batch `Channel`; retry
  takes only eligible files; multipart ids whose abort failed are kept in
  memory and aborted again on retry and on quit (bounded wait). The
  browser's upload panel (`src/CloudUpload.svelte`) calls them and only
  shows what the events say. File management (ADR-026): `cloud/operations.rs`
  (`CloudOperations`, its own slot: plan / discard / start / cancel / retry of
  copy, move, rename, delete and restore; folders are prefixes enumerated
  when planning; copies are `CopyObject` with metadata and the planned ETag,
  verified; moves delete sources only after every copy is verified; deletes
  report delete markers; restore removes exactly the newer delete markers),
  `cloud/manage.rs` (create folder, properties, previews, search with
  cursors in Rust, deleted items, presigned share links),
  `cloud/bulk_download.rs` (`BulkDownloads`: several files and folders into
  a picked folder via a staging folder, never replacing), the folder upload
  in `cloud/upload.rs`, `cloud/drop.rs` (`CloudDrops`: dropped paths kept in
  Rust), `cloud/places.rs` (`CloudPlaces`: favorites and recent items in
  `cloud-places.sqlite3`) and `cloud/s3/manage.rs` (the requests).
  Provider behaviour is a capability model with evidence in
  `cloud/provider.rs` (ADR-029); `If-None-Match: *` is sent only where
  `conditional_put` is established (no shipped profile).
  **Operation journal** (ADR-030): `src-tauri/src/journal.rs` (`Journal`,
  `JournalStore`; SQLite `operations-journal.sqlite3` in `storage.rs`);
  every slot records itself (`record_in`); at startup `clean_local` removes
  only sotyware's own recorded temporary files and staging folders;
  `cloud/recovery.rs` lists, inspects (reads only), dismisses entries and
  lists/aborts incomplete multipart uploads one by one; page
  `src/CloudRecovery.svelte`.
  **Backups** (ADR-031): `src-tauri/src/backup/` (`model.rs` pure rules:
  manifest format, change check, retention, health; `engine.rs`: run,
  verify, prune, restore over two `S3Store`s through a spool folder;
  `mod.rs`: `Backups` managed state with `backup.sqlite3`, one task at a
  time, the scheduler, nine commands); the `backup-scheduler` feature;
  page `src/Backup.svelte`; standalone `scripts/recovery/sotyware-restore.py`.
  **Accounts and sync** (ADR-032): `src-tauri/src/account/` (`crypto.rs`:
  XChaCha20-Poly1305 envelopes, HKDF recovery and key-proof derivations,
  X25519 sealed boxes, recovery key format, fingerprints, sync item
  chunks; `vault.rs`: the vault document (format 2 once it holds items),
  known record kinds and three-way merge with conflict copies; `items.rs`:
  notes and macros as sync items, blobs beside the vault (ADR-056);
  `settings.rs`: settings as vault records, `SettingSource` (ADR-058);
  `client.rs`:
  HTTPS to the service (loopback HTTP only for development); `mod.rs`:
  `AccountService`, 25 commands, `OwnServer`: a server of the user's own,
  its certificate pinned, updated from the app, ADR-080); secrets in the OS store through
  `cloud::keyring::OsSecretStore` (entries `sotyware-account/<name>`),
  local state in `account.sqlite3`; `PRODUCTION_SERVER` is
  `https://accounts.sotyware.com` (ADR-045; test-profile builds have none);
  `SOTYWARE_ACCOUNT_SERVER` only in debug and test-profile builds; page
  `src/Account.svelte`.
  **Updates** (ADR-033, ADR-036, ADR-039, [updates.md](docs/architecture/updates.md)):
  `src-tauri/src/updates.rs` (`Updates` managed state, six commands,
  `updates.sqlite3` with the version floor): `latest.json` and its
  minisign signature from the latest release of this repository
  (`release_repository!` → `RELEASE_REPOSITORY` `casualsoty/sotyware`,
  `MANIFEST_URL`, at
  most five HTTPS redirects, one refetch on a signature mismatch) are
  verified with the key compiled in from `src-tauri/update-key.pub`
  (empty: updates off; endpoint and key from `SOTYWARE_UPDATE_*` only in
  debug and test-profile builds) before `tauri-plugin-updater` gets exactly
  that manifest (`restore_update`), downloads, verifies the package
  signature and its version, then sotyware checks the SHA-256 and installs
  only on the user's click while nothing else runs; Windows' installer
  restarts sotyware (`release_resources` runs first), macOS and Linux
  replace in place and `restart_after_update` uses `request_restart`;
  platform entries for Windows (nsis, msi), macOS (aarch64, x86_64 app)
  and Linux (appimage, deb, rpm); automatic checks are the built-in
  feature `update-check`; Settings › About & updates and one notification
  in the shell; release tools `scripts/update-manifest.mjs` and
  `scripts/release-assemble.sh`; releases only through
  `.github/workflows/release.yml` (dry runs sign with a throwaway key;
  only its publish job, in the `release` environment, gets the signing
  key; Apple credentials only in `macos-signing`)
  ([cloud-storage.md](docs/architecture/cloud-storage.md#dashboard),
  [ADR-016](docs/architecture/decisions.md#adr-016-cloud-storage-goes-through-one-generic-s3-adapter),
  [ADR-017](docs/architecture/decisions.md#adr-017-cloud-account-credentials-live-only-in-the-os-credential-store),
  [ADR-018](docs/architecture/decisions.md#adr-018-the-dashboard-manages-cloud-accounts-through-six-narrow-commands),
  [ADR-019](docs/architecture/decisions.md#adr-019-read-only-bucket-browsing-is-one-command-with-cursors-kept-in-rust),
  [ADR-020](docs/architecture/decisions.md#adr-020-single-file-downloads-go-through-a-save-dialog-opened-by-rust-one-at-a-time-with-progress-on-a-channel),
  [ADR-022](docs/architecture/decisions.md#adr-022-upload-batches-run-one-file-after-another-in-their-own-slot-with-paths-kept-in-rust)).
- **Test profiles (desktop test builds only, ADR-027):** the
  off-by-default Cargo feature `test-profile` (also turned on by
  `request-recorder`) adds `src-tauri/src/test_profile.rs`: the app refuses
  to start (exit 3) unless `SOTYWARE_TEST_PROFILE` names a profile the
  driver created, refuses one inside its own folders, runs under the
  identifier `com.sotyware.desktop.test`, keeps databases and webview data
  in the profile and credentials in their own namespace
  (`CredentialNamespace`, service `com.sotyware.desktop.test` + nonce;
  the app's own namespace is not compiled in), and writes an
  acknowledgement the drivers check before touching the window. Built
  only into `--target-dir target/test-profile` (or `target/recorder`),
  never packaged (`scripts/check-release-binary.mjs`). Every desktop driver
  uses it (`tests/desktop/test_profile.py`, `TestProfile.psm1`);
  `scripts/check-desktop-isolation.mjs` (in `test:headless`) keeps them
  from naming the user's folders or credentials
  ([ADR-027](docs/architecture/decisions.md#adr-027-desktop-tests-run-a-test-profile-build-that-cannot-reach-the-users-data)).
- **Request recorder (test builds only):** the off-by-default Cargo
  feature `request-recorder` adds `src-tauri/src/cloud/recorder.rs`, one
  read-only SDK interceptor per `S3Store` (installed in `S3Store::new`)
  that records the app's own S3 requests, redacted, when the
  `SOTYWARE_REQUEST_RECORD_*` variables are set. Built only into
  `--target-dir target/recorder` (build.rs), never packaged
  (`scripts/check-release-binary.mjs`, `beforeBundleCommand`)
  ([ADR-024](docs/architecture/decisions.md#adr-024-an-opt-in-request-recorder-observes-the-apps-own-s3-requests-through-an-sdk-interceptor-compiled-only-into-a-test-build),
  [cloud-storage.md](docs/architecture/cloud-storage.md#request-recorder)).
- **Folder sync** (ADR-043, [folder-sync.md](docs/architecture/folder-sync.md)):
  `src-tauri/src/folder_sync/` (`model.rs` pure rules: paths and names,
  exclusions, the decision table, conflict names, deletion guard, retries;
  `scan.rs`: walk, stamps, hashes, marker, `.sotyware-sync` staging and
  trash, free space; `engine.rs`: one task per sync, passes, listing,
  planning, actions with live checks; `watch.rs`: `notify`; `migrate.rs`:
  moving a sync folder; `mod.rs`: `FolderSyncs` managed state, live status,
  16 commands), `src-tauri/src/storage/folder_sync.rs`
  (`folder-sync.sqlite3`, TEMP scan tables, the planning query), the
  built-in feature `folder-sync`, `S3Store::upload_with`
  (`Destination::Replace` of the synced ETag, stored modification time);
  page `src/CloudSync.svelte` (the bucket's Sync tab), the sidebar's
  indicator through `src/folderSyncModel.svelte.ts`.
- **Autoclicker and macros** (ADR-050, [automation.md](docs/architecture/automation.md)):
  `src-tauri/src/automation/` (`model.rs` pure rules: clicker
  configuration, actions, macros, playback, profiles, settings, bindings
  and conflicts, screen geometry, the export file; `keys.rs`: the key
  table, `Key`, `Chord`; `timing.rs`: `Control`, `Clock`; `input.rs`: the
  `Backend` trait, `Output` (held input released on every exit path, also
  from a panic hook), `MockBackend`; `clicker.rs`, `recorder.rs`,
  `player.rs`: the engines; `native.rs`, `windows.rs` (SendInput, low-level
  hooks, RegisterHotKey on one input thread), `x11.rs` (XTest, RECORD,
  XGrabKey; refused on Wayland); `mod.rs`: `Automation` managed state, one
  session at a time, shortcut registration, the live status on a channel,
  29 commands), `src-tauri/src/storage/automation.rs`
  (`automation.sqlite3`), the built-in feature `autoclicker` (off by
  default), page `src/Autoclicker.svelte` (its own JS chunk) with its tabs,
  the sidebar's indicator through `src/automationModel.svelte.ts`.
- **Gaming notes overlay** (ADR-052, [notes-overlay.md](docs/architecture/notes-overlay.md)):
  `src-tauri/src/overlay/` (`model.rs` pure rules: notes, order, limits,
  settings, state, links, programs and note sets (ADR-055);
  `placement.rs`: corners, scaling, restore;
  `host.rs`: `OverlayHost` on Tauri, the window built at runtime;
  `focus.rs`: Windows foreground and stacking; `mod.rs`: `NotesOverlay`
  managed state, `NotesStore`, the shortcuts and the window in front
  (`watch_front`, `track_window`: WinEvent hooks on Windows,
  `_NET_ACTIVE_WINDOW` and `DestroyNotify` on X11) through a second
  instance of the automation `Backend`, the status on a channel, 21
  commands),
  `src-tauri/src/storage/notes.rs` (`notes.sqlite3`),
  `src-tauri/src/automation/claims.rs` (which feature holds which chord),
  the built-in feature `notes-overlay` (off by default), the capability
  `notes-overlay` (`capabilities/overlay.json`, the overlay's window
  only), page `overlay.html` (`src/overlayMain.ts`,
  `src/NotesOverlay.svelte`, `src/NoteView.svelte`, `src/noteMarkdown.ts`,
  `src/noteAutosave.ts`, `src/noteEditing.ts`), its settings
  `src/NotesOverlaySettings.svelte`, and the dashboard's **Notes** page
  `src/Notes.svelte`, which edits the same notes whether or not the
  feature runs (each window told of the other's changes through the
  status: `notesSeq`, `dashboardNotesSeq`).
- **Coins** (ADR-063, ADR-071): `src-tauri/src/coins.rs` (`Coins` managed state:
  unsynced Coins and one wallet per account, the coin Rust allows, three
  commands; pure rules `balance`, `wallets_in`, `coin_delay`),
  `src-tauri/src/storage/coins.rs` (`gold.sqlite3`), the built-in feature
  `gold-coins` (on by default, off in test-profile builds), the setting
  source `account::settings::CoinWallets` (per-device `gold:` records);
  page side `src/coinsModel.svelte.ts`, `src/CoinLayer.svelte` (the coin
  layer in `App.svelte`), `src/Coin.svelte` and the amount in
  `src/Sidebar.svelte`; the 3D coin (ADR-075): sprite sheets in
  `src/assets/coins/sprites/` rendered from `design/coin-3d/build_coin.py`,
  played by `src/CoinSprite.svelte` with `src/coinSprite.ts`, on the
  dashboard and in the Backpack.
- **Backpack** (ADR-074, [features.md](docs/architecture/features.md#backpack)):
  `src-tauri/src/backpack.rs` (`Backpack` managed state, not a feature:
  the arrangement of 40 slots; pure rules `arrange`, checked against the
  Coins on every read, and `apply_move`; the item catalogue
  `item_info`; two commands), `src-tauri/src/storage/backpack.rs`
  (`backpack.sqlite3`, never synced); page `src/Backpack.svelte` (drags
  with pointer events, Alt to split, keyboard moves, tooltips) with
  `src/backpack.ts`, opened from the sidebar's **Backpack** link beside
  the Coins.
- **Calendar** (ADR-064, [calendar.md](docs/architecture/calendar.md)):
  `src-tauri/src/calendar/` (`model.rs` pure rules: PKCE, the sign-in
  address and its loopback answer, Google's calendars and events, what may
  be edited, drafts; `google.rs`: HTTPS to Google's token endpoint and
  Calendar API v3, the client compiled in from
  `SOTYWARE_GOOGLE_CLIENT_*`; `mod.rs`: `Calendar` managed state, the
  sign-in on a port of 127.0.0.1, seven commands), the link in the OS
  credential store (entry `google-calendar`) and as the setting source
  `account::settings::CalendarLink` (from 2027-01-10), the built-in
  feature `calendar` (on by default); page side `src/calendar.ts` and
  `src/CalendarCard.svelte` on the Overview.
- **Guild Wars 2 backups** (ADR-065, [backup.md](docs/architecture/backup.md#backups-of-folders-on-this-computer-guild-wars-2)):
  a backup job's folder source (`backup::model::FolderSource`, `Preset`;
  `engine::Source::Folders`: folders walked, files copied while hashed,
  keys `<folder>/<path>`, manifests with `source.provider`
  `local-folders`), `src-tauri/src/gw2/` (`model.rs` pure rules: which
  files are kept, the registry's install path; `mod.rs`: the game's
  folders, two commands; `watch.rs`: a backup 30 s after `Gw2-64.exe`
  ends, Windows only, while `backup-scheduler` runs: the window in front
  through a third automation `Backend`, `native::wait_for_exit`); such a
  job is never synced through the sotyware account; page side
  `src/backup.ts`, `src/Gw2BackupForm.svelte` in `src/Backup.svelte`.
- **Volume mixer** (ADR-066): `src-tauri/src/mixer/` (`model.rs` pure
  rules: channel ids, levels 0–100, one channel per program;
  `wasapi.rs`: Core Audio on Windows; `pulse.rs`: `pactl` with PulseAudio
  or PipeWire on Linux; `pipewire.rs`: `pw-dump` and `wpctl` where `pactl`
  is missing, ADR-068; `mod.rs`: `VolumeMixer` managed state, the
  `AudioBackend` trait, three commands), the built-in feature
  `volume-mixer` (on by default on Windows and Linux, fails to start on
  macOS); nothing runs in the background or is stored; page
  `src/VolumeMixer.svelte` (sliders that follow the mouse wheel) with
  `src/volumeMixer.ts`.
- **Network** (ADR-076, [features.md](docs/architecture/features.md#network)):
  `src-tauri/src/network/` (`model.rs` pure rules: counters to traffic per
  hour, which interfaces count, parsing; `system.rs`: the `System` trait,
  `netdev`, `/proc` on Linux, IP Helper on Windows; `cloudflare.rs`: public
  addresses and speed test, only on the user's click; `route.rs`: the
  route to the internet, pings with a rising TTL through the `Prober`
  trait, `IcmpSendEcho` on Windows and an ICMP datagram socket on Linux,
  only on the user's click, ADR-077; `location.rs`: DB-IP's city database,
  downloaded on the user's click and read only here, ADR-078; `mod.rs`: `Network`
  managed state, `NetworkStore`, one timer a minute for the history, fifteen
  commands), `src-tauri/src/storage/network.rs` (`network.sqlite3`), the
  built-in feature `network` (on by default); nothing syncs, its switch
  neither (`features::LOCAL_ONLY`); page `src/Network.svelte` with
  `src/network.ts`, `src/networkMap.ts` (the map's rules),
  `src/worldMap.ts` (places and geometry of the world map; its background
  `src/assets/world-map.json` from `scripts/build-world-map.mjs`) and
  `src/Network*.svelte`.
- **Performance** (ADR-083, [features.md](docs/architecture/features.md#performance)):
  `src-tauri/src/performance/` (`system.rs`: the counters of sotyware's own
  processes and the computer; `mod.rs`: `Performance` managed state, the
  last time in the background, one command; no timer, nothing stored),
  `src-tauri/src/dashboard_rest.rs` (`follow`: a hidden or minimized
  dashboard's webview rests; called after everything that hides or shows
  it); page `src/Performance.svelte` with `src/performance.ts` and
  `src/LiveChart.svelte` (shared with the Network page).
- **Software drawing** (ADR-085, Linux only): `src-tauri/src/software_drawing.rs`,
  `choose`, the first statement of `run()`: WebKitGTK draws without the
  graphics card, for its memory (`WEBKIT_DISABLE_DMABUF_RENDERER`).
- **macOS menu bar** (ADR-037): `src-tauri/src/app_menu.rs` (Quit ⌘Q
  through `AppControl::quit`, Edit for the webview's clipboard keys,
  Window); `RunEvent::Reopen` (Dock click) shows the dashboard; credentials
  in the login keychain (`cloud/keyring.rs`).
- **Frontend** ([frontend.md](docs/architecture/frontend.md), ADR-035):
  the shell `src/App.svelte` (sidebar `src/Sidebar.svelte`, pages
  `src/Overview.svelte`, `src/Settings.svelte`, update notification on
  `src/updatesModel.svelte.ts`; navigation types in `src/navigation.ts`),
  the sidebar's search (`src/Search.svelte`, `src/search.ts`: a new page
  or setting gets a line in `PLACES`), the design system (`src/styles/tokens.css`, `src/styles/base.css`,
  `src/Icon.svelte`, theme in `src/theme.ts`), with `src/Features.svelte` and `src/CloudStorage.svelte`
  (+ `src/CloudAccountForm.svelte`, `src/CloudBrowser.svelte`,
  `src/CloudUpload.svelte`, `src/CloudOperation.svelte`,
  `src/CloudFolderPicker.svelte`, `src/CloudProperties.svelte`,
  `src/CloudBulkDownload.svelte`, `src/CloudDeleted.svelte`,
  `src/CloudRecovery.svelte`, `src/Modal.svelte`, `src/Backup.svelte`,
  `src/Gw2BackupForm.svelte`, `src/Account.svelte`, `src/Updates.svelte`, `src/Autoclicker.svelte` and
  its tabs, `src/VolumeMixer.svelte`, `src/Network.svelte`, `src/Performance.svelte`, `src/Backpack.svelte`;
  pure list logic in `src/fileList.ts`). Its only access to Rust is the
  191 custom commands listed in
  [overview.md](docs/architecture/overview.md#components-and-boundaries)
  (one `allow-<command>` permission each in
  `src-tauri/capabilities/default.json`; the overlay's window gets its
  commands, `core:window:allow-start-dragging` and
  `core:window:allow-start-resize-dragging` through the capability
  `notes-overlay` in `src-tauri/capabilities/overlay.json`; typed wrappers
  in `src/features.ts`, `src/cloud.ts`, `src/cloudFiles.ts`,
  `src/cloudRecovery.ts`, `src/cloudUsage.ts`, `src/backup.ts`,
  `src/account.ts`, `src/updates.ts`, `src/folderSync.ts`,
  `src/githubPage.ts`, `src/diskUsage.ts`, `src/automation.ts`, `src/notesOverlay.ts`,
  `src/coins.ts`, `src/backpack.ts`, `src/calendar.ts`, `src/network.ts`, `src/performance.ts` and `src/volumeMixer.ts`) and
  the window calls granted at runtime (tray mode: `hide()`, `setTheme()`,
  `isDecorated()`; Windows: the title bar's controls, capability
  `window-controls`, ADR-040). No other custom command, no custom events
  (progress and notices use per-call Tauri channels), no `dialog:`, `fs:`
  or `updater:` permission. Only the folder sync commands return a local
  path (the folder the user chose), and the Guild Wars 2 backup's
  (`find_gw2_folders`, `save_gw2_backup_job`, and `list_backups` for such a
  job): the game's folders it reads (ADR-065). CSP: `img-src 'self' data:` for
  previews (ADR-026).

- **Account service (`server/`, ADR-032):** a separate Rust crate (not
  part of the desktop build; own lock file; CI job `server`): axum + SQLite
  (`db.rs` append-only migrations, WAL, `secure_delete`), `security.rs`
  (Argon2id, random tokens and codes stored as SHA-256, rate limits,
  lockout), `api.rs` (`/v1`: registration with verification codes, sign-in,
  refresh rotation with reuse detection, sign-out, account, password change
  and reset, deletion, recovery wrap, device wraps with a key proof, vault
  with optimistic concurrency, sync items (ADR-056), devices, enrollment
  by approval, audit events, `/healthz`), `main.rs` (`serve`, `backup`, `restore`, `send-test-mail`, `outbox`),
  `mail.rs` (ADR-044: the outbox delivered through an SMTP relay set by
  `SOTYWARE_SMTP_*`, retried, never logging an address; without a relay
  mails stay in the outbox), `db::purge` run hourly by `run_purge`
  (ADR-048: sessions, codes, never-verified accounts after 7 days, audit
  events after 365 days or 31 days after deletion). Deployed 2026-11-17 (ADR-045) at
  `https://accounts.sotyware.com`: one Google Cloud free-tier e2-micro VM
  in `us-east1`, Caddy with Let's Encrypt in front, Brevo as the relay;
  `server/ops/sotyware-backup` (ADR-047): hourly age-encrypted copies to a
  Backblaze B2 bucket with Object Lock, running on the VM since
  2026-11-17; each release installs the service first through
  `release.yml`'s `server` job and `server/ops/sotyware-deploy` (ADR-061);
  `server/nas/` (ADR-080): the same service as a container for a NAS
  (`tls.rs` own certificate, `release.rs` and `supervise.rs` updates sent by
  the app, verified with the release key, rolled back if they fail);
  `.github/workflows/uptime.yml` checks it from outside every 15 minutes
  with `server/ops/sotyware-uptime` (ADR-070)
  ([server.md](docs/development/server.md),
  [server-setup.md](docs/development/server-setup.md)).

**Not implemented (planned or only discussed):** everything in
[docs/status/roadmap.md](docs/status/roadmap.md). In particular there is no
persistence other than the feature enabled/disabled choices, the cloud
storage accounts and their favorites and recent items, the operation
journal, the backup jobs, the account state, the update state, the window
placement, the storage usage measurements, the folder syncs with their
synced state, the autoclicker's settings, profiles and macros and the
notes overlay's notes, settings and state, the Coins and the Backpack's
arrangement and the Network page's history and location data (the volume
mixer stores nothing), no
settings, autostart,
third-party plugin system, feature-management UI, a second account service instance or failover, off-site backups of an account service on a NAS, XEmbed
tray fallback, overwriting uploads (other than folder sync replacing the
version it synced), parallel uploads, ZIP downloads,
multipart copies above 5 GiB, permanent deletion of versions, a trash of
sotyware's own in the bucket, content search, transfer queue UI or download history,
online-only (on-demand) files, selective folder sync, sync bandwidth limits or
exclusion patterns,
credential
import or any credential fallback outside the OS store, restic
integration, encrypted backups, backup notifications, billing data from a
provider (no API offers it; costs are estimates), management of Backblaze's
console snapshots (no API), Windows 11 Snap Layouts on the page's maximize
button, custom event, background (periodic) sync of the sotyware account, an
input backend for macOS or Wayland, typing text as text, scheduled or
conditional automation (screen content, variables), relative mouse movement
for games, spending Coins or anything to buy with them, Backpack items
other than Coins, deleting items from the Backpack or syncing its
arrangement, calendars other
than Google Calendar, a calendar view other than one day on the
Overview, inviting guests, reminders or recurrence rules edited in
sotyware, several overlay windows, images or timers in notes, see-through
windows or shortcuts for the overlay on macOS, following the program in
front on Wayland or macOS, programs recognised by anything but the
window in front (processes running, launch commands), backups of
folders other than Guild Wars 2's, a backup when the game closes on Linux
or macOS, restoring a Guild Wars 2 backup into the game's folders in
place, traffic per program, Wi-Fi names or signal, a list of connections or a
traced route on macOS, the other devices on the local network, street-level or exact places on the
world map, a volume mixer on macOS, for an output device other than the
default one or that follows changes made elsewhere while it is open, or custom command besides the 191 listed above. Never describe these as existing.

## Coding conventions

Follow what the code already does. When in doubt, read `lib.rs` and `tray.rs`.

### Rust

- Default `rustfmt`; `cargo clippy --all-targets -- -D warnings` must pass.
- Module docs with `//!`, public items with `///`. Comments explain *why*
  (platform quirks, ordering constraints), not *what*.
- Identifiers that must match elsewhere (window label, menu ids, tray id) are
  `const`s, never repeated string literals. `DASHBOARD_LABEL` must match the label
  in `tauri.conf.json`.
- Keep testable logic in plain functions/types (like `TrayAction::from_menu_id`)
  and unit-test them in a `#[cfg(test)] mod tests` in the same file.
- Keep lifecycle policy in `lib.rs`; other modules call `show_dashboard()` or
  `AppHandle::exit` instead of re-implementing it.
- Register handlers once, on the builder or in `setup`. No polling loops or timers.

### Error handling

- Fallible setup code returns `tauri::Result` and uses `?`.
- A failing window operation that leaves the app usable is logged and the flow
  continues (`if let Err(e) = window.show() { eprintln!(...) }`).
- A failure that would leave the app unreachable is fatal: log it and
  `app.handle().exit(1)` (as for an unexpected tray error). Downgrade to a
  reduced mode only for errors you can identify by type as an expected
  environment condition (as `tray::unavailable_reason()` does); never by
  catching every error or matching message text.
- `expect` only where the app cannot start at all (`Builder::build`). No `unwrap`
  in runtime paths.
- Frontend: catch errors from Tauri API calls and show them in the UI (see
  `hideDashboard` in `App.svelte`).

### Logging

- `eprintln!` with the prefix `sotyware: ` and a lowercase message, e.g.
  `eprintln!("sotyware: failed to show dashboard: {e}")`.
- There is no logging crate or `tracing` subscriber. Adding one is an
  architectural decision (record it in
  [decisions.md](docs/architecture/decisions.md)).

### TypeScript

- Strict settings in `tsconfig.json` (`strict`, `noUncheckedIndexedAccess`,
  `exactOptionalPropertyTypes`, no unused locals/parameters). Do not relax them.
- Explicit return types on functions (`async function hideDashboard(): Promise<void>`).
- Fail loudly on broken invariants (`main.ts` throws if `#app` is missing).
- `npm run check` must report 0 errors and 0 warnings.
- Frontend tests live next to the code as `src/**/*.test.ts` (Vitest, happy-dom)
  and mock Tauri with `@tauri-apps/api/mocks`, never by stubbing `App.svelte`.

### Svelte

- Svelte 5 runes (`$state`, …) and event attributes (`onclick={…}`), not Svelte 4
  syntax (`on:click`, `export let`, stores for local state).
- `<script lang="ts">`; component-scoped `<style>`; `:global(...)` only for
  document-level styles.
- Support dark mode via `prefers-color-scheme`. Use semantic HTML (`type="button"`,
  `role="alert"` for errors).

### Dependencies

- Add a dependency only when the platform or existing code cannot reasonably do
  the job. Prefer official Tauri plugins over custom platform code. Record new
  runtime dependencies in [decisions.md](docs/architecture/decisions.md).
- Desktop-only Rust crates go in the
  `[target.'cfg(any(target_os = "macos", windows, target_os = "linux"))'.dependencies]`
  section and their use behind `#[cfg(desktop)]`.
- A new Tauri plugin or frontend API call needs the narrowest capability
  permission in `src-tauri/capabilities/default.json`. A new custom command must
  also be declared in the app manifest in `src-tauri/build.rs`.
- Commit `package-lock.json` and `Cargo.lock` changes together with the manifest
  change. Install with `npm ci` unless you are changing dependencies.
- Keep versions in `package.json`, `src-tauri/Cargo.toml` and
  `src-tauri/tauri.conf.json` identical.

### Naming

- Rust: `snake_case` functions/modules, `CamelCase` types, `SCREAMING_SNAKE_CASE`
  consts. TypeScript: `camelCase`; Svelte components `PascalCase.svelte`.
- Tauri ids and labels: lowercase kebab-case (`open-dashboard`, `sotyware-tray`),
  window labels lowercase (`main`).
- UI labels: Title Case for menu items ("Open Dashboard"), sentence case for
  buttons ("Hide dashboard").

### Testing

See [docs/development/testing.md](docs/development/testing.md). Pure logic gets
unit tests; runtime behaviour changes need the desktop test and the manual
checklist updated.

### Cross-platform code

See [docs/development/cross-platform.md](docs/development/cross-platform.md).
Windows and Linux behaviour must both be considered for every change. State in the
commit message on which platforms a change was actually run.

## Agent behaviour

Every coding agent must:

1. Inspect the relevant code before modifying it. Read the code, not only the docs.
2. Understand existing abstractions (`show_dashboard()`, `AppControl`,
   `TrayAction`, `Feature`/`FeatureRegistry`, `FeaturePreferences`/
   `PreferenceStore`, `Accounts`/`S3Store`/`ProviderProfile`/`CredentialStore`,
   `CloudAccounts`, `cloud::browser`, `CloudDownloads`/`TransferControl`,
   `CloudUploads`, `CloudOperations`, `BulkDownloads`, `CloudPlaces`,
   `CloudDrops`, `Journal`/`JournalLink` (operation journal), `Backups` and
   the backup `model`/`engine`, `AccountService`, `account::crypto`,
   `FolderSyncs`, `folder_sync::model`/`engine`/`scan` and
   `Destination`/`UploadOptions` (folder sync), `Automation`, the
   `Backend` trait and `Output`, the automation `model`, `keys` and engines
   (`clicker`, `recorder`, `player`) and `Clock`/`Control` (autoclicker),
   `NotesOverlay`, `OverlayHost`, `NotesStore`, the overlay `model`
   (`Program`, `NoteSet`, `SetKey`) and `placement`, `FrontWindow`/
   `FrontEvent` with `Backend::watch_front`/`track_window`, and
   `automation::claims` (notes overlay), `Coins`/`CoinStore`/`CoinsModel`
   and `CoinSprite`/`coinSprite` (Coins), `Backpack`/`BackpackStore` with `arrange`/`apply_move`
   (Backpack), `Calendar`/`Link`/`GoogleConfig` and the calendar `model`
   (calendar), `FolderSource`/`Preset`/`engine::Source` and the `gw2`
   `model` and `watch` (Guild Wars 2 backups), `VolumeMixer`/
   `AudioBackend` and the mixer `model` (volume mixer), `Network`/`System`/
   `NetworkStore` with `Recorder` and the network `model`, `route::Prober`,
   `Locations`, `networkMap` and `worldMap` (Network page),
   `Performance`/`dashboard_rest::follow` (Performance page, resting),
   `Updates`/`release_resources` (updates), `WindowStates`/`window_state`
   and `title_bar` (placement and Windows chrome), `StorageUsage`/`usage`
   and `pricing` (usage and estimates), the frontend shell and design
   system (`App.svelte`, `TitleBar.svelte`, `tokens.css`/`base.css` and their
   vocabulary, `UpdatesModel`, `AutoSync`, `Icon.svelte`), `app_menu` (macOS),
   `account::vault`, `SecretStore`, provider
   `Capabilities`/`Support`, `test_server::Versioned`, `CredentialNamespace`, the test
   profile helpers (`test_profile.rs`, `tests/desktop/test_profile.py`,
   `TestProfile.psm1`), the capability file) before
   introducing new ones. New built-in functionality is a feature in
   `src-tauri/src/features/`, not new code in `lib.rs`.
3. Avoid unnecessary dependencies.
4. Avoid speculative abstractions and premature architecture. Build what the task
   needs, nothing for hypothetical features.
5. Preserve cross-platform behaviour.
6. Never weaken, skip or delete tests or checks to make a change pass.
   Desktop tests run only a test-profile build in a fresh test profile
   (ADR-027); never move, copy or delete the app's own databases or
   credentials, and never compute the app's data paths in a driver.
7. Update documentation in the same change when behaviour or architectural
   decisions change (see [Documentation rules](#documentation-rules)).
8. Run the relevant checks before committing
   ([commands](docs/development/workflow.md#checks-run-before-every-commit-that-touches-code)).
9. Commit every logically complete step.
10. Never push without explicit approval.
11. Never overwrite, discard or commit unrelated user changes. Run `git status`
    and `git diff` before starting and before committing.
12. Report what was actually tested, on which environment, versus what remains
    unverified.

## Git workflow

- [Conventional Commits](https://www.conventionalcommits.org/): `feat:`, `fix:`,
  `docs:`, `test:`, `build:`, `refactor:`, `chore:`. Subject in the imperative,
  lowercase after the type. The body explains why and what was verified.
- One logical change per commit; validate it before committing.
- Never amend, reset, rebase, force-push or otherwise rewrite existing commits
  without explicit authorization.
- Never push to a remote without explicit approval.
- Stage files explicitly; never commit build output (`dist/`, `src-tauri/target/`,
  `src-tauri/gen/`) or `node_modules/`.

## Documentation rules

- **The repository is the only source of truth.** No Notion or other external
  documentation dependency
  ([ADR-008](docs/architecture/decisions.md#adr-008-the-repository-is-the-only-source-of-truth-for-documentation)).
- **One home per fact.** Write details once and link to them. Where things belong:

  | Change | Update |
  | --- | --- |
  | Behaviour, lifecycle, tray, single instance | `docs/architecture/` (and `docs/CONTEXT.md` if the summary changes) |
  | Significant design decision | new entry in `docs/architecture/decisions.md`, with rationale |
  | Files moved, added or renamed | `docs/architecture/repository-map.md` |
  | Commands, setup, tooling | `docs/development/` |
  | Something implemented or validated | `docs/status/status.md` |
  | Limitation found or fixed | `docs/status/limitations.md` |
  | Plan or next step | `docs/status/roadmap.md` |
  | Dependency versions | the stack table above |
  | Agent rules | this file only |

- **`docs/CONTEXT.md` stays a short summary** (one line and a link per
  subject, under about 20k characters): it is loaded into every agent
  session. Test results, run ids and dated history go in
  `docs/status/status.md`, never there.
- **Planned is not implemented.** Roadmap items stay in `roadmap.md` until they
  are done. Validation is recorded only for environments where it actually ran,
  with the date.
- **Remove outdated documentation only after checking** that anything still true
  is preserved elsewhere.
- Check that relative links resolve after editing docs.
