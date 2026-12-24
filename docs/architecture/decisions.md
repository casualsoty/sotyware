# Architectural decisions

A short record of significant decisions and why they were made. Add an entry
whenever you make a decision a future contributor might otherwise undo by
accident: a new dependency, a new permission, a new process or IPC boundary, a
lifecycle rule. Never rewrite an accepted entry; supersede it with a new one and
mark the old one `Superseded by ADR-NNN`.

Format: **Context** (the problem), **Decision**, **Consequences** (including
costs).

Entries ADR-001 to ADR-007 were reconstructed from the README and the code
comments written with the first implementation. ADR-008 was added with this
documentation structure.

---

## ADR-001: Plain Vite + Svelte 5, not SvelteKit

Status: Accepted

- **Context:** The frontend is a single dashboard page loaded from local files by
  the Tauri webview.
- **Decision:** Use plain Vite with `@sveltejs/vite-plugin-svelte` and strict
  TypeScript. No SvelteKit.
- **Consequences:** No router, SSR or adapter configuration. If several views are
  ever needed, routing must be added deliberately (and recorded here).

## ADR-002: The dashboard window is hidden, never destroyed

Status: Accepted. Applies to tray mode; in dashboard-only mode close ends the
process instead ([ADR-012](#adr-012-the-tray-is-optional-tray-mode-and-dashboard-only-mode)).

- **Context:** sotyware runs in the background. Recreating the window on every
  open risks duplicate windows and loses frontend state.
- **Decision:** One window, label `main`, declared in `tauri.conf.json`. Close is
  intercepted (`prevent_close`) and turned into hide. All "open" paths call
  `show_dashboard()`, which only looks up the existing window.
- **Consequences:** The webview stays in memory while hidden. Any future code that
  opens the dashboard must go through `show_dashboard()`.

## ADR-003: Only an explicit exit code ends the process

Status: Accepted

- **Context:** Tauri requests an exit (`ExitRequested { code: None }`) when no
  windows remain, which a hidden-window background app must ignore.
- **Decision:** `prevent_exit()` for `code: None`; allow requests with
  `Some(code)`, which only `AppHandle::exit` produces. The tray "Quit" item calls
  `exit(0)`.
- **Consequences:** The tray is the only user-facing way to quit. Anything new
  that must end the process has to call `exit(code)` explicitly.

## ADR-004: Failure to create the tray is fatal

Status: Superseded by [ADR-012](#adr-012-the-tray-is-optional-tray-mode-and-dashboard-only-mode).
The tray is now optional: a Linux environment without a reachable tray host
starts in dashboard-only mode. Every other tray failure is still fatal (exit 1),
as decided here.

- **Context:** Without a tray, a hidden dashboard can never be restored and the
  process could only be killed.
- **Decision:** If `tray::create()` returns an error in `setup`, print it and
  `exit(1)`.
- **Consequences:** Environments without tray support fail loudly at startup. A
  tray that is created but has no host to display it is **not** detected (see
  [limitations](../status/limitations.md#linux-tray)).

## ADR-005: Use the official single-instance plugin

Status: Accepted

- **Context:** A second launch must not create a second process, tray icon or
  window.
- **Decision:** Use `tauri-plugin-single-instance` (v2), registered as the first
  plugin, desktop targets only. Its callback calls `show_dashboard()`. A
  hand-written lock file or socket was rejected.
- **Consequences:** The plugin already handles per-platform IPC (D-Bus on Linux,
  named mutex + `WM_COPYDATA` on Windows), stale locks after a crash (the OS
  releases D-Bus names and mutexes when a process dies), argument forwarding and
  the Windows foreground-permission rule. It needs no frontend permission. Costs:
  it depends on a D-Bus session bus on Linux and silently disables itself without
  one; Snap/Flatpak packaging would need extra D-Bus permissions. Details:
  [single-instance.md](single-instance.md).

## ADR-006: Minimal frontend capability

Status: Superseded by [ADR-013](#adr-013-the-frontend-reads-the-mode-through-one-command-hiding-is-granted-only-in-tray-mode).

- **Context:** Tauri capabilities decide what the webview may call.
- **Decision:** The `default` capability grants window `main` only
  `core:window:allow-hide`, not even `core:default`. CSP is
  `default-src 'self'` plus inline styles for Svelte.
- **Consequences:** Every new frontend → Rust call needs an explicit permission
  added to `src-tauri/capabilities/default.json`. Grant the narrowest one.

## ADR-007: Library crate named `sotyware_lib`

Status: Accepted

- **Context:** Tauri builds the app as a library plus a thin binary. With equal
  names, output files collide on Windows (rust-lang/cargo#8519).
- **Decision:** `[lib] name = "sotyware_lib"`; `main.rs` calls
  `sotyware_lib::run()`.
- **Consequences:** Rust paths use `sotyware_lib`; the product, binary and package
  are still `sotyware`.

## ADR-008: The repository is the only source of truth for documentation

Status: Accepted

- **Context:** Coding agents and new contributors start without previous
  conversation history and cannot see external tools.
- **Decision:** All project documentation lives in this repository: `AGENTS.md`
  for agent rules, `docs/` for architecture, development and status. No Notion or
  other external documentation dependency. `CLAUDE.md` only imports `AGENTS.md`
  and `docs/CONTEXT.md`.
- **Consequences:** Documentation must be updated in the same change as the
  behaviour it describes. Rules: [AGENTS.md](../../AGENTS.md#documentation-rules).

## ADR-009: Lifecycle decisions are plain functions behind small traits

Status: Accepted

- **Context:** The lifecycle rules (close → hide, implicit exit blocked, tray
  failure → exit 1, second launch → show dashboard, tray dispatch) lived inside
  Tauri closures and could only be checked with a display, a tray host and the
  release binary. Tauri's `test` feature (`MockRuntime`) does not help: its window
  `show`/`hide` are no-ops that record nothing, `exit` is `unimplemented!()`, and
  tray creation waits for an event loop that never runs during `setup`.
- **Decision:** Each decision is a plain function in `lib.rs` (`close_action`,
  `exit_allowed`, `tray_failure_exit_code`, `on_second_launch`, `reveal`) or a
  method on `TrayAction` in `tray.rs`. Where a decision triggers an operation, it
  calls one of two small traits: `AppControl` (`show_dashboard`, `quit`,
  implemented by `AppHandle`) and `DashboardWindow` (`unminimize`, `show`,
  `set_focus`, implemented by `WebviewWindow`). Unit tests pass recording doubles.
  `serde_json` (already in the tree through `tauri`) is a dev-dependency so a test
  can check `tauri.conf.json` and the capability against `DASHBOARD_LABEL`.
- **Consequences:** `cargo test` covers the decisions without a graphical session.
  It does not cover the wiring to the real runtime (that the handlers are
  registered and Tauri delivers the events); the desktop tests still do. New
  lifecycle rules should follow the same pattern; do not add traits for code that
  has no decision to test.

## ADR-010: Frontend tests with Vitest and happy-dom

Status: Accepted

- **Context:** The "Hide dashboard" button and its error message had no test
  outside the Windows desktop test, which needs a real desktop.
- **Decision:** Dev-dependencies `vitest` (4.x) and `happy-dom` (21.x). Vitest
  reuses `vite.config.ts` and the Svelte plugin, so there is no second build
  setup. Tauri is mocked with `@tauri-apps/api/mocks`, which ships with the
  existing runtime dependency. Versions were chosen to keep the declared Node
  range (`^20.19 || ^22.12 || >=24`): Vitest 5 drops Node 20, and jsdom 30+ needs
  Node ≥ 24.15 (the Windows 11 machine has 24.14.1). No Testing Library: Svelte's
  own `mount`/`flushSync` and DOM queries are enough for one component.
- **Consequences:** Neither package is shipped (`vite build` output is
  unchanged). Tests check what the frontend asks Tauri to do, not what the OS
  does.

## ADR-011: Linux tray uses tray-icon's ksni backend, not libayatana-appindicator

Status: Accepted

- **Context:** With libayatana-appindicator, about 1 launch in 140 to 420
  registered no tray item. The cause is a race inside that library (details in
  [limitations.md](../status/limitations.md#historical-libayatana-appindicator-registration-race)).
  No released version fixes it. Tauri 2.12.5 enables `tray-icon` 0.25's
  `libappindicator` feature and offers no option to change it. `tray-icon`
  0.25.1 also ships a pure-Rust StatusNotifierItem backend behind its `ksni`
  feature, and its `platform_impl/mod.rs` selects `ksni` whenever that feature
  is on, even with `libappindicator` also enabled.
- **Decision:** `src-tauri/Cargo.toml` declares
  `tray-icon = { version = "0.25", default-features = false, features = ["ksni"] }`
  under `[target.'cfg(target_os = "linux")'.dependencies]`. sotyware's code does
  not use the crate. The declaration only adds the feature. Cargo unifies it
  with Tauri's dependency into one `tray-icon` 0.25.1 that has both features, so
  the Linux tray runs on `ksni` 0.3.7 over `zbus` (already in the tree through
  the single-instance plugin). No Tauri upgrade, patch or second `tray-icon`.
  Rejected: delaying startup, opening the session bus early, or retrying
  registration. These narrow the race but do not remove it.
- **Consequences:**
  - New Linux-only crates: `ksni` 0.3.7, `arc-swap`, `crossbeam-queue`,
    `pastey`, `task-local`. The Windows and macOS graphs are unchanged. The
    release binary grew by about 0.5 MB (4.43 to 4.98 MB).
  - libayatana-appindicator is never loaded: the `libappindicator` crate
    still compiles, but only its unused code references the library, and it
    loaded it at runtime with `dlopen`, never at link time.
  - `ksni` registers with the StatusNotifierWatcher before `tray::create()`
    returns. Under ADR-004, no watcher (or no session bus) now means exit 1 at
    startup. There is no XEmbed fallback any more.
  - The icon is sent over D-Bus as a pixmap and is not written to
    `$XDG_RUNTIME_DIR`.
  - The tray host's left click (`Activate`) reaches sotyware as a left-click
    event and opens the dashboard, as on Windows.
  - If Tauri ever pins a `tray-icon` other than 0.25, this declaration stops
    unifying with it. Revisit it with any Tauri upgrade, and drop it once Tauri
    lets apps choose the backend.

## ADR-012: The tray is optional: tray mode and dashboard-only mode

Status: Accepted. Supersedes ADR-004.

- **Context:** Since ADR-011 the Linux tray registers with the
  StatusNotifierWatcher before `tray::create()` returns. Vanilla GNOME has no
  watcher unless the AppIndicator extension is installed, so under ADR-004
  sotyware exited 1 there, with the message on stderr only. Running without a
  tray is safe only if the dashboard can never be hidden. Otherwise the process
  becomes unreachable.
- **Decision:** `setup` tries to create the tray once and picks an
  `OperatingMode`, stored as Tauri state for the life of the process:
  - **Tray mode** (tray created): unchanged behaviour. Close hides, the Hide
    button hides, tray "Open Dashboard" restores, tray "Quit" calls `exit(0)`.
  - **Dashboard-only mode** (no tray host reachable): the dashboard starts
    visible as always, closing it calls `exit(0)`, the frontend is never granted
    the hide permission ([ADR-013](#adr-013-the-frontend-reads-the-mode-through-one-command-hiding-is-granted-only-in-tray-mode))
    and shows a note instead of the Hide button. No tray object exists, so no
    tray handler can run.
  - **Fatal** (any other tray error): exit 1, as under ADR-004.

  `tray::unavailable_reason()` decides which errors mean "no tray host". It
  matches the typed errors `tray-icon` 0.25.1's `ksni` backend (`ksni` 0.3.7,
  `zbus` 5.19) returns, never message text:

  | Error | Meaning | Mode |
  | --- | --- | --- |
  | `ksni::Error::Dbus(zbus::Error::Connection(io, _))` with `io.kind()` `NotFound` or `ConnectionRefused` | no session bus: socket missing or nobody listening. zbus produces `Connection` only in the connect step | dashboard-only |
  | `ksni::Error::Watcher(ServiceUnknown \| NameHasNoOwner)` from `RegisterStatusNotifierItem` | nobody owns `org.kde.StatusNotifierWatcher` (dbus-daemon / dbus-broker wording), also when the watcher left just before the call | dashboard-only |
  | `ksni::Error::WontShow` | the watcher reports no StatusNotifierHost | dashboard-only |
  | every other `ksni`, `zbus`, `tray-icon` or Tauri error: unparsable bus address, `PermissionDenied`, handshake failure, a watcher replying with another error (`AccessDenied`, `Failed`, `UnknownMethod`), `NoReply` (watcher left during the call, or hung), errors after registration, menu or thread errors | a defect or a broken environment | fatal, exit 1 |

  Off Linux, `unavailable_reason()` always returns `None`, so Windows keeps
  ADR-004's behaviour. `ksni` and `zbus` are declared as Linux-only
  dependencies only to name these types. Both were already in the tree through
  `tray-icon`, and `Cargo.lock` gained no crate. Rejected: retrying or waiting
  for a watcher (no delays, polling or retries, as in ADR-011),
  `ksni`'s `assume_sni_available` (it is not reachable through `tray-icon`, and it
  would hide the missing tray), an XEmbed fallback, and matching error strings.
- **Consequences:**
  - sotyware starts on desktops without a tray host (vanilla GNOME, some window
    managers, XEmbed-only panels) and says so in the dashboard. It does not run
    in the background there: closing the window quits.
  - ADR-003 still holds: the dashboard-only close goes through `exit(0)`.
    "Quit" is no longer the only user-facing exit.
  - A tray host that appears after startup is not used until the next start.
  - A watcher that vanishes *during* the registration call (`NoReply`) is
    treated as fatal: it cannot be told apart from a hung watcher. A watcher
    that accepts the item while no panel shows it is still not detected.
  - Without a session bus the single-instance guard is off (ADR-005), so two
    dashboard-only processes can run side by side there.
  - `tray_failure_exit_code` became `select_mode`; `close_action` takes the mode
    (ADR-009's pattern, new function `frontend_may_hide`).

## ADR-013: The frontend reads the mode through one command; hiding is granted only in tray mode

Status: Accepted. Supersedes ADR-006.

- **Context:** The frontend must know the operating mode (ADR-012) to show the
  right UI, and in dashboard-only mode nothing may hide the window, whether
  through the button or any other `window.hide()` call. The OS and D-Bus
  detection must stay in Rust.
- **Decision:**
  - One custom command, `operating_mode`, returns `"tray"` or
    `"dashboard-only"` from the managed `OperatingMode`. `build.rs` declares it
    in the app manifest (`tauri_build::AppManifest::commands`), so it needs the
    generated permission `allow-operating-mode`. The static capability
    `default` grants window `main` only that permission. The frontend asks once,
    on mount.
  - `core:window:allow-hide` is no longer in the static capability. In tray
    mode only, `setup` adds a runtime capability `tray-mode` (Tauri's
    `dynamic-acl`, on by default) that grants it to window `main`. In
    dashboard-only mode the permission is never granted, so a hide call is
    rejected by Tauri's ACL.
  - The frontend shows the Hide button only for `"tray"`. For
    `"dashboard-only"`, it shows a `role="status"` note. If the command fails or
    returns anything else, it shows the error and no Hide button.
  - Rejected: an event pushed from Rust (needs `core:event` permissions and
    races the page load), injecting a script into the page, and leaving hide in the
    static capability (it would rely only on the UI).
- **Consequences:** The frontend's permissions are still minimal: one app
  command, plus hide in tray mode only. CSP unchanged. The generated file
  `src-tauri/permissions/autogenerated/operating_mode.toml` is rebuilt by every
  build and is ignored by git. A new command must be added to the app manifest
  and given its own permission. The runtime capability is checked by the
  virtual-display test (scenario 12 clicks Hide in the real WebKitGTK webview),
  not yet on Windows.

## ADR-014: Built-in features are Rust modules in a fixed registry

Status: Accepted. Its persistence parts (no stored choices, `enabled_at_startup`
returning the default, no store trait) are superseded by
[ADR-015](#adr-015-feature-preferences-are-stored-in-sqlite-behind-a-narrow-store-trait).

- **Context:** sotyware needs a way to add built-in features (native Rust
  modules) without changing the whole app for each one. Each feature has to be
  identifiable, switchable from the frontend, isolated from the others' failures,
  and cleaned up at exit. Persistence (SQLite) and third-party plugins (maybe
  WASM) are planned but undecided, and must not be designed in now.
- **Decision:**
  - A feature implements the trait `Feature` (`metadata`, `start`, `stop`) and
    is listed once in `features::builtin()`. There is no static registry, no
    `inventory`/linker-section registration and no macro. One explicit list
    keeps the order deterministic and visible.
  - `FeatureRegistry` is built in `run()` and managed as Tauri state. It rejects
    duplicate or non-kebab-case IDs and empty metadata, skipping only the bad
    entry. After that its set of features is fixed: registering needs
    `&mut self`.
  - States are `registered`, `disabled`, `initializing`, `running`, `failed`
    and `stopping`. All transitions come from one pure table (`plan`). A failing
    `start` → `failed` (retry or disable). A failing `stop` → `disabled` with
    the error kept. Invalid transitions are rejected without calling the
    feature.
  - Locks are per feature, not one lock for the registry. A status lock is held
    only to check and claim a transition, and a feature lock is held while
    `start`/`stop` runs. Then a slow or failing feature cannot block or stop
    another, concurrent requests for one feature cannot both run, and the
    transient states are visible.
  - Features start in `setup` after the operating mode is chosen, in both modes,
    and not at all when the tray error is fatal. They stop in reverse order on
    `RunEvent::Exit`. Panics are not caught (`panic = "abort"`).
  - The frontend gets two commands, `list_features` and
    `set_feature_enabled { id, enabled }`, each with its own generated
    permission granted to window `main` in the static capability `default`.
    The capability now holds three permissions (this widens ADR-013's one
    command). `set_feature_enabled` runs on Tauri's blocking thread pool
    (`#[tauri::command(async)]`), so a feature's `start`/`stop` never blocks the
    event loop. There are no events: each switch returns the new state.
  - Startup asks `enabled_at_startup(&metadata)`, which today returns the
    feature's `enabled_by_default`. Persistence will answer there and save after
    a successful switch in the command layer. The registry never sees storage.
  - `serde` (with `derive`, already in the tree through Tauri, same version) is
    now a direct dependency, to derive `Serialize` for `FeatureInfo` and
    `FeatureState`.
  - Rejected: one `Mutex<FeatureRegistry>` (a slow `start` would block every
    other feature and the list, and hide `initializing`); separate
    `enable_feature`/`disable_feature` commands (two permissions for one
    switch, with no finer grant that is useful now); pushing state changes as
    events (needs `core:event` permissions; nothing changes state except the
    page itself and startup); a trait for the preference store (it would have
    no implementation yet).
- **Consequences:** a new feature without its own command touches only its file
  and one line of `builtin()`. A feature that needs a frontend call adds a
  command, a manifest entry and a permission, with an ADR. Without persistence,
  every restart returns each feature to its default. A feature cannot report a
  failure after it is `running`, and pages other than the one that switched it
  do not learn of changes. Both wait for a feature that needs them. Details:
  [features.md](features.md).

## ADR-015: Feature preferences are stored in SQLite behind a narrow store trait

Status: Accepted

- **Context:** a feature the user disabled ran again after every restart,
  because each start used `enabled_by_default` (ADR-014). The choice has to
  survive restarts on Windows and Linux, offline, without making the registry
  depend on storage, without a background service, and without blocking the
  event loop. SQLite was the intended store.
- **Decision:**
  - **Engine:** SQLite through `rusqlite` 0.41 with the `bundled` feature and no
    default features. The bundled SQLite (3.54.1 in `libsqlite3-sys` 0.39.1) is
    compiled into the binary, so every platform gets the same version and no
    system library is needed (Windows has none to rely on). Cost: a C compiler at
    build time (already needed on both platforms by Tauri's toolchain), about
    1.1 MB more in the Linux release binary (6.34 → 7.45 MB), and four new
    crates in the lockfile (`rusqlite`, `libsqlite3-sys`, `fallible-iterator`,
    `fallible-streaming-iterator`; `vcpkg` is listed as an unused build
    dependency).
  - **Layering:** `features::preferences` holds the policy and the two-method
    trait `PreferenceStore { load, save }`; `storage.rs` implements it with
    SQLite. The registry knows neither: startup passes it a closure
    (`FeaturePreferences::enabled_at_startup`), and the only addition to it is a
    read-only `info(id)`. Lifecycle code calls `FeaturePreferences::load`
    (between `build()` and `run()`) and `close` (on exit). This supersedes
    ADR-014's rejection of a store trait, which was rejected only because it had
    no implementation then.
  - **Location:** `preferences.sqlite3` in Tauri's `app_local_data_dir()`:
    `$XDG_DATA_HOME/com.sotyware.desktop` (normally
    `~/.local/share/com.sotyware.desktop`) on Linux,
    `%LOCALAPPDATA%\com.sotyware.desktop` on Windows. Local, not roaming
    (`app_data_dir()` is `%APPDATA%`, which a domain profile may copy between
    machines; sotyware does no sync, and SQLite files should not roam). Tauri
    already creates and needs this folder for the webview's data (`EBWebView` on
    Windows), so storage adds no new folder and no new failure mode for it.
  - **Schema:** one table,
    `feature_preferences(feature_id TEXT PRIMARY KEY NOT NULL, enabled INTEGER
    NOT NULL CHECK (enabled IN (0, 1))) STRICT`. Only explicit user changes are
    stored: no row means `enabled_by_default`, so a later change of a default
    still reaches users who never touched that feature.
  - **Versioning and migration:** the schema version is `PRAGMA user_version`.
    `storage::MIGRATIONS` lists the steps; step `n` goes from version `n` to
    `n + 1` and released steps are never edited. On open, if the version is
    behind, all pending steps and the new version run in one `BEGIN IMMEDIATE`
    transaction (all or nothing, and two processes cannot both migrate). A
    version newer than the binary knows is refused: no downgrade, no write.
  - **Startup:** the database is opened, checked (`PRAGMA quick_check`),
    migrated and read once, after `build()` and before `run()`. That runs on the
    main thread before the event loop, and only in the primary instance (a second
    launch exits inside `build()`). `setup` then starts features from the
    in-memory result.
  - **Saving:** `set_feature_enabled` (already `async`, on Tauri's blocking pool)
    saves after a switch the registry accepted; a rejected switch saves nothing.
    The save is one `INSERT … ON CONFLICT DO UPDATE` (its own transaction). It
    runs under one lock that also reads the feature's current intent from the
    registry, so whichever save runs last stores the state after the last
    change; concurrent switches of one feature cannot leave a stale value. This
    is by construction; a test cannot force the one interleaving that would
    break a naive version. `busy_timeout` is 2 s, for the case of two processes
    when single instance is off.
  - **Failure policy:**
    - No database: created at first launch, empty, so every feature uses its
      default.
    - Unknown feature ID in the database: ignored (logged) and kept, so a feature
      that returns (for example after a downgrade) keeps its choice.
    - A feature that fails to start: its `enabled` is true (ADR-014), so
      "enabled" is saved and the next start retries. The user disables it to
      stop that.
    - The database cannot be opened, is not a database, is damaged, has a newer
      schema, or a migration fails: sotyware never repairs, replaces or deletes
      it. Features use their defaults, `list_features` returns `storageError`,
      the dashboard says so, and every save fails with that reason until a
      restart. Recovery is manual (move the file away); see
      [limitations](../status/limitations.md#feature-preferences).
    - A save fails (disk full, read-only file, quitting): the switch has already
      happened and stays for this session. The stored value stays the old one
      (the statement did not commit), so the next start uses the last saved
      choice or the default. `set_feature_enabled` resolves with `saveError` and
      the dashboard shows it. Undoing the switch was rejected: it calls the
      feature again and can fail too, leaving a third state.
    - Exit: `stop_all` stops features without saving (stopping at exit is not a
      user choice), then `close()` waits for a save in progress and refuses
      later ones. Every finished save is already durable; a process killed
      mid-save leaves a journal that SQLite rolls back on the next open.
  - **Frontend contract:** no new command or permission. `list_features` now
    returns `{ features, storageError }` and `set_feature_enabled` returns
    `{ feature, saveError }`.
  - Rejected: `tauri-plugin-sql` (sqlx and an async runtime for two queries, and
    it is designed to expose SQL to the frontend); `tauri-plugin-store` or a JSON
    file (no transactions or schema versioning, and SQLite was the stated
    direction); linking the system SQLite (not available on Windows, different
    versions across Linux distributions); WAL mode (two extra files, no benefit
    for one writer and a few writes); renaming a corrupt database aside and
    starting fresh (silently drops the user's choices and hides recurring
    corruption; manual recovery keeps the evidence); writing every feature's
    current state at startup or exit (would freeze defaults and turn exit into a
    user choice).
- **Consequences:** choices survive restarts, also in dashboard-only mode. A
  storage problem is visible in the dashboard and in the log, never a silent
  reset. A corrupt database needs the user to move it away. An unusable data
  folder as a whole was already fatal before this change, because Tauri cannot
  create the webview data folder. The `bundled` build needs a C compiler. Adding
  a column or table means appending a migration and a test for it. Details:
  [features.md](features.md#persistence).

## ADR-016: Cloud storage goes through one generic S3 adapter

Status: Accepted (proof of concept; not wired into the app)

- **Context:** sotyware is to store personal files and backups at cloud
  providers, starting with Backblaze B2 or Hetzner Object Storage
  ([evaluation](cloud-providers.md)), with several accounts at once, possibly
  several at the same provider, each with its own credentials, buckets and
  transfers. Nothing may depend on one provider, no secret may be stored in
  plain configuration, and ordinary tests and CI must never contact a provider.
- **Decision:**
  - **One adapter, providers as data.** Both providers speak S3 with SigV4, so
    `cloud::s3::S3Store` (on the official `aws-sdk-s3`) serves every provider;
    `cloud::provider::ProviderProfile` holds the differences as data (endpoint
    rule, addressing style, SDK checksum policy, limits, capabilities). No
    `ObjectStore` trait until a provider without an S3 API is needed: it would
    have one implementation.
  - **Dependencies:** `aws-sdk-s3` 1.102.0 without default features
    (`rt-tokio`, `http-1x`) and `aws-smithy-http-client` 1.1.9 with
    `rustls-ring`. Not the default `aws-lc-rs` backend, which needs CMake/NASM
    on Windows; ring builds with the C compiler already needed. No
    `aws-config` (credentials come from the account, never from `~/.aws`).
    1.102.0 is the newest `aws-sdk-s3` that supports the crate's
    `rust-version = "1.90"` (newer ones need 1.94.1); Cargo's MSRV-aware
    resolver picked it. `tokio` (fs, io-util, sync) and `sha2` 0.10 are now
    direct dependencies; both were already in the tree through Tauri. Cost: 65
    more crates in the normal dependency graph (300 → 365); the release
    binaries grew by 14.8 KB (Linux) and 13 KB (Windows) because nothing calls
    the module yet. Wiring it in will add the SDK's real size; measure then.
  - **Integrity end to end, not by provider features:** SHA-256 of the file in
    `x-amz-meta-sotyware-sha256`, verified on every download before the file is
    moved into place. The SDK's own CRC32 headers are `WhenRequired`, because
    neither provider documents support for them.
  - **Accounts:** `AccountConfig` without secrets, validated by `resolve()`;
    `Accounts` caches one `S3Store` per account, each with its own connection
    pool and transfer semaphore. Credentials are looked up by account id
    through `CredentialSource`; the proof of concept implements only
    environment variables. Account configurations are stored behind
    `AccountStore`, implemented in `storage.rs` with SQLite in a **separate
    file**, `cloud-accounts.sqlite3`, so the unwired module cannot change the
    released preferences schema. It uses the same open/check/migrate code.
  - **Tests:** an S3 server inside the test process (`s3s` 0.12 + `s3s-fs`,
    dev-dependencies only, on 127.0.0.1) runs real HTTP, SigV4 and multipart
    uploads under `cargo test` on both platforms, with no network or account.
    Real providers only in `#[ignore]` tests that need explicit variables.
    `s3s` 0.12 is the newest that supports Rust 1.90; it needs a dev-only pin
    `digest = "=0.11.0-rc.4"` to build.
  - Rejected: `rust-s3`, `object_store`, OpenDAL (not the official SDK, and
    each brings its own abstraction over what is one protocol here);
    provider-specific modules (they would duplicate the same S3 calls); storing
    secrets in SQLite, even obfuscated; adding the accounts table to
    `preferences.sqlite3` now (it would bump the schema for every user with
    nothing using it); a mock HTTP client instead of a real S3 server (it would
    not exercise signing, streaming or multipart).
- **Consequences:** a new S3-compatible provider is a new profile, without
  frontend or core changes. Provider behaviour beyond the documentation (error
  codes, checksum headers, path style on Hetzner) stays unverified until the
  opt-in integration tests run with real accounts. Wiring the module into the
  app needs its own decision (a feature, commands and permissions, keyring
  credentials). Details: [cloud-storage.md](cloud-storage.md). Credentials:
  moved from environment variables to the OS credential store by
  [ADR-017](#adr-017-cloud-account-credentials-live-only-in-the-os-credential-store).

## ADR-017: Cloud account credentials live only in the OS credential store

Status: Accepted (part of the cloud storage proof of concept; not wired into
the app)

- **Context:** ADR-016 left credentials to environment variables, which other
  processes of the same user can read and which a desktop app cannot ask a user
  to set. Accounts need their secrets kept by the operating system, per
  account (also several at one provider), changeable and removable with the
  account, with no plaintext fallback and no secret in SQLite, logs, errors or
  `Debug` output. Linux desktops may have no Secret Service at all (vanilla
  window managers, WSL2, headless sessions).
- **Decision:**
  - **One `CredentialStore` trait** (`cloud/credentials.rs`): `store`
    (insert or replace), `load`, `delete` (missing is not an error), `exists`.
    `Accounts` holds exactly one, so there is no second source to switch to.
    One real implementation, `OsCredentialStore` (`cloud/keyring.rs`); tests
    inject `MemoryCredentialStore`, which can fail each operation.
  - **Dependencies:** `keyring-core` 1.0.1 (the platform-independent API of
    the `keyring` project, rust-version 1.85) with one store crate per OS:
    `windows-native-keyring-store` 1.1.0 (Windows Credential Manager, generic
    credentials; no default features, so no `regex`) and
    `zbus-secret-service-keyring-store` 1.0.1 (Secret Service over D-Bus,
    pure Rust, feature `rt-async-io-crypto-rust`). The Linux store runs on the
    `zbus` 5.19.0 already in the tree for the tray and single instance; its
    `async-io` runtime is the one already enabled, so the zbus feature set is
    unchanged (the `rt-tokio` variant would have switched zbus's runtime for
    the tray too). `secret-service` 5.1.0 is a Linux-only direct dependency
    without features, only to name its error type. Cost: Linux graph 365 → 379
    crates (`keyring-core`, the store, `secret-service`, and the RustCrypto
    `aes`/`cbc`/`hkdf`/`num` crates for the DH session); Windows 288 → 290.
    Release binaries: Linux +1,536 bytes, Windows unchanged (nothing calls the
    module yet).
  - **Names come from the account id only:** service `com.sotyware.desktop`,
    user `cloud-account/<id>`; Windows target
    `com.sotyware.desktop/cloud-account/<id>`, persisted `Local` (this
    machine; the crate default `Enterprise` roams with domain profiles);
    Secret Service attributes `service`/`username`, label
    `sotyware cloud account <id>`, default collection. The account id is
    checked to be kebab-case before any backend call.
  - **One entry per account** holding the key id and the secret
    (`sotyware-s3-credentials-v1\n<key id>\n<secret>`), so rotating a key is
    one replace, never delete-then-write. Values with whitespace or control
    characters, or over 512 bytes per part, are refused before the backend.
  - **Errors by type, not text:** `NotFound`, `Unavailable`, `AccessDenied`,
    `Backend`, `Invalid`. On Linux the `secret-service`/`zbus` error types are
    inspected (`Unavailable`, a missing bus socket, D-Bus `ServiceUnknown`/
    `NameHasNoOwner` → unavailable; `Locked`, `Prompt`, D-Bus `AccessDenied`
    → access denied). On Windows the store crate's error type is private:
    "no logon session" is unavailable, every other Win32 code is a backend
    failure with the code shown. The `keyring-core` variants that carry stored
    bytes (`BadEncoding`, `BadDataFormat`) are never formatted.
  - **Lifecycle order** (`Accounts`, under one lock): add = credentials, then
    configuration, rolling the credentials back if the configuration save
    fails; remove = credentials, then configuration, stopping if the
    credentials cannot be deleted. Remote buckets and objects are never
    touched. Failures that leave something behind have their own error
    variants.
  - **Environment variables are test-only:** `EnvCredentials` is compiled only
    under `cfg(test)`, for the opt-in provider tests. Nothing copies them into
    the OS store.
  - Rejected: the `keyring` 4 facade crate (it picks stores by default
    features and adds macOS/Android crates); `dbus-secret-service-keyring-store`
    (links libdbus, a C library and a build dependency); the
    `linux-keyutils` store (kernel keyring, lost on reboot); an encrypted file
    as a fallback (it would be the plaintext fallback under another name, with
    a key stored next to it); two entries per account (an update could leave a
    new key id with an old secret).
- **Consequences:** without a Secret Service, Linux users cannot save
  accounts: every credential call fails with `Unavailable` and a message that
  says nothing is stored elsewhere. That is the intended behaviour, not a
  bug; a UI must show it. Secret Service calls can block on an unlock prompt,
  so callers must stay off the UI thread. Access denied on Windows is not
  distinguishable from other backend failures. Details:
  [cloud-storage.md](cloud-storage.md#credentials).

## ADR-018: The dashboard manages cloud accounts through six narrow commands

Status: Accepted (2026-11-11). Wires the account part of ADR-016 and
ADR-017 into the app; file browsing, transfers and backups stay unreachable.

- **Context:** the cloud storage backend (accounts, OS credential store, S3
  adapter) existed only as code. Users need to add, edit, check and remove
  storage accounts from the dashboard without the page ever holding a stored
  secret, without logic duplicated in Svelte, and without blocking the UI
  while the Linux Secret Service waits for an unlock prompt. A connection
  check must not call `ListBuckets`: a Backblaze key restricted to one bucket
  is refused it ("not entitled", seen against B2 on 2026-11-11) although it is
  valid.
- **Decision:**
  - **Not a built-in feature.** Account management has no lifecycle and runs
    nothing in the background, so it is not a `Feature` (ADR-014). It is
    `cloud::dashboard`: a `CloudAccounts` value managed as Tauri state
    (`Arc`), loaded in `run()` between `build()` and `run()` like the feature
    preferences, from `cloud-accounts.sqlite3` (kept separate from
    `preferences.sqlite3`, schema unchanged). Loading reads only SQLite; the
    credential store is first touched by a user action. Something that later
    runs in the background (backups, sync) becomes a feature then.
  - **Six commands**, each with its own permission in
    `capabilities/default.json` and the app manifest: `list_cloud_providers`
    (profiles and presets, pure data), `list_cloud_accounts`,
    `add_cloud_account`, `update_cloud_account`, `remove_cloud_account`,
    `check_cloud_account`. No command returns a key id or a secret, and there
    is no command to read one back.
  - **Safe shapes.** `AccountInfo` carries label, provider, region, endpoint,
    bucket, a configuration error and the last check. `CredentialInput` is
    the only type holding a secret: its `Debug` is redacted and it is turned
    into `Credentials` at once. Both inputs refuse unknown fields.
  - **Structured errors.** `CommandError { kind, message }` with kinds
    `invalid-input`, `unknown-account`, `storage`,
    `credential-store-unavailable`, `credential-store-locked`,
    `credential-store`, `partial`, `other`; check results have their own
    `status` (`connected`, `invalid-credentials`, `access-denied`,
    `bucket-unavailable`, `network`, `credential-store-unavailable`,
    `credential-store-locked`, `credentials-missing`,
    `invalid-configuration`, `error`). The page chooses its text by kind or
    status; Rust's message (whose types never format a secret) is the detail.
  - **Rust owns the rules.** Account ids are generated from the label
    (kebab-case, `-2`, `-3`, … for duplicates), so two accounts with the same
    name and provider stay separate; validation, write order and rollback stay
    in `Accounts`. An edit keeps the id, the provider (a provider change is
    refused: the keys belong to it) and settings the form does not show
    (addressing, transfer concurrency); without new credentials it never
    touches the credential store; with them it validates everything first,
    stores the new key in one replace (the old one stays if that fails), then
    saves the configuration, and reports `partial` if only the key changed.
    The dashboard gives each account exactly one bucket.
  - **Threads.** Every command that can reach SQLite or the credential store
    is `async` and runs that work in `tokio::task::spawn_blocking`; Tauri runs
    `async` commands on its tokio workers, which must not block either. The
    connection check loads the credentials on the blocking pool and sends its
    requests on the async runtime.
  - **Connection check:** `S3Store::check_bucket` sends `HeadBucket` on the
    account's bucket. A HEAD response has no body, so a 403 cannot tell a
    wrong secret from a missing permission; only then one `ListObjectsV2`
    with `max-keys=1` on the same bucket is sent, whose error code settles it.
    Never `ListBuckets`, nothing that writes. Results live in memory, per
    account, and are dropped when the account changes (a check that was
    running meanwhile does not record its result).
  - Rejected: one generic `cloud_command` (one permission for everything);
    returning the key id for display (it would need a credential-store read,
    on Linux possibly an unlock prompt, just to list accounts); checking with
    `ListBuckets` or a test upload; ids typed by the user; a modal dialog
    library; keeping check results in SQLite.
- **Consequences:** the frontend's permissions grow from three commands to
  nine (`lib.rs` test). The page can be reloaded or left without losing
  anything stored. While one call waits for the credential store (an unlock
  prompt), the other account calls queue behind the `Accounts` lock: the page
  stays responsive but shows "Loading…" or "Saving…" until the prompt is
  answered. Release binaries now link the S3 adapter (size not measured).
  Details: [cloud-storage.md](cloud-storage.md#dashboard).

## ADR-019: Read-only bucket browsing is one command with cursors kept in Rust

Status: Accepted (2026-11-11). Extends ADR-018 with browsing; uploads,
downloads and every other change to objects stay unreachable.

- **Context:** users want to see what is in each account's bucket. S3 has no
  folders, only keys; a "folder" is a prefix ending in `/`, and keys may
  contain anything (`a//b`, a trailing `/`, spaces, `..`, any Unicode). A
  bucket can hold millions of keys, so listing everything is not an option,
  and keys may be restricted to one bucket (and, at Backblaze, to a file name
  prefix), so `ListBuckets` is not either. Listings are paged with an opaque
  continuation token that is only valid for the same bucket, prefix and
  credentials.
- **Decision:**
  - **One command**, `list_cloud_folder(id, prefix, page)`, with its own
    permission (`allow-list-cloud-folder`). It lists the account's
    *configured* bucket (the page cannot name a bucket), one level
    (`ListObjectsV2`, delimiter `/`) and one page (`LIST_PAGE_SIZE` = 1000,
    S3's maximum, to keep billed requests down) per call. Never
    recursive, never `ListBuckets`, nothing that writes. Implemented in
    `cloud/browser.rs` on `S3Store::list_folder`; credentials and SQLite are
    read on the blocking pool as for the other account commands.
  - **Prefixes are taken, never built.** The root is `""`; every other
    folder prefix is one the provider returned, and the page sends it back
    unchanged; it never joins names. Breadcrumbs come from Rust, one per
    `/`. Keys are never interpreted as paths (`..` is a name). A folder's own
    marker object is hidden; anything outside the prefix is dropped; deeper
    keys from a provider that ignores the delimiter are folded into their
    immediate folder.
  - **Cursors instead of tokens.** The provider's continuation token stays
    in `CloudAccounts`; the page gets an opaque cursor id, valid for the
    same account at the same revision, the same bucket and the same prefix,
    and only until it has been used successfully (at most 256 are kept). A
    cursor that does not fit, was used, or belongs to an account that
    changed or went, and a token the provider refuses (HTTP 400), are
    `outdated-page`: the page refreshes. A provider that returns the token
    it was sent, or claims more without a token, ends the listing.
  - **Structured errors** extend `ErrorKind` with `credentials-missing`,
    `invalid-credentials`, `access-denied`, `bucket-unavailable` (Backblaze
    answers 404 also for a bucket the key may not see, so the text does not
    claim it does not exist), `network`, `timeout`, `invalid-configuration`,
    `provider` (status and code only) and `outdated-page`. The message is
    sotyware's own sentence; the provider's error text is logged, not shown.
  - **No cache.** Every navigation, refresh and "Load more" is one request;
    the page drops answers for anything but the latest navigation (request
    counter) and is recreated per account (`{#key}`), so one account's
    results never show under another. No total count is shown: S3 does not
    give one.
  - Rejected: a recursive or "list everything" call (unbounded time, memory
    and cost); returning the provider's token to the page (it would have to
    be trusted to send it back with the right account and prefix); building
    prefixes in TypeScript (`a//b` and trailing spaces break); a cache of
    pages (stale results, invalidation on every change, little gain at one
    request per folder); a start-folder setting for prefix-restricted keys
    (not needed yet; see limitations).
- **Consequences:** the frontend's permissions grow to ten commands
  (`lib.rs` test). Opening, refreshing and paging cost one `ListObjectsV2`
  each (a billed class C transaction at Backblaze). A key restricted to a file
  name prefix cannot list the bucket's root: Backblaze refuses it
  (`AccessDenied`, seen 2026-11-11), so the browser shows Access denied
  there. Details: [cloud-storage.md](cloud-storage.md#browsing-a-bucket).

## ADR-020: Single-file downloads go through a save dialog opened by Rust, one at a time, with progress on a channel

Status: Accepted (2026-11-12). Extends ADR-019 with downloading one file from
the browser; uploads, deletes, renames and every other change stay
unreachable.

- **Context:** users want to fetch a file they see in the browser. A download
  can take minutes, must not block the window, must be cancellable, must not
  leave a half-written file where the user expects a complete one, and must
  never let a remote object key decide where on the local disk something is
  written (keys may be `../../x`, `a\b`, `CON`). `S3Store` already streamed a
  download into a temporary file with end-to-end SHA-256 verification, but
  without progress or cancellation. sotyware had no custom events and no file
  dialog.
- **Decision:**
  - **Three commands**, each with its own permission:
    `download_cloud_file(id, bucket, key, onEvent)`,
    `cancel_cloud_download(transfer)` and
    `retry_cloud_download(transfer, onEvent)` (`cloud/download.rs`). The
    object is always read from the account's *configured* bucket; `bucket` is
    only compared with it, so a stale view is refused (`outdated-page`). The
    key is used exactly as the listing returned it.
  - **Rust opens the native save dialog** (`tauri-plugin-dialog`, a new
    dependency: rfd with GTK 3 on Linux, the common item dialog on Windows),
    parented to the dashboard, suggesting a file name made from the key's
    last segment with characters Windows or Linux refuse replaced. The
    frontend gets **no** `dialog:` or file system permission and never sends
    or receives a full local path (only the chosen file's name, for display).
    Both dialogs ask before returning an existing file; that file, and only
    that one, may be replaced (`Existing::Replace`, one rename); any other
    existing file, also one that appears during the download, is left alone
    (`Existing::Refuse`: a hard link that fails if the name is taken, else
    check-then-rename on file systems without hard links). A cancelled
    dialog starts nothing.
  - **Progress on a Tauri `Channel`** passed with the command, not a global
    event: messages reach only the page and the download they belong to,
    need no event permission, and arrive in order. Each message is
    `{ transfer, state, bytes, total, integrity, error }`; "active" at most
    every 250 ms (plus one at the start), then exactly one final message
    (completed, cancelled or failed), sent after the slot is free and, for
    "completed", after the verified file is in place. The page also checks
    the transfer id and ignores anything that is not its current download.
  - **One download at a time** (`CloudDownloads`, managed state): a second
    download or a second open dialog is refused with `busy`; the page
    disables every Download action meanwhile. No queue, no history: only the
    last failed download is kept, for **retry** to the same destination
    without asking again.
  - **Cancellation is cooperative and settled in one place**
    (`TransferControl`): cancelling drops the pending request or body stream
    (closing the connection) and removes the temporary file. Once the
    verified file is being moved into place, cancelling is too late
    (`finishing`) and the download completes. Cancelling is idempotent and
    never affects another transfer id. Leaving the browser cancels; quitting
    cancels and waits up to 5 s for the temporary file to be removed
    (`RunEvent::Exit`).
  - **Integrity is reported as what was checked:** `sha256-verified` only
    when the object carries the SHA-256 sotyware stores at upload and it
    matched; otherwise `size-only` (the size the provider announced), and the
    page says the content could not be verified (since 2026-11-15 a third
    level, `transfer-only`, when the provider announced no size either:
    nothing was compared, and the page says so). A mismatch fails the
    download and nothing is saved. Provider-side checksums (the SDK's
    response validation) are not claimed.
  - **Errors** extend `ErrorKind` with `busy`, `object-not-found`,
    `integrity`, `disk-full`, `local-permission`, `destination-unavailable`,
    `destination-exists` and `local-file`; messages are sotyware's own (the
    user's own destination path may appear; provider text never does).
  - Rejected: a frontend save dialog (`dialog:allow-save` would hand the
    page any path to write to through a later command); global events (any
    window could listen, and events from an old download would need the same
    filtering anyway); several downloads at once and a transfer manager (not
    asked for; one slot keeps cancellation and shutdown simple); writing
    straight to the destination (a crash or cancel would leave a partial
    file); trusting the key as a file name without the dialog.
- **Consequences:** the frontend's permissions grow to thirteen commands
  (`lib.rs` test). `tauri-plugin-dialog` and `tauri-plugin-fs` (required by
  it, unused) join the dependency tree, and the dialog plugin injects its
  small init script into the webview. A download costs one `GetObject` (a
  billed class B transaction at Backblaze) plus egress. A process killed
  during a download (crash, power loss, `kill -9`) leaves its hidden
  temporary file next to the destination. Details:
  [cloud-storage.md](cloud-storage.md#downloading-a-file).

## ADR-021: Uploads have one commit point, re-hash what they send, verify by HEAD and time out on stalls, not on duration

Status: Accepted (2026-11-12); its cancellation of a part that was
handed over completely is amended by
[ADR-025](#adr-025-a-cancelled-part-that-was-handed-over-completely-is-awaited-before-the-abort).
Backend only: `S3Store::upload` in
`src-tauri/src/cloud/s3/upload.rs`. No command, dialog or page reaches it
yet; the planned multi-file uploads will call it once per file, one after
another.
Amended by [ADR-022](#adr-022-upload-batches-run-one-file-after-another-in-their-own-slot-with-paths-kept-in-rust)
(2026-11-12): the upload batch commands call it once per file, one after
another; `TransferControl` also holds the open multipart upload id from
`CreateMultipartUpload` until it is completed or aborted
(`open_multipart()`), and `S3Store::abort_incomplete_upload` aborts an id
an earlier upload could not abort (`AbortOutcome`), bounded by
`abort_timeout`. The lifecycle below is unchanged.

- **Context:** the proof-of-concept `upload_file` (ADR-016) hashed the file,
  sent it, and afterwards compared the file's size and modification time,
  deleting the new version if they had changed. It could not be cancelled,
  reported no progress, silently overwrote an existing object, never
  checked what the provider stored, and could not tell what it left behind.
  Reading the Smithy HTTP client (`aws-smithy-http-client` 1.1.9,
  `client/timeout.rs`) showed that the 60-second read timeout wraps the
  whole hyper request future, which includes sending the body: any upload
  request taking longer than 60 s failed, however steadily it progressed.
  The connector is chosen per request from the request's timeout settings
  (`aws-smithy-runtime` 1.10.0, `orchestrator.rs`, cached per settings), so a
  per-operation override takes effect.
- **Decision:**
  - **API:** `S3Store::upload(bucket, key, path, control, progress)` →
    `Result<UploadReport, UploadError>`. `control` is the existing
    `TransferControl` (as `Arc`, because the request body itself takes the
    commit step); `progress` gets `UploadProgress { stage, bytes, total }`
    with the stages `hashing`, `sending`, `verifying`, monotonic, at most one
    update per 250 ms except a stage's first and last (an update held back
    by the throttle is sent once due, so the end of a burst is not hidden).
    `UploadError` is the `StorageError` plus `RemoteOutcome`:
    `NothingStored`, `IncompleteParts { upload_id }` or `NeedsInspection`.
    `upload_file` remains as a wrapper without cancellation or progress that
    returns only the `StorageError`. There is no overwrite parameter: its only
    allowed value would be "refuse" (see Conflicts).
  - **Lifecycle:** bucket and key checks → transfer slot (cancellable) →
    first hashing pass → `HeadObject` on the destination → send → `HeadObject`
    verification → `Ok`. `TransferControl` keeps its two transitions
    (`Running → Cancelling`, `Running → Committed`); `commit()` now also
    answers `true` when already committed, because an SDK retry after the
    commit point commits again.
  - **Commit point:** a single PUT holds back its last body chunk until the
    bytes sent plus that chunk match the first pass's SHA-256, the file's
    size and modification time are unchanged, and `commit()` succeeds; only
    then does the provider receive a complete request. A cancelled or
    changed upload therefore never becomes an object (an empty file, with
    nothing to hold back, commits before its request). A multipart upload
    commits after all parts were sent and checked, the destination was
    checked again and the file found unchanged, right before
    `CompleteMultipartUpload`. Before the commit point `cancel()` returns
    `true` and the upload stops; after it `cancel()` returns `false`
    ("finishing") and the upload runs to its end.
  - **Cancellation:** drops the request in flight. `CreateMultipartUpload` is
    never dropped in flight (an upload id could be created that nothing
    knows). A multipart upload that fails or is cancelled before its commit
    point is aborted in a spawned task (it finishes even if the caller drops
    the upload future), bounded by `ClientOptions::abort_timeout` (30 s). A
    failed or timed-out abort is reported as `IncompleteParts`: parts may
    remain, billed, at the provider. A failed `CompleteMultipartUpload` is
    followed by an abort too; if the provider no longer knows the upload, it
    may have completed, so that is `NeedsInspection`.
  - **Integrity:** the first pass computes the file's SHA-256 (it goes into
    `x-amz-meta-sotyware-sha256`, so it must be known before sending) and,
    for multipart, the SHA-256 of every part at its exact boundaries. Each
    request body hashes the bytes as the connection takes them, with a fresh
    hash for every attempt (the SDK rebuilds the body per attempt, reopening
    the file), and compares before handing over its last chunk. Any
    difference, a file that ends early, or a changed size or modification
    time before the commit point is `FileChanged`, and a multipart upload is
    aborted instead of completed. No third read of the file. The old
    after-the-fact size/mtime check and its delete are gone.
  - **Verification:** `HeadObject` on the version the provider reported (if
    it reported one) must show the size sent and the SHA-256 metadata; only
    then is the upload complete. A failure after the commit point is
    `NeedsInspection`; nothing is deleted (on a versioned bucket a delete
    only hides, and the object may be the user's only good copy).
  - **Timeouts:** requests that carry file data (`PutObject`, `UploadPart`)
    run with a per-operation config override: connect timeout kept, read
    timeout disabled, the SDK's own stalled-stream protection disabled.
    Instead the upload fails with `Timeout` once its body has handed no bytes
    to the connection, and no response has arrived, for
    `ClientOptions::stall_timeout` (60 s). Every other request, downloads
    included, keeps the client's 60 s read timeout unchanged. Proven, not
    assumed: through a throttled TCP relay a plain `PutObject` with a 1 s read
    timeout fails, the same relay with the override passes a 12 MiB PUT of
    about 7.5 s, a stalled relay times out after the stall timeout, and an
    opt-in test passes one 7 MiB PUT of 72 s with the default 60 s settings.
  - **Conflicts:** `HeadObject` before any file data is sent and, for
    multipart, again before completion; an existing object is
    `StorageError::AlreadyExists`. Uploads therefore need a key that may also
    read (HEAD). No conditional write (`If-None-Match: *`): Backblaze does
    not document it, and a provider capability flag is not needed yet.
  - Rejected: keeping the read timeout and raising it (a large file on a
    slow line can need hours; a stall would then go unnoticed for that long);
    the SDK's stalled-stream protection as the only stall check (its 20 s
    grace and 1 B/s floor are not configurable per stage here, and its error
    surfaces as a network error, not a timeout); buffering each part in
    memory to hash it (up to 64 MiB for a single PUT, and no progress while
    sending); deleting a stored object that fails verification; a
    `Replace` option (needs its own confirmation design and versioning
    semantics).
- **Consequences:** `ClientOptions` gains `stall_timeout` and
  `abort_timeout`; `StorageError` gains `AlreadyExists`; tokio's `time`
  feature and a direct `http-body` 1 dependency are added (both already in
  the tree). Every upload sends two `HeadObject` more than before (a
  Backblaze class B transaction each), and needs read permission. Remaining
  risks, all documented in
  [limitations.md](../status/limitations.md#cloud-storage): another client
  can create the object between the check and the write, which the upload
  then replaces or hides; a process killed during a multipart upload, or an
  abort that fails, leaves its parts until a bucket lifecycle rule removes
  them; progress and the stall timeout count bytes taken by the operating
  system's socket buffer, which can run ahead of the network by a few MiB;
  touching a file (new modification time, same content) during an upload
  fails it. Details: [cloud-storage.md](cloud-storage.md#uploads-and-integrity).

## ADR-022: Upload batches run one file after another in their own slot, with paths kept in Rust

Status: Accepted (2026-11-12). Backend and commands
(`src-tauri/src/cloud/upload.rs`); since the same day the bucket browser's
upload panel (`src/CloudUpload.svelte`) calls them
([cloud-storage.md](cloud-storage.md#the-upload-panel)). The page follows
the backend's states and `retryable` flags; it decides nothing itself.

- **Context:** ADR-021 made one file's upload safe (commit point,
  re-hashing, multipart abort, verification, stall timeout), but nothing
  could start one. Users pick several files at once; a batch must not turn
  one bad file into a failed batch, must not overwrite anything, must be
  cancellable as a whole, and must not hand the page local paths or the
  ability to read arbitrary files. Downloads (ADR-020) already showed the
  pattern: Rust opens the native dialog, one slot, progress on a per-call
  channel.
- **Decision:**
  - **Three commands**, one permission each:
    `upload_cloud_files(id, bucket, prefix, onEvent)` →
    `UploadSelection | null`, `cancel_cloud_upload(batch)` →
    `cancelling | finishing | not-active`, and
    `retry_cloud_upload(batch, onEvent)` → `UploadSelection`. The page sends
    the folder it shows (`prefix`, as the listing returned it; `""` or
    ending in `/`) when it asks for the dialog: that is the batch's
    destination, whatever the page does afterwards. `bucket` is only
    compared with the account's configured bucket (`outdated-page`).
  - **Rust opens the native multi-file dialog** (`tauri-plugin-dialog`'s
    `pick_files`, parented to the dashboard). The page gets no `dialog:` or
    `fs:` permission and never sends or receives a local path: it gets file
    names, object keys, sizes and states. Messages of local errors (which
    name the path) are only logged; the page gets sotyware's own sentence.
    A cancelled or empty dialog returns `null` and starts nothing.
  - **Selection:** at most 100 files; more are refused as a whole
    (`invalid-input`), nothing starts. Every file is checked before anything
    is sent, without reading its content: a regular file (links followed),
    a UTF-8 name without control characters, `prefix + name` at most 1,024
    bytes, a size `plan_upload` accepts for the provider, and no other
    selected file with the same key (all of them are skipped then). A file
    that fails is `skipped` with a `SkipReason`; the rest go ahead. With
    nothing left, no batch starts (`batch: null`) and the slot is free.
  - **One file after another, one batch at a time,** in a slot of its own
    (`CloudUploads`, managed state): a download can run meanwhile; both
    still wait for the account's transfer queue. A second batch or dialog
    is `busy`. Batch ids are `upload-<n>`.
  - **Never overwrite:** right before each file a `HeadObject` on its key;
    an existing object skips it (`destination-exists`) before it is read.
    `S3Store::upload` checks again before sending (and before completing a
    multipart upload); a conflict found there skips the file too.
  - **Errors by effect** (`disposition`): `FileChanged`, local read errors,
    `Integrity`, `TooLarge` and non-transient provider refusals fail that
    file and the batch goes on; invalid credentials, access denied, a
    missing bucket, configuration refusals, network errors, timeouts and
    provider 5xx/429 fail the file and stop the batch (`failed`, with the
    error). Credentials are loaded once per batch, on the blocking pool; a
    failure there fails the batch before any file.
  - **States:** batch `active` → `completed` (every file final),
    `cancelled` or `failed`. File `pending` → `hashing` → `sending` →
    `verifying` → `completed`, or `skipped`, `failed`, `cancelled` (also
    for files the batch never reached, `started: false`). A file's
    `remote` says what a failed or cancelled upload may have left:
    `nothing-stored`, `incomplete-parts` or `needs-inspection`.
  - **Events on a Tauri `Channel`** passed with the command (no global
    event): `{ batch, seq, kind, … }` with `kind` `file` (state changes, and
    progress as `S3Store::upload` reports it: at most one per 250 ms within
    a stage, first and last of each stage always, never backwards),
    `cleanup` (retry only) and exactly one `finished` with the summary
    (counts and every file in its final state), sent after the slot is
    free. `seq` counts from 1 per batch, so a page can drop anything stale
    or out of order; ids are never reused.
  - **Cancel** acts only on its batch id and is idempotent: it cancels the
    current file (up to its commit point; after it the answer is
    `finishing` and that file completes) and no further file starts. Leaving
    the browser cancels (the upload panel does it when it is unmounted, as
    for downloads); hiding or minimising the dashboard does not.
  - **Retry** starts a new batch with the last finished batch's files that
    failed with `nothing-stored`, were cancelled with `nothing-stored`, or
    never started, checked again like a new selection, into the same folder.
    Completed and skipped files and anything `needs-inspection` or
    `incomplete-parts` are never retried. Starting any new batch drops the
    old retry.
  - **Multipart cleanup in memory only:** an upload id whose abort failed is
    kept (account, bucket, key, id, and the store with the credentials that
    created it) while sotyware runs; a retry of that account's batch aborts
    it again first (a `cleanup` event: `removed` or `failed`), and quitting
    aborts every one; it is forgotten only when the provider confirms it is
    gone. No SQLite table; no lifecycle rule is configured.
  - **Shutdown** (`RunEvent::Exit`, after the downloads): refuses new
    batches (also one whose dialog was open), cancels the running batch,
    aborts every known incomplete upload concurrently, and waits at most
    35 s for all of it (the 30 s abort timeout plus 5 s); what is not done
    by then is logged as "parts may remain".
  - Rejected: a frontend file dialog (`dialog:allow-open` would let the page
    choose any file to send through a later command); parallel files (more
    to cancel and clean up at once, no need yet); sharing the download slot
    (an upload of hours would block every download); failing the whole
    selection for one bad file; overwrite or rename on conflict (needs its
    own confirmation design); a persistent registry of incomplete uploads
    (needs a migration and recovery UI; a bucket lifecycle rule is the
    documented fallback); retrying `needs-inspection` or `incomplete-parts`
    automatically (could duplicate an object or hide parts that still cost
    money).
- **Consequences:** the frontend's permissions grow to sixteen commands
  (`lib.rs` test); `ErrorKind` gains `file-changed`. Every file costs at
  least two `HeadObject` before sending and one after (billed class B
  transactions at Backblaze), plus the upload requests. Incomplete
  multipart uploads are forgotten when sotyware ends (also after a crash);
  only a bucket lifecycle rule removes them then. The 100-file limit and
  the one-at-a-time order make large selections slow but simple. A quit
  with an unreachable provider can take up to 35 s. Details:
  [cloud-storage.md](cloud-storage.md#uploading-files).

## ADR-023: rfd is patched locally so Windows dialog paths are read as `OsString`

Status: Accepted (2026-11-13). `[patch.crates-io]` in
`src-tauri/Cargo.toml`, the copy in `src-tauri/patches/rfd/`, the diff and
how to check it in [`src-tauri/patches/`](../../src-tauri/patches/README.md).

- **Context:** on Windows, rfd 0.17.2 (reached through
  `tauri-plugin-dialog` 2.8.4, which requires `rfd = "0.17"`) reads every
  path the common item dialog returns with
  `String::from_utf16(..).unwrap()` (`read_to_string` in
  `backend/win_cid/file_dialog/com.rs`, called by `IShellItem::get_path`).
  Windows file names are UTF-16 code units that need not be valid UTF-16:
  NTFS allows an unpaired surrogate. Choosing such a file in the upload
  dialog, or saving under such a name or into such a folder in the save
  dialog, panicked there; with the release profile's `panic = "abort"`
  sotyware ended with `0xC0000409` before it saw any path. Every Windows
  dialog result goes through that one function (`get_result`: open-file,
  folder and save dialogs; `get_results`: multi-selection). sotyware's own
  code was already lossless: `check_file` skips a name that is not valid
  Unicode as `invalid-name` (`OsStr::to_str`, never a lossy key), and
  downloads keep the destination as a `PathBuf`. On 2026-11-13 rfd 0.18.0
  and `master` still had the `unwrap`, and no upstream issue or pull
  request mentioned it.
- **Decision:** build rfd from an unchanged copy of the published 0.17.2
  crate with one function changed: `read_to_os_string` returns
  `OsString::from_wide(slice)`, so the `PathBuf` holds exactly the code
  units Windows returned (no replacement, no loss). Windows-only regression
  tests are added to the same file, one of them through a real
  `IShellItem` (`SHCreateItemFromParsingName`) of files with unpaired
  surrogates. The copy is wired in with `[patch.crates-io]`; the lockfile
  entry loses its registry source and checksum, nothing else in the graph
  changes. sotyware's validation, upload protocol and dialog use are not
  changed.
  - Rejected: `panic = "unwind"` (rfd's dialog thread would still die, the
    dialog would never answer, and the path would still be lost); waiting
    for upstream (no fix exists, and 0.18.0 needs Rust 1.92 and is not
    accepted by `tauri-plugin-dialog` 2.8.4); a git fork (an external
    repository to maintain and trust; the copy is reviewable in this one);
    replacing `tauri-plugin-dialog` with sotyware's own dialog code (much
    more platform code for one line).
- **Consequences:** sotyware maintains a 500 KB vendored crate until a fixed
  rfd is released and accepted by `tauri-plugin-dialog`; then the copy, the
  patch file and the `[patch]` entry are removed (`patches/README.md`). A
  `tauri-plugin-dialog` update that needs another rfd version makes Cargo
  ignore the patch (it warns that the patch was not used) and brings the
  defect back. Since 2026-11-13 `scripts/check-rfd-patch.mjs`
  (`npm run check:rfd-patch`, in `test:headless`, CI and before the manual
  workflows' release builds) turns that into a failure: it checks the graph
  `cargo metadata --locked` resolved (rfd once, 0.17.2, path source in
  `patches/rfd`) and the patched function, not Cargo's warning text alone.
  A small Node script without dependencies, because Node is already
  required on both platforms and the check must run unchanged on Windows
  and Linux; a Rust test was rejected (it would only run after compiling
  the very crate it checks). Cargo does
  not cap lints for path dependencies, so builds now print rfd's own nine
  upstream dead-code warnings (`oneshot.rs`, Linux); they do not fail
  `cargo clippy -- -D warnings`, which applies to sotyware only. The patch
  tests run with `cargo test --manifest-path patches/rfd/Cargo.toml --lib
  --locked`, on Windows only (the module is Windows-only); they are not
  part of `npm run test:headless`. Linux keeps its separate rfd limitation:
  the GTK 3 backend drops a non-UTF-8 path from the selection (no crash).

## ADR-024: An opt-in request recorder observes the app's own S3 requests through an SDK interceptor, compiled only into a test build

Status: Accepted (2026-11-13; proposed and approved the same day),
implemented with the deviations listed under **Implementation** at the
end. Code: `src-tauri/src/cloud/recorder.rs`, `S3Store::new`,
`scripts/check-release-binary.mjs`; behaviour in
[cloud-storage.md](cloud-storage.md#request-recorder). **Never run against
a real provider.**

- **Context:** the five upload lifecycle scenarios at Backblaze through the
  native Windows 11 dashboard passed (2026-11-13), and the harness counted
  its own requests (13, 10, 16, 10, 10). The release app's requests were
  not observed at the provider: their expected counts come only from local
  rehearsals, where the in-process s3s-fs server sees them. At a real
  provider nothing on our side records what the app sent, so "the app sent
  exactly these requests, retried this one, aborted that multipart upload"
  is unverified there. Facts checked in the code and the locked crates:
  - Every app request goes through one `aws_sdk_s3::Client`, built in one
    place, `S3Store::new` (`cloud/s3.rs`), reached from
    `Accounts::connect` (`cloud/account.rs`); one store per account, its
    own connection pool. Uploads use a per-operation config override
    (stalled-stream protection off, `cloud/s3/upload.rs`); it does not
    replace client-level interceptors. Aborts run `send()` in their own
    task under `tokio::time::timeout`; the app's stall detection and
    cancellation (`TransferControl::unless_cancelled`) drop the send
    future.
  - The locked runtime (`aws-smithy-runtime` 1.10.0,
    `aws-smithy-runtime-api` 1.11.3) has the `Intercept` trait with
    read-only hooks per operation (`read_before_execution`,
    `read_after_execution`, the latter run in `finally_op` on success and
    error) and per attempt (`read_before_attempt`, `read_before_transmit`,
    `read_after_transmit`, `read_after_attempt`). The orchestrator stores
    `RequestAttempts` (attempt number) and the operation `Metadata`
    (operation name) in the `ConfigBag`; hooks get `&mut ConfigBag`, so an
    interceptor can store its own per-operation value there. The
    operation input is a type-erased box with `downcast_ref` (available
    before serialisation). An `Err` from any hook **halts the request**.
  - Interceptors already work against this SDK: the opt-in tests add them
    with `S3Store::with_interceptor` (`#[cfg(test)]`, `integration.rs`
    `Requests`, `integration/upload.rs` `RunScope`). They only exist in
    test builds of the library, not in the release binary the Windows
    dashboard tests drive.
  - There is no logging crate (`eprintln!` only), the release profile has
    `panic = "abort"`, and `serde_json` is only a dev-dependency (it is in
    the runtime tree through Tauri).
- **Considered approaches:**
  1. **SDK interceptor added in `S3Store::new`** (chosen). Sees every
     request of every app code path (check, browse, HEAD, PUT, multipart,
     abort, download), each retry as a separate attempt of the same
     operation, the typed input before signing, the status and selected
     response headers. Read-only hooks cannot change retries, timeouts,
     order or bodies as long as they never return `Err`.
  2. Wrapping the HTTP client (`HttpClient`/`HttpConnector`): sees raw
     attempts, including connection failures, but loses the operation
     name, the attempt number and the typed input, must pass bodies
     through and sits inside the TLS stack. More code where a mistake
     changes transfers. Rejected.
  3. A `tracing` subscriber on the SDK's spans: a new logging dependency
     (an architectural decision of its own), span fields are not a stable
     API and may carry URIs or headers. Rejected.
  4. A TLS-intercepting proxy: needs a trusted test CA on Windows, changes
     connection behaviour and timing, and sees authorisation headers and
     bodies, the opposite of the privacy goal. A non-intercepting proxy
     or packet capture sees only TLS connections, not requests. Rejected.
  5. Provider-side logs: not checked during this decision (no provider
     contact). From what is known, Backblaze offers no per-request S3
     access log for a bucket; event notifications cover object changes,
     not HEAD, listings or aborts; transaction reports are daily
     aggregates. At most a coarse cross-check later, never the record.
  6. Logging in each `S3Store` method: sees operations, not SDK retries or
     actual attempts, and needs edits in every request path including the
     upload code. Rejected.
  7. A runtime switch (environment variable alone) in the shipped binary:
     ships recording code and an attack surface to every user. Rejected.
- **Decision (proposed):**
  - **Build gate.** A Cargo feature `request-recorder`, not in `default`,
    enables a new module `src-tauri/src/cloud/recorder.rs` and its
    optional dependency `serde_json` (`dep:serde_json`, already in the
    tree). Without the feature the module, its environment reads and the
    interceptor do not exist: zero code and zero cost in normal builds.
    The recorder build is made with the release profile into its own
    target directory (`cargo build --release --features request-recorder
    --target-dir target/recorder`, through the Tauri CLI's `--features`),
    so it never replaces `target/release/sotyware`. A guard (like
    ADR-023's) fails `test:headless` and CI if `default` gains the
    feature or the normal release build resolves it.
  - **Runtime gate.** In a recorder build, recording starts only if
    `SOTYWARE_REQUEST_RECORD_DIR` (absolute path to an existing directory)
    and `SOTYWARE_REQUEST_RECORD_RUN` (run id, `[a-z0-9-]{8,64}`) are both
    set, plus `SOTYWARE_REQUEST_RECORD_SCOPE` (the run's key prefix,
    required). It is read once in `run()` before `CloudAccounts::load`
    into a `OnceLock`; `S3Store::new` adds the interceptor only if it is
    set (one `OnceLock` read per store, none per request). Unset → no
    file, no thread, no interceptor. Invalid → not recording, one
    `sotyware: request recorder disabled: …` line, app unchanged.
  - **Integration point.** One interceptor per store, added last in
    `S3Store::new`; nothing in upload, download, browse or check code
    changes. Hooks used: `read_before_execution` (operation start, typed
    input, stores an operation id and a drop guard in the `ConfigBag`),
    `read_before_attempt`/`read_after_attempt` (attempt number from
    `RequestAttempts`, status, duration), `read_after_execution`
    (outcome). Every hook returns `Ok(())` on every path, including when
    the recorder itself fails; the module has no `unwrap`/`expect`/
    indexing panics (`#![deny(clippy::unwrap_used, clippy::expect_used,
    clippy::indexing_slicing)]`), since a panic aborts the app.
  - **Harness separation.** The harness runs in its own `cargo test`
    process with its own clients; only the app process installs the
    recorder, so a recorded request is app-originated by construction.
  - **Record format.** JSON Lines, one file per run,
    `<dir>/<run>.requests.jsonl`, opened with `create_new` (an existing
    file is refused, so runs never mix). First line: `start` (format
    version, run id, app version, pid, wall-clock start, scope hash).
    Then events, each with a global `seq` (atomic counter assigned at the
    hook), monotonic `t_ms` since start, account label, `op` id, and per
    kind:
    - `op-start`: operation name (`Metadata::name`), method, bucket class,
      object identity, allowlisted parameters;
    - `attempt-end`: attempt number, HTTP status or failure kind, attempt
      duration, request `content-length`, hashed `x-amz-version-id`;
    - `op-end`: outcome `ok` / `service-error` (status, error code when
      the typed error can be downcast, never the message) / `timeout` /
      `connector` / `response` / `interceptor` / `other`, attempts,
      duration;
    - `op-dropped`: the operation's future was dropped before
      `read_after_execution` (cancellation, stall detection, abort
      timeout, quit): emitted by the drop guard's `Drop`;
    - `gap`: events lost (queue full or write error), with counts;
    - `end`: written on orderly exit: events emitted, written, dropped,
      write errors, operations still open.
  - **Redaction (default and only mode).** Never read: authorisation and
    any other header except request `content-length` and response
    `x-amz-version-id`; bodies; credentials (the interceptor never sees
    the credentials provider); error messages. Bucket: `configured` or
    `other`, never the name. Account: the account id only if it equals
    `SOTYWARE_REQUEST_RECORD_ACCOUNT`, else `other`. Object key or list
    prefix inside the scope: `scope` plus the first 12 bytes (hex) of
    SHA-256(run id ‖ relative key); the harness computes the same hashes
    from the names it created. Outside the scope: `outside-scope`, nothing
    else (and a finding for the harness). Upload ids and version ids:
    truncated SHA-256(run id ‖ id), enough to tie create/parts/complete/
    abort together and match the harness's version listing, not
    reversible (high-entropy values). Query: allowlist (`partNumber`,
    `max-keys`; presence only for `uploadId`, `continuation-token`,
    `delimiter`, `versionId`); unknown operations or inputs that cannot be
    downcast are recorded with name, status and timings only.
  - **Writer.** Events are built fully in the hook and handed to one
    writer thread through a bounded channel with `try_send`; a full queue
    drops the event and counts it (a `seq` gap). The thread writes each
    line with one `write_all`, without a userspace buffer, so a crash
    loses at most what is still queued. On a write error it stops
    writing, counts and logs once; the app continues. In `RunEvent::Exit`
    the recorder is finished **last**, after the download and upload
    shutdown waits (so a quit's aborts are recorded), with a bounded wait
    of 2 s for the queue to drain, then `end`.
- **Failure behaviour:** initialisation failure → no recording, app
  unchanged, the harness sees no file and fails the run as "not recorded"
  (never as "no requests"). Write failure or full queue → `gap`/counts,
  app unchanged. Crash or kill → no `end` line; the analyser reports the
  log as partial, ignores an unterminated last line and lists operations
  without `op-end`/`op-dropped`. SDK retries → several `attempt-end`
  lines with the same `op` and rising attempt numbers, never mistaken for
  separate operations. Concurrent transfers → one writer, whole lines,
  ordered by `seq`; per-account labels and `op` ids keep a download
  beside an upload apart. Shutdown during multipart → the cancelled
  `UploadPart` appears as `op-dropped`, the abort as its own operation
  (`ok`, `service-error` or `op-dropped` at the abort timeout); operations
  still in flight when the process exits are listed as open in `end`.
  **A missing event never proves that a request was not sent:** the
  analyser treats any `gap`, missing `end`, or open operation as "count
  unknown", and a request can reach the provider after its future was
  dropped.
- **Testing requirements (before the recorder is used at a provider):**
  local only, against the in-process s3s-fs server; the recorder build
  must also pass the existing suites unchanged.
  - Disabled: without the feature, `cloud::recorder` does not compile in
    (`cfg` check) and a store has no extra interceptor; with the feature
    but no environment, no file is created during a full upload/download
    round trip.
  - Opt-in: a scripted check, browse, single PUT, multipart upload,
    download and abort produce exactly the expected `op-start`/
    `attempt-end`/`op-end` sequence, compared with the server's own
    request log.
  - Secrets: a test with sentinel access key, secret, session token,
    bucket name, out-of-scope key and body bytes greps the whole file and
    finds none of them; a test over generated keys (no new dependency) finds no key
    substring of length ≥ 4 in the output.
  - Redaction: in-scope keys hash as the harness expects; outside-scope,
    bucket `other` and account `other` are recorded as such.
  - Retries: a server that answers 500 then 200 gives one `op` with
    attempts 1 and 2; a refused request with one attempt is not retried.
  - Cancellation and multipart: cancel during `UploadPart`, stall timeout,
    abort that hangs past `abort_timeout`, quit during multipart:
    `op-dropped` where expected and the abort recorded.
  - Recorder failure: directory removed, file read-only, disk-full
    simulation (a writer that fails after n bytes), queue of size 1 under
    load: uploads, cancels and aborts complete exactly as without the
    recorder (same outcomes, same server state), `gap` counts match.
  - Concurrency: many parallel requests over two accounts: every line
    parses, `seq` is unique and complete, no interleaving.
  - Behaviour unchanged: the existing upload, download and browse tests
    run with the recorder enabled and give identical outcomes; a test
    asserts every hook returns `Ok` even when the writer is gone.
  - End to end: `windows-cloud-ui.ps1 -Rehearse` and `cloud-ui.sh upload`
    with the recorder build: the recorded app requests match the s3s-fs
    server's counts in every scenario before any provider run.
- **Consequences:** the binary tested at Backblaze with recording on is
  not byte-identical to the shipped release binary (one feature more); the
  recording run proves the app code's requests, and the earlier runs of
  the plain release binary remain the evidence that the shipped build
  behaves the same. The interceptor adds a little work per request (a few
  allocations and a channel send) only in recorder builds. The recorder
  sees only what the SDK hands to interceptors: TCP/TLS connection
  attempts, connection reuse and bytes already on the wire when a future
  is dropped are not observable; a status of `op-dropped` does not say
  whether the provider received the request. Timings are local
  (request handed to the connector to response headers), not provider
  timings. The SDK hook semantics are pinned to the locked
  `aws-smithy-runtime` version; an SDK update must rerun the recorder
  tests. Adds the module, one feature, one guard script, harness support
  (`-RecordRequests`) and an analyser in the test code; the
  documentation (`cloud-storage.md`, `testing.md`, the stack table) is
  updated with the implementation, not before.
- **Implementation (2026-11-13), deviations from the proposal above:**
  - The SDK assumptions were tested first (`cloud/s3/hook_assumptions.rs`,
    in every build): a value stored in `interceptor_state()` at
    `read_before_execution` is dropped with a dropped future (and its
    `Drop` then runs without `read_after_execution`); the client
    interceptor runs for uploads with their per-operation override; hook
    order, retries and status/attempt reads behave as assumed. One
    assumption was wrong: the operation `Metadata` is **not** in the
    `ConfigBag` at `read_before_execution` (only from the first attempt),
    so `op-start` names the operation by the typed input's type, and
    `attempt-start` carries the SDK's own name (`sdk_op`).
  - An `attempt-start` event (at `read_before_transmit`, with the request
    `content-length`) was added, so "sent" and "answered" attempts can be
    told apart when comparing with a server's log.
  - One file per run **and process**, `<run>.<pid>.requests.jsonl`: a run
    that relaunches the app (after a quit) would otherwise leave the
    relaunched process unrecorded (the file exists). Still exclusive
    creation; the harness reads all files of a run.
  - `scope` in the `start` line is hashed with the domain `scope`; account
    labels for other accounts are `other-<n>`; a list prefix that is a
    parent of the scope is `scope-ancestor`, the empty prefix `root`.
    Query parameters are never parsed: only typed input fields are read.
  - Optional dependencies besides `serde_json`: `aws-smithy-runtime-api`
    and `aws-smithy-types` (already in the tree; aws-sdk-s3 does not
    re-export `Metadata`, `RequestAttempts`, `Storable`); both are also
    dev-dependencies for the assumption tests.
  - Build gate in `build.rs`: the feature fails the build unless the
    target directory is named `recorder`. Packaging guard
    `scripts/check-release-binary.mjs`: `--manifest` (in `test:headless`
    and CI), a binary scan (the manual desktop workflows check the binary
    they test), and Tauri's `beforeBundleCommand`, which refuses when the
    build command line of a node/npm/tauri/cargo ancestor asks for the
    feature or all features, or the binary to be bundled contains the
    marker. Shown on real builds: a `--bundles deb --features
    request-recorder` build was refused before Tauri patched or bundled
    anything; a normal `--bundles deb` build passed. Backstop at runtime:
    a recorder binary that a bundler patched
    (`tauri::utils::platform::bundle_type()`) never records.
  - The in-process test server accepts a second key, which the desktop
    test helper uses for its own requests, so the comparison counts only
    requests signed with the app's key (`check_recordings` in
    `test_server.rs`).
  - `SOTYWARE_RECORDER_TEST_ALL` (test builds only) records every store of
    a test process, to run the existing suites with the interceptor
    installed.
  - Error codes come from the typed errors of the operations the app uses;
    a refusal the server sends before reading the body may reach the SDK
    as a connector error without a status, and is recorded as such.
  - An orderly exit is needed for the `end` line. On Windows in tray mode
    that is the tray Quit (real mouse); the Windows driver ends a
    recording run that way (`-RecordRequests`). A run that kills the app
    leaves an incomplete recording, which the drivers report as "count
    unknown" (seen on native Windows 11 before this was added).

## ADR-025: A cancelled part that was handed over completely is awaited before the abort

Status: Accepted (2026-11-13). Amends the cancellation rule of
[ADR-021](#adr-021-uploads-have-one-commit-point-re-hash-what-they-send-verify-by-head-and-time-out-on-stalls-not-on-duration);
code: `drive` in `src-tauri/src/cloud/s3/upload.rs`,
`ClientOptions::part_settle_timeout`.

- **Context:** ADR-021 cancels a multipart upload by dropping the
  `UploadPart` in flight, then sending `AbortMultipartUpload` on a new
  connection. Dropping closes the socket gracefully: bytes already in the
  operating system's send buffer (or in a proxy that buffers request
  bodies) still reach the provider, and the abort can arrive first. A
  provider that then stores the part keeps a part of an aborted upload,
  billed and invisible to sotyware, which reports `NothingStored`. Seen on
  2026-11-13 in a native Windows 11 quit rehearsal (the request recorder,
  ADR-024, showed the part dropped in flight and the abort answered 3 ms
  later) and reproduced on WSL2 (1 of 3 probe trials) against s3s-fs, which
  checks the upload id only when a part request starts. AWS documents the
  same: an in-progress part "might or might not succeed" after an abort.
  Backblaze and Hetzner document nothing about it; neither was asked.
- **Decision:** when a cancel arrives while a part's every byte has been
  handed to the connection (the request body finished, after its hash
  matched), the upload keeps that request running and waits for its
  answer, at most `part_settle_timeout` (default 5 s), then returns
  `Cancelled` and aborts as before. The abort then comes after the part
  and removes it with the others. A part not handed over completely is
  dropped at once, as before: its body never reaches the provider whole,
  so it cannot be stored. A single PUT is unchanged (its commit point
  holds the last chunk back, so a cancelled PUT is never complete).
  - Rejected: aborting a second time and checking with `ListParts` (the
    remedy AWS documents; extra requests on every such cancel, and s3s-fs
    answers a second abort with AccessDenied); resetting the connection
    instead of closing it (not reachable through the SDK and hyper);
    reporting `IncompleteParts` instead (honest, but leaves the part).
- **Consequences:** a cancel during the tail of a part can take up to
  5 s longer (in the tests about 1.3 s: the time the part's last bytes
  needed); 5 s plus the 30 s abort timeout stays within the 35 s quit
  bound. If the part is not answered within the bound (a very slow link,
  a provider that does not answer), the abort goes out anyway and the
  part can still land afterwards: logged
  (`sotyware: part N got no answer within …`), still reported as
  `NothingStored`. A bucket lifecycle rule that aborts incomplete
  multipart uploads stays the safety net. Tested against the in-process
  server with a link that buffers the body and forwards it slowly
  (`Pace::Buffered`): with the wait no part remains, without it
  (`part_settle_timeout` zero) the part remains every time, and the wait
  ends at its bound.


## ADR-026: File management runs as reviewed plans in Rust, with S3 semantics made explicit

Status: Accepted (2026-11-14). Extends
[ADR-018](#adr-018-the-dashboard-manages-cloud-accounts-through-six-narrow-commands)
to
[ADR-022](#adr-022-upload-batches-run-one-file-after-another-in-their-own-slot-with-paths-kept-in-rust);
code: `src-tauri/src/cloud/operations.rs` (+ `operations/names.rs`),
`cloud/manage.rs`, `cloud/bulk_download.rs`, `cloud/places.rs`,
`cloud/drop.rs`, `cloud/s3/manage.rs`, the folder upload in
`cloud/upload.rs`; frontend `src/cloudFiles.ts`, `src/fileList.ts`,
`src/CloudOperation.svelte`, `src/CloudFolderPicker.svelte`,
`src/CloudProperties.svelte`, `src/CloudBulkDownload.svelte`,
`src/CloudDeleted.svelte`, `src/Modal.svelte` and `src/CloudBrowser.svelte`.

- **Context:** the browser could list, download one file and upload
  batches. A file manager needs rename, move, copy, delete, folders,
  search, recovery and several-item transfers. S3 has none of a file
  system's operations: no folders (prefixes, sometimes a zero-byte marker),
  no rename (copy then delete), deletes that may only hide (versioned
  buckets add a delete marker), copies whose metadata handling depends on a
  header, and no search beyond key prefixes.
- **Decision:**
  - **One engine for remote changes** (`CloudOperations`, its own slot):
    the page asks for a plan (`plan_cloud_operation`: reads only), shows
    it (items, object counts, sizes, conflicts with a proposed free name,
    and what a delete means on this bucket from `GetBucketVersioning`), and
    starts it only on confirmation (`start_cloud_operation` with a
    conflict policy, skip or numbered name; never overwrite or merge). The
    plan, ETags and version ids stay in Rust; a plan expires after 15
    minutes or when replaced. Events with `seq`, one `finished` after the
    slot is free, cancel between requests, bounded shutdown, retry of what
    is left (as the upload batch).
  - **Folders are prefixes ending in `/`**, enumerated once when planning
    (at most 50,000 objects per plan); `photos/` never matches
    `photos-backup/`. Only the planned keys are touched.
  - **Copy** is `CopyObject` with `MetadataDirective::COPY` (content type,
    cache and encoding headers, user metadata including
    `sotyware-sha256`), conditional on the ETag seen when planning; a
    `HeadObject` on the destination first (an existing object is skipped,
    never replaced) and after (same size; same ETag when the source ETag is
    a plain MD5). Objects above 5 GiB are refused (no multipart copy).
  - **Move and rename** copy and verify every object of an item first and
    delete the sources only then, each after a `HeadObject` that its ETag
    is unchanged. A failed copy keeps every original; a failed delete makes
    the item `partial` ("copied, original kept"), retry deletes only the
    originals left after re-checking their copies. A move with a
    non-retryable copy failure is not retried at all (it would split).
  - **Delete** is `DeleteObject` without a version id; the provider's
    answer says per object whether a delete marker was added (restorable)
    or the object is gone, and both are reported. No version is ever
    deleted permanently, except delete markers removed by a restore.
  - **Restore** removes exactly the delete markers newer than a key's
    newest version (ids from `ListObjectVersions`), then checks the object
    is back. The deleted-items view is the provider's version listing;
    there is no trash of sotyware's own.
  - **Single requests** (`cloud/manage.rs`): create a folder (marker, only
    if nothing is at or under the prefix), properties (`HeadObject`),
    preview (ranged `GetObject`: text ≤ 256 KiB shown as text, raster
    images ≤ 10 MiB recognised by their bytes, never SVG or HTML), search
    (recursive listing, names matched in Rust or a provider-side key
    prefix; ≤ 10 pages per call, cursor in Rust), deleted items, share
    links (presigned `GetObject`, 1 h / 1 day / 7 days, signed locally).
  - **Several-item downloads** (`BulkDownloads`): Rust opens a folder
    dialog, downloads into a hidden staging folder in it through
    `S3Store::download` (size and SHA-256 as before), and moves each item
    into place once all its files are verified, under its name or the
    first free `name (n)`; key segments become safe local names on both
    systems; a failed item is removed, never left half-written.
  - **Folder uploads and drops** reuse the upload batch (same checks,
    `HeadObject` before each file, never overwrite) with keys
    `prefix + folder/…`, at most 50,000 files (1,000 until 2026-11-21,
    raised to the bound of a file operation's plan so large folders go in
    one batch; the upload panel then shows its rows 1,000 at a time);
    symbolic links are not followed. Dropped paths stay in Rust (`CloudDrops`); the page hears
    counts and names through a channel and confirms.
  - **Favorites and recent items** are local, per account, in
    `cloud-places.sqlite3` (own schema, append-only migrations); never
    objects in the bucket. Removing an account forgets them.
  - **Sorting and filtering** happen in the page on what is loaded (the
    provider cannot sort or filter by size, date or type); the default
    keeps the provider's key order.
  - **CSP** gains `img-src 'self' data:` for the image previews; nothing
    else (still no remote content, no scripts but the bundle).
  - **Share links carry the access key id** (never the secret) and a
    signature; the page says that anyone with a link can download until it
    expires and that it cannot be withdrawn except by removing the key.
- **Rejected:** a trash folder of sotyware's own (moving objects to a
  hidden prefix would double storage and fight lifecycle rules; the
  provider's versions already are the recovery mechanism); merging folders
  on conflict (could overwrite); deleting versions permanently from the
  app (irreversible; left to the provider's console); multipart copy for
  objects above 5 GiB (not needed yet); a ZIP download (no archive
  dependency; folder download keeps the structure instead); `DeleteObjects`
  batches (per-object results and the ETag check are simpler with one
  request per object; four in flight per item).
- **Consequences:** every change in the bucket is reviewed before it
  starts, and partial results are named as such. A concurrent writer can
  still slip between a `HeadObject` and the following `CopyObject` or
  `DeleteObject` (S3 has no conditional delete at Backblaze); the window
  is one request. Large folders cost three requests per object to copy and
  two per object to delete. None of this ran against a real provider: the
  tests use an in-memory versioned S3 backend (`test_server::Versioned`)
  and s3s-fs, which model S3's documented behaviour, not Backblaze's or
  Hetzner's. 22 more commands (38 in all), each with its own permission.

## ADR-027: Desktop tests run a test-profile build that cannot reach the user's data

Status: Accepted (2026-11-14). Replaces the "move the user's database aside
and put it back" setup of the desktop drivers; code:
`src-tauri/src/test_profile.rs`, `run()` in `src-tauri/src/lib.rs`,
`CredentialNamespace` in `src-tauri/src/cloud/keyring.rs`, the `TOOLTIP` in
`tray.rs`, `test_profile_guard` in `src-tauri/build.rs`,
`scripts/check-release-binary.mjs`, `scripts/check-desktop-isolation.mjs`,
`tests/desktop/TestProfile.psm1`, `tests/desktop/test_profile.py`.

- **Context:** on 2026-11-14 a local rehearsal of `windows-cloud-ui.ps1`
  acted on the user's real Backblaze account and its cleanup deleted the
  user's real account database
  ([status](../status/status.md#test-isolation-incident-root-cause-and-fix-2026-11-14)).
  The drivers computed the app's data folder themselves
  (`%LOCALAPPDATA%\com.sotyware.desktop`, or `$XDG_DATA_HOME` on Linux),
  moved its databases aside, and deleted "the test's" copy at the end. The
  agent's processes ran inside the Claude desktop app's MSIX package, where
  `%LOCALAPPDATA%` is virtualized: the driver moved its virtual copy, the
  app opened the user's real file through the merged view, and the driver
  then deleted that file. Credential Manager is shared by every process, so
  test credentials and the user's lived side by side under one prefix. The
  driver also pressed the first matching button on the page. Any scheme
  where the driver guesses the app's paths, or the app silently uses its
  normal profile, can fail this way again.
- **Decision:**
  - A Cargo feature **`test-profile`**, off by default and never packaged
    (build.rs requires `--target-dir target/test-profile`, or `recorder`;
    `request-recorder` turns it on as well; `check-release-binary.mjs`
    refuses its marker `sotyware-test-profile-build`, its feature on a
    `tauri build` command line, and any default that enables it).
  - Such a build **refuses to start** (exit 3, before any plugin, window,
    store or credential exists) unless `SOTYWARE_TEST_PROFILE` names an
    absolute, existing directory holding `sotyware-test-profile.json`
    written by the driver (format 1, purpose, run id, 32-digit hex nonce).
    There is no fallback to the normal profile; the variable means nothing
    to a normal build (the code is not compiled in).
  - After `build()` it **refuses a profile** that is, contains or lies
    inside the app's own folders (data, local data, config and cache
    folders of the real identifier, resolved through symbolic links and
    `..`, case-insensitive on Windows).
  - It runs under **its own identifier** `com.sotyware.desktop.test` (own
    single-instance lock, own default folders, never a hand-over to an
    installed sotyware), keeps its **three databases in `<profile>/data`**
    and its **webview data in `<profile>/webview`** (the dashboard is
    created in `setup` with that folder), and its tray icon's tooltip is
    "sotyware test profile".
  - Credentials live in a **separate namespace**: service
    `com.sotyware.desktop.test`, user names prefixed with the profile's
    nonce (Windows target `com.sotyware.desktop.test/<nonce>/cloud-account/<id>`).
    `CredentialNamespace::normal()` is not compiled into a test-profile
    build, so no code path of such a build can name the user's entries.
  - Once its stores are open it writes **`sotyware-test-profile-ack.json`**
    (atomically): pid, run, nonce, identifier, the profile, data and webview
    folders, the three database files, the credential service and prefix.
    Without it the app exits 3.
  - Every driver **creates a fresh profile** per run (never reused), sets
    the variable, and after each launch that becomes the primary instance
    **waits for the acknowledgement and compares it** with what it set up
    and launched (same run, nonce and pid, the test identifier, every path
    inside the profile, none in the app's own folders). Anything else stops
    the run before a window is touched. Drivers check the binary is a
    test-profile build first, launch it once without a profile and once
    with an invalid one (both must exit 3 with no window), fingerprint the
    user's own folders (names, sizes, times, SHA-256) and, on Windows, the
    user's `com.sotyware.desktop/` Credential Manager lines before and
    after, and remove only their own profile (refused unless it is directly
    under the parent it was created in and its marker has the run's nonce)
    and only credentials under the profile's prefix.
  - **`scripts/check-desktop-isolation.mjs`** (in `test:headless`) fails
    if a driver names `%LOCALAPPDATA%`, a `com.sotyware.desktop/` path or
    target, moves, copies or deletes a `.sqlite3` file, calls
    `cmdkey /delete`, or launches the app without the profile checks.
    Tightened on 2026-11-14 after an audit found it passed the
    incident-era `cloud_ui.py` (any `exec(` stood in for all three launch
    checks): checks count only in code, not comments; more launch forms
    (`Start-Process -FilePath`, `& $Exe`, `subprocess.run/call/...([BIN`)
    and a shell script starting `$BIN` itself are caught; `%APPDATA%`,
    `ApplicationData` and the bare identifier as a string literal (as in
    `os.path.join(data, "com.sotyware.desktop", …)`) count as the user's
    folders; `secret-tool clear` and `delete_password` as credential
    deletes. It cannot follow a path across variables; the runtime
    profile is the protection, the guard keeps the incident's patterns
    out. Since `ci.yml` skips `tests/desktop/**`, `isolation-guard.yml`
    runs the guard for changes there.
  - On Windows a driver **stops before launching** if the user's real
    app folders cannot be read from outside its process tree (WMI); until
    2026-11-14 it only printed "could not be read" and went on, which is
    exactly the MSIX case the check exists for.
- **Rejected:** moving or copying the user's databases (exactly what
  failed); an environment variable that redirects a normal build's data
  folder (one forgotten variable would put the user's data back in reach,
  and production would carry a test switch); checking that the page "looks
  empty" (an empty normal profile passes, and the user's data can still be
  touched by a later step); identifying the app by its window title or a
  first-match button.
- **Consequences:** every desktop test needs a separate build
  (`npm run build:test-profile`, about the time of a release build; the
  recorder build is one too). Packaged builds are unchanged. The tests no
  longer exercise the exact identifier and folders of a shipped build;
  `windows.ps1` and the Linux drivers still test single instance, tray,
  close and persistence, under the test identifier. Webview2 or WebKitGTK
  may still write outside the profile where they ignore the data folder
  they are given (not seen: the fingerprints of the user's folders were
  unchanged in every run so far).

## ADR-028: Release binaries are built with the build machine's paths remapped

Status: Accepted (2026-11-14). Code: `scripts/build-release.mjs`
(`npm run build:release`), `localPrefixes`/`localPathIn` and the
`--local-paths` mode in `scripts/check-release-binary.mjs` (also run by
Tauri's `beforeBundleCommand`), `.github/workflows/release-build.yml`.
How to build: [release.md](../development/release.md#building-a-release).

- **Context:** the release-candidate audit found 601 absolute paths such as
  `C:\Users\<name>\.cargo\registry\src\…` in the normal Windows release
  binary (746 `/home/<name>/.cargo/…` in the Linux one). They are panic
  locations (`file!()`, `#[track_caller]`) of crates.io dependencies,
  which rustc records with absolute paths; `strip = true` removes symbols,
  not these strings. They give away the builder's user name and folder
  layout, and differ between machines, so two builds of one commit differ.
- **Decision:** release builds go through `npm run build:release`, which
  runs `tauri build` with rustc's `--remap-path-prefix` for the home
  directory (`~`), RUSTUP_HOME (`rustup`), CARGO_HOME (`cargo`) and the
  checkout (`sotyware`), shortest first because rustc applies the last
  matching remap. The flags travel in `CARGO_ENCODED_RUSTFLAGS`, appended
  to what the caller set. After the build the binary is checked for those
  directories (either separator, any case). The bundling guard refuses to
  package a binary that names them, so a plain `tauri build` can no longer
  produce an installer with them. The wrapper refuses `--features`,
  `--target`, `--target-dir`, `--debug` and `--config`: it is for the
  normal release only.
- **Rejected:** Cargo's `trim-paths` profile option (what this wants, but
  still unstable in Cargo 1.99.1: "feature `trim-paths` is required"); a
  committed `.cargo/config.toml` with `[build] rustflags` (it cannot name a
  machine's own paths, and would change every debug and test build's
  flags and fingerprints); `RUSTFLAGS` documented as a manual step (one
  forgotten variable ships the paths again).
- **Consequences:** panic messages in release builds keep the crate,
  version and file (`cargo/registry/src/index.crates.io-…/tokio-1.54.1/src/…`)
  but no machine path. Debug, test, test-profile and recorder builds are
  unchanged and keep full paths. The remapped release build has its own
  Cargo fingerprints: switching between `npm run build:release` and
  `tauri build --no-bundle` in one target directory recompiles. A
  `[build] rustflags` in a Cargo config file is overridden while
  `build:release` runs. Strings that a dependency builds from
  `env!("CARGO_MANIFEST_DIR")` would not be remapped; the check after the
  build would refuse them (none found).

## ADR-029: Provider behaviour is a capability model with evidence levels

Status: Accepted (2026-11-15). Code: `src-tauri/src/cloud/provider.rs`
(`Capabilities`, `Support`, `Evidence`).

- **Context:** sotyware talks to every provider through one S3 adapter
  (ADR-016), but S3-compatible services differ in exactly the places where
  data safety depends on them: conditional writes (`If-None-Match: *`),
  copy preconditions (`x-amz-copy-source-if-match`), whether a delete
  reports a delete marker, version listing, `ListMultipartUploads`, whether
  user metadata survives a copy, presigned URLs, Object Lock. These
  assumptions were spread over code comments and documentation, and some
  were only ever seen against a local mock server.
- **Decision:** `ProviderProfile::capabilities` lists each behaviour as a
  `Support` value: `Yes(Evidence)`, `No(Evidence)` or `Unknown`, where
  `Evidence` is `Documented` (the provider's documentation says so),
  `VerifiedAtProvider` (an opt-in test against the real provider showed it;
  the date and test are in status.md), or `AssumedFromS3` (Amazon's
  documented behaviour, not checked at this provider). Code that depends on
  a behaviour asks the capability; a safety mechanism that can misbehave on
  an unsupported provider (sending `If-None-Match: *`) is used only on
  `Yes(_)`. Checks that are harmless when ignored (the copy precondition,
  verified afterwards by `HeadObject` anyway) keep being sent. A local mock
  server never counts as evidence for a real provider. The capabilities are
  returned by `list_cloud_providers` so the dashboard can say what a bucket
  does and does not guarantee.
- **Rejected:** probing providers at runtime (a failed probe write is itself
  a write, and "accepted the header" does not prove "enforced it");
  per-account capability overrides (users cannot know; wrong answers would
  remove safety checks).
- **Consequences:** behaviour differences are visible and testable in one
  place. Backblaze B2 and Hetzner keep conditional writes off until a run
  at the provider shows them enforced; the HEAD-then-write race stays
  documented for them.

## ADR-030: Remote and local side effects are journaled before they happen, and recovery inspects instead of repeating

Status: Accepted (2026-11-15). Code: `src-tauri/src/journal.rs`,
`storage.rs` (`JOURNAL_FILE_NAME`), hooks in `cloud/upload.rs`,
`cloud/download.rs`, `cloud/bulk_download.rs`, `cloud/operations.rs`;
recovery commands in `cloud/recovery.rs`; page `src/CloudRecovery.svelte`.

- **Context:** uploads, downloads and file operations keep their state in
  memory. A crash, power loss or kill leaves orphaned multipart parts
  (billed, invisible), unexplained copy-plus-original pairs from a move,
  partly applied deletes and hidden temporary files, and the app cannot say
  afterwards what happened.
- **Decision:** a separate SQLite database, `operations-journal.sqlite3`
  (own append-only migrations, same open/refuse rules as the others), gets
  an entry **before** each step that can create, change or remove remote
  objects or local files: an upload's intent (account, bucket, key, size,
  SHA-256 once hashed, local path — the database is local and never
  synced), its multipart upload id as soon as `CreateMultipartUpload`
  returns, its final outcome; a file operation's planned steps and each
  step's progress (copied, verified, source deleted, delete marker added);
  each download's temporary file and the several-item download's staging
  folder. Entries that reach a confirmed final state are removed. At
  startup nothing is sent: entries left over are shown in a **Recovery**
  view, classified from the journal alone, and each is resolved by an
  explicit, reviewed action that first **inspects** the remote state:
  an upload is checked by `HeadObject` (stored with the expected SHA-256 →
  confirmed complete; absent → nothing stored; other content → needs
  attention, never deleted); an open multipart id can be aborted (that
  exact id only); a move with copied-but-undeleted originals is explained
  with the kept originals' keys (finishing it is a normal reviewed delete in
  the browser); a partly applied delete is reported with what was deleted
  (delete markers are restorable). The only
  automatic cleanup is sotyware's own temporary files and staging folders
  recorded in the journal, matched by sotyware's partial-name pattern.
  Incomplete multipart uploads not in the journal (another device, an
  earlier version) can be listed (`ListMultipartUploads`) and aborted only
  one by one on explicit confirmation, because another device may still be
  uploading.
- **Rejected:** repeating interrupted operations automatically (could
  duplicate data or overwrite something written meanwhile); writing journal
  entries after the step (a crash between the step and the write would hide
  it); keeping the journal inside an existing database (separate schemas
  evolve independently, as for accounts and places).
- **Consequences:** one small write per upload, download and staging
  folder, and per phase of each operation item (SQLite on the blocking
  pool); a journal write failure on an open journal stops the transfer or
  operation before the step, because an unjournaled step could not be
  recovered. A journal that cannot be opened (damaged, newer schema) is left
  untouched like every other database: work goes on unrecorded and the page
  says so, so a damaged journal never blocks the user's storage. Recovery is
  evidence-based; a journal entry is a hint of what to inspect, not proof.
  Commands: `list_cloud_recovery`, `inspect_cloud_recovery`,
  `dismiss_cloud_recovery`, `list_cloud_incomplete_uploads`,
  `abort_cloud_incomplete_upload` (five, 43 in all).

## ADR-031: Backups are content-addressed blobs plus plain JSON snapshot manifests in an independent destination

Status: Accepted (2026-11-15), implemented the same day; how a snapshot
is dated and the run history is read is amended by
[ADR-051](#adr-051-a-new-snapshot-is-never-dated-before-the-newest-one-and-the-run-history-is-read-in-the-order-recorded).
Code:
`src-tauri/src/backup/`, `features/backup.rs`; page `src/Backup.svelte`;
tool `scripts/recovery/sotyware-restore.py`; design: [backup.md](backup.md);
recovery without sotyware: [docs/user/recovery.md](../user/recovery.md).

- **Context:** provider versioning is not a backup: one account, one key,
  one provider, one lifecycle policy. The user wants to keep files only in
  sotyware's storage and still survive deletion, corruption, credential
  compromise, provider failure and the loss of the computer.
- **Decision:** a backup job copies a source (account, bucket, prefix) into
  a destination (another account, ideally another provider; bucket;
  prefix) as **content-addressed blobs** (`blobs/sha256/<2 hex>/<sha256>`,
  each stored once, never overwritten, carrying `sotyware-sha256`) and one
  **snapshot manifest** per run (`snapshots/<UTC time>-<id>.json`: every
  key with size, SHA-256, source ETag, version id, modification time and
  content type). Unchanged objects (same size, ETag and modification time as
  in the previous snapshot) are not transferred again; identical content is
  stored once. Objects are streamed through a local spool file, hashed, and
  uploaded through `S3Store::upload` (verified by `HeadObject`). The
  manifest is the recovery manifest: plain JSON, no secrets, readable with
  any S3 tool. **Verification** (quick: every blob of the snapshot exists
  with its size and SHA-256 metadata; full: every blob downloaded and
  hashed) gates health: an unverified backup is never shown as healthy.
  **Retention** (keep last N, daily D, weekly W) runs only after the newest
  snapshot is verified, re-reads every manifest from the destination before
  deleting a blob, deletes only blobs no remaining manifest references, and
  is skipped when the newest snapshot is **suspicious** (its change or
  deletion ratio exceeds the job's threshold, default 30 %; counted by
  content after the transfers). Restores go to
  a local folder or a bucket prefix, never overwrite, and verify every file
  against the manifest's SHA-256. Schedules run from the `backup-scheduler`
  built-in feature; one backup task at a time, in its own slot; quitting
  cancels. Manifests live under `snapshots/<job>/`; retention keeps
  unreferenced blobs younger than the oldest remaining manifest minus 24 h
  (another device may be running the same job). Nine commands (52 in all).
  A standalone, stdlib-only Python tool restores a snapshot without
  sotyware and is tested against the test server in CI. The
  destination's Object Lock configuration is read and shown as it is;
  "immutable" is said only for default retention in compliance mode.
- **Rejected:** restic (an extra binary and repository format the user
  cannot read without it; its encryption makes recovery depend on the
  restic password); mirroring keys one-to-one (no history, a deletion or
  corruption propagates); provider-side replication (single provider,
  not available across providers); encrypting blobs (recovery would depend
  on a key; the destination's access control protects them instead, see
  the threat model).
- **Consequences:** history and deduplication at the cost of a spool file
  as large as the largest object; restores need the manifest plus blobs
  (both plain objects). A key without delete permission works for backups
  (retention then reports what it could not prune).

## ADR-032: sotyware accounts are a separate service; synced configuration is end-to-end encrypted with a recovery key and device keys

Status: Accepted (2026-11-15). Code: `server/` (account service),
`src-tauri/src/account/` (client, vault crypto, sync); page
`src/Account.svelte`; design and threat model: [accounts.md](accounts.md),
[threat-model.md](threat-model.md).

- **Context:** the user wants to sign in on another computer and find their
  storage accounts there, without re-entering keys, and without the service
  being able to read those keys. No backend exists.
- **Decision:**
  - **Service:** a small Rust HTTP service (axum, SQLite with append-only
    migrations, versioned API `/v1`), independent of any cloud provider
    credential; it never has bucket access. Passwords hashed with Argon2id
    (memory-hard parameters recorded in the code); opaque random tokens
    (access 15 min, refresh 30 days, rotated on every use, reuse revokes the
    whole session family), stored only as SHA-256 hashes; rate limits per IP
    and per account with progressive lockout; responses that do not reveal
    whether an email is registered; audit events without secrets; online
    database backups with a tested restore. Email delivery (verification,
    reset) goes through a mailer interface; the development mailer writes to
    a local outbox; SMTP is an external gate.
  - **Vault:** the client generates a random 256-bit **account key**. The
    synced configuration (storage accounts with their credentials,
    favorites, backup jobs, preferences, the trusted device list) is one
    JSON document encrypted with XChaCha20-Poly1305 under it (versioned
    envelope; AAD binds account id, key id and format version). The account
    key is stored at the server only **wrapped**: under a key derived with
    HKDF-SHA256 from a 256-bit **recovery key** shown once to the user and
    verified by retyping, and as an X25519 sealed box to each enrolled
    device's public key. Device private keys stay in the OS credential
    store. The password never derives any vault key.
  - **Enrollment:** a newly signed-in device has no vault access until the
    user enters the recovery key on it or approves it from an enrolled
    device after comparing a fingerprint of the new device's public key
    shown on both screens. Revoking a device ends its sessions, deletes its
    wrap and prompts key rotation (new account key, vault re-encrypted,
    re-wrapped to the remaining trusted devices listed inside the vault and
    to the recovery key).
  - **Sync:** optimistic concurrency on the vault revision (`If-Match`);
    a stale write gets 409 and the client merges three-way per record (base
    = the last synced vault, kept locally as ciphertext); a record changed on
    both sides keeps the remote value and stores the local one as a visible
    conflict copy; deletions are tombstones. Devices refuse a vault older
    than the newest revision they have seen. Local paths, temporary state,
    SQLite internals and running operations are never synced.
  - **Optional:** without an account nothing changes for local-only users.
  - **Implementation (2026-11-15):** a key proof (one-way HKDF of the
    account key, stored hashed) gates every vault write, device wrap,
    approval and recovery-wrap change; key rotation is one atomic
    service operation (`/v1/keys/rotate`); the client uses `reqwest` with
    rustls on ring and the OS roots, no redirects, HTTPS only (loopback
    HTTP for development); account secrets live in the OS credential
    store under their own entry prefix; no production service is
    configured (`PRODUCTION_SERVER = None`). 20 commands (72 in all; 77
    with the update commands of ADR-033).
- **Rejected:** password-derived vault keys (a weak or reused password would
  expose every credential to whoever obtains the server data); server-side
  key escrow (a backdoor); a third-party identity provider (adds an external
  dependency and data processor; can be added later in front of the same
  API); JWT access tokens (opaque hashed tokens are revocable and need no
  signing key management).
- **Consequences:** losing the recovery key and every enrolled device makes
  the vault unrecoverable by design; storage data is unaffected and keys can
  be re-entered. Production use needs hosting, TLS, SMTP and server backups
  (external gates); the service is tested locally only.

## ADR-033: Updates use tauri-plugin-updater behind a separately signed manifest, installed only on the user's click

Status: Accepted (2026-11-15), implemented the same day. Its update source
(a hosted `sotyware-update.json` served without redirects, `PRODUCTION`)
and the "no restart from inside" rule are superseded by
[ADR-036](#adr-036-updates-come-from-the-latest-github-release-latestjson-signed-and-verified-as-in-adr-033);
everything else stands. Code:
`src-tauri/src/updates.rs`, feature `src-tauri/src/features/updates.rs`,
page `src/Updates.svelte`, release tooling `scripts/update-manifest.mjs`;
design: [updates.md](updates.md).

- **Context:** releases should reach users without manual reinstalls, but an
  update channel is the most powerful attack path into every installation.
- **Decision:** use the maintained `tauri-plugin-updater` (Tauri 2), driven
  from Rust only (no frontend `updater:` permission; the page uses
  sotyware's own commands). Its artifacts are minisign-signed by the release
  process; the public key is compiled in. In addition, sotyware fetches a
  **signed manifest** (`sotyware-update.json` + `.sig`, signed with the same
  minisign key) and checks, before involving the updater: the signature,
  the channel, a version strictly newer than the running one and not lower
  than the highest version this installation was ever offered (stored
  locally), and that the updater's own view of the release (version, URL,
  signature) equals the signed manifest. After download, the artifact's
  SHA-256 must equal the manifest's before `install`. Windows updates use the
  NSIS artifact for NSIS installations and the MSI for MSI installations.
  Checks run at startup and every 24 h (one timer), and on request;
  installing needs the user's click and is refused while a transfer, file
  operation or backup runs. Release builds without a configured production
  public key and endpoint report updates as not configured.
- **Rejected:** a custom installer replacement (re-implements what Tauri
  maintains); trusting the plugin's unsigned `latest.json` alone (a
  tampered manifest could point a higher version number at an older signed
  artifact); silent automatic installation (restarts during transfers).
- **Consequences:** two signatures per release (artifact and manifest),
  both made by the official `tauri signer sign --app-version` (it handles
  Tauri's encrypted key format and binds the version) and checked by
  `scripts/update-manifest.mjs`, which writes the manifest only from
  verified installers. No production key exists yet: the mechanism is
  tested with keys generated in the tests and a fixture signed once by the
  real Tauri CLI with a throwaway key (its private half deleted). New
  dependencies: `tauri-plugin-updater` (rustls without a provider: sotyware
  passes its own ring-based TLS configuration), `minisign-verify` (the
  manifest signature; already used by the plugin), `semver`.
- **Implementation notes (2026-11-15):** the verified manifest is handed to
  the plugin with `Updater::restore_update` (no second fetch; it forces the
  signed-version check); `UpdaterBuilder::build` insists on an endpoint, so
  a reserved `https://plugin-endpoint.invalid/` is configured and never
  fetched. The automatic checks are the built-in feature `update-check`
  (default on), so a user can stop sotyware from contacting the update
  server by itself. On Windows the plugin ends the process after starting
  the installer; sotyware runs `release_resources` (the same cleanup as
  `RunEvent::Exit`) in the plugin's `on_before_exit` hook. Off Windows the
  plugin returns after installing and sotyware does not restart itself (a
  restart would meet its own single-instance lock). Manifests carry no
  generic `windows-x86_64` entry, so a build without an installer marker is
  offered nothing.

## ADR-034: On Windows the linker embeds the Common Controls manifest into every binary, test binaries included

Status: Accepted (2026-11-15). Code: `src-tauri/build.rs`
(`embed_windows_manifest`), `src-tauri/windows-app-manifest.xml`.

- **Context:** a Windows program that imports `TaskDialogIndirect` or the
  window-subclass functions needs Common Controls v6, which Windows loads
  only for a program whose manifest asks for it; without one the loader
  stops it with `STATUS_ENTRYPOINT_NOT_FOUND` before `main`. `tauri-build`
  puts that manifest into the app binary as a resource, but not into test
  binaries. Since the update tests build a Tauri app on the mock runtime
  (ADR-033), the unit-test binary links that code too, and on native
  Windows 11 it did not start (found 2026-11-15, before anything was
  pushed).
- **Decision:** for Windows MSVC targets `build.rs` gives `tauri-build`
  `WindowsAttributes::new_without_app_manifest()` and passes the linker
  `/MANIFEST:EMBED /MANIFESTINPUT:windows-app-manifest.xml`, a copy of
  `tauri-build`'s own default manifest. This is the approach Tauri
  documents for testing on Windows.
- **Rejected:** skipping the mock-runtime tests on Windows (Windows is the
  release platform; those tests matter most there); moving them to an
  integration test (they need crate-private items).
- **Consequences:** the app binary's manifest is unchanged in content (one
  manifest, resource ID 1, checked on a native Windows debug build; icons
  and version resource as before). A change of `tauri-build`'s default
  manifest must be copied by hand.

## ADR-035: The dashboard is a desktop shell with a sidebar on one token-based design system

Status: Accepted (2026-11-15). Code: `src/App.svelte`, `src/Sidebar.svelte`,
`src/Overview.svelte`, `src/Settings.svelte`, `src/styles/tokens.css`,
`src/styles/base.css`, `src/theme.ts`, `src/Icon.svelte`,
`src/updatesModel.svelte.ts`; design: [frontend.md](frontend.md).

- **Context:** the dashboard grew from one section to five (Overview, Cloud
  Storage, Backups, Account, update settings) inside a 36rem centred column
  with tab-like links. Every component styled itself with its own
  hard-coded colours and its own `prefers-color-scheme` block, so the same
  meaning (an error, a notice, a primary action) looked different on each
  page, and a theme chosen by the user could not override the system's.
  The file browser, the densest page, had the same narrow column.
- **Decision:** one shell: a sidebar (sections, the storage accounts as
  direct links to their buckets, Account and Settings at the bottom) and a
  main area whose pages share a header pattern; list and form pages keep a
  56rem reading width, the bucket browser uses the full width. A narrow
  window turns the sidebar into an overlay. All colours, sizes, radii,
  shadows and durations are CSS custom properties in `tokens.css`, with a
  light and a dark palette; `base.css` styles the elements and a small
  shared vocabulary (`.callout`, `.badge`, `.card`, `.empty`, button
  variants, …). Components keep layout-only styles and never a colour
  literal. The theme is System, Light or Dark, chosen in Settings ›
  Appearance: stored in the webview's `localStorage` (a per-device display
  preference, read synchronously before the first paint), applied as
  `data-theme` on `<html>`, and mirrored to the native window with
  `setTheme` (title bar), which needs the one new permission
  `core:window:allow-set-theme`. Features and About & updates move into
  Settings; one update notification appears in the shell. Icons are an
  in-repo set of line drawings (`Icon.svelte`), no icon font or package.
  The update state is one `UpdatesModel` per window (`.svelte.ts` runes),
  shared by the notification and the settings panel. Keyboard: Ctrl/⌘+1–3
  switch sections, Ctrl/⌘+, opens Settings, Ctrl/⌘+F searches a bucket,
  ⌘⌫ deletes on a Mac; page titles take focus on navigation.
- **Rejected:** a component library or CSS framework (a dependency and a
  second design language for a small app); a router (navigation stays
  local state, ADR-001); storing the theme in SQLite through a new command
  (an asynchronous read flashes the wrong theme at startup, and the choice
  is a per-device convenience with no security meaning); a custom title
  bar (native decorations keep each platform's own window controls).
- **Consequences:** every visual change is a token or a vocabulary class.
  Accessible names the desktop drivers use stayed (Open bucket, Check
  connection, Upload files…), with deliberate exceptions recorded in
  [frontend.md](frontend.md#names-the-tests-rely-on): "← Back to accounts"
  became "Back to accounts", folder rows lost their 📁 emoji (an icon now),
  and the features moved to Settings › Features. A theme saved in
  `localStorage` lives in the webview data folder (the test profile's, in
  test builds) and is lost with it; then the system theme is used.

## ADR-036: Updates come from the latest GitHub release (`latest.json`), signed and verified as in ADR-033

Status: Accepted (2026-11-15). Supersedes ADR-033's update source. Where
the releases live: [ADR-038](#adr-038-releases-are-published-to-a-separate-public-repository-casualsotysotyware-releases)
moved them to a separate public repository, and
[ADR-039](#adr-039-releases-are-published-in-the-public-source-repository-with-github_token-signing-credentials-live-in-protected-environments)
brought them back to this repository once it was made public. Code:
`src-tauri/src/updates.rs`, `src-tauri/update-key.pub`,
`scripts/update-manifest.mjs`, `.github/workflows/release.yml`; design:
[updates.md](updates.md), procedure:
[release.md](../development/release.md#publishing-a-release).

- **Context:** ADR-033 needed a hosted update server (a domain, hosting,
  TLS) that does not exist. GitHub Releases already stores the installers;
  its `releases/latest/download/<asset>` URL always redirects to the asset
  of the release marked latest (never a draft or a pre-release).
- **Decision:** every release carries `latest.json`, the manifest of
  ADR-033 (the updater plugin's static format plus `format`, `channel`
  and per-platform `sha256`), and `latest.json.sig`, its minisign signature
  by the release key. sotyware fetches both from
  `https://github.com/casualsoty/sotyware/releases/latest/download/`
  (`MANIFEST_URL`), following at most five redirects and each only to
  HTTPS (loopback HTTP only in test builds); a signature that does not
  match is fetched once more (a release published between the two
  requests). All of ADR-033's checks stay: signature first, channel,
  version floor against replays, an HTTPS URL, a signature and a SHA-256
  per package, the plugin handed exactly the verified JSON, the package's
  signature and signed version, the SHA-256 before installing, installation
  only on the user's click and only while nothing runs. Platform entries
  now cover `windows-x86_64-{nsis,msi}`, `darwin-{aarch64,x86_64}-app` and
  `linux-x86_64-{appimage,deb,rpm}`. The public key is a file in the
  repository, `src-tauri/update-key.pub`, compiled in; while it holds no
  key, release builds report updates as not set up. On macOS and Linux the
  plugin replaces the app in place; sotyware then offers **Restart now**,
  which uses `AppHandle::request_restart` (the normal exit, so
  `release_resources` runs and the single-instance lock is released before
  the new process starts); Windows' installer still restarts sotyware
  itself. New command `restart_after_update` (refused unless this process
  installed an update and nothing runs). Status and failures carry a kind
  (`network`, `signature`, `integrity`, `replay`, `platform`, `malformed`,
  `installer`, `busy`) so the page words them without parsing text.
  Releases are made only by `release.yml`: version and tag checked, the
  signing secret checked against the committed public key, CI on the
  tagged commit, Windows, Linux and both macOS builds, then one job, the
  only one with the signing key, signs every updater artifact and
  `latest.json` with `tauri signer sign --app-version`, verifies all of it
  with the public key alone, uploads to a draft, publishes it as a
  pre-release, downloads every file through its public URL and verifies it
  again, and only then marks it latest. A manifest names exactly the
  platforms built in that run (macOS only when signed and notarized).
- **Rejected:** trusting GitHub as the authority (a compromised account or
  token could publish anything; the release key is the authority, kept out
  of every build job); the plugin's own endpoint fetch with an unsigned
  `latest.json` (ADR-033's reasons stand); a pinned host allow-list for the
  redirects (GitHub has changed its asset host before; the signature, not
  the host, decides); universal macOS binaries (ADR-037).
- **Consequences:** **the repository's releases must be public**: GitHub
  serves release assets of a private repository only to signed-in clients,
  so with the repository private today no installation could download
  `latest.json`, and `release.yml` refuses to publish (a dry run still
  works). No installation exists yet (0.1.0 was never released and had
  updates switched off), so nothing migrates; the first release with a key
  in `update-key.pub` is the first that can be updated, and every later
  key change needs the rotation procedure in
  [release.md](../development/release.md#update-signing-key). Losing the
  private key strands every installation on its version.

## ADR-037: macOS is a supported build target: Keychain, a menu bar, separate Apple Silicon and Intel builds

Status: Accepted (2026-11-15). Code: `src-tauri/Cargo.toml`
(`apple-native-keyring-store`, `security-framework`),
`src-tauri/src/cloud/keyring.rs`, `src-tauri/src/app_menu.rs`,
`src-tauri/src/lib.rs` (`RunEvent::Reopen`), `src-tauri/tauri.conf.json`
(`bundle.macOS`), `.github/workflows/macos.yml`; guide:
[macos.md](../development/macos.md).

- **Context:** sotyware should run on Macs too. Its code already avoided
  OS-specific paths except the credential store (Windows and Linux only),
  and a Mac app without a menu bar gets no ⌘C/⌘V in its webview and no
  standard Quit.
- **Decision:** credentials go to the user's login keychain through
  `apple-native-keyring-store` (feature `keychain`: the legacy keychain,
  which needs neither a provisioning profile nor an entitlement), with the
  same service and account names as on the other systems; the Security
  framework's `OSStatus` codes sort errors (a dismissed prompt or a locked
  keychain is "refused", no keychain is "unavailable"), as the Secret
  Service's are sorted on Linux. A menu bar (`app_menu.rs`): the
  application menu (About, Services, Hide, Hide Others, Show All, **Quit
  sotyware** ⌘Q through `AppControl::quit`, the same path as the tray's
  Quit), Edit (undo, redo, cut, copy, paste, select all) and Window
  (minimize, zoom, close ⌘W, which hides as every close does). A click on
  the Dock icon shows the dashboard (`RunEvent::Reopen`). macOS is always
  tray mode (a menu bar icon); terminations from outside (Dock Quit,
  logout) go straight to `RunEvent::Exit`, so cleanup runs and nothing
  blocks the logout. Builds: one per architecture, each on its own hosted
  runner (`macos-15` for Apple Silicon, `macos-15-intel` for Intel), so
  each is tested natively; minimum macOS 10.15. Signing (Developer ID,
  hardened runtime) and notarization happen in CI only when the Apple
  secrets exist; without them the build is an unsigned development build
  and is left out of releases.
- **Rejected:** a universal binary (twice the download for every user and
  only the native half tested on a runner); the data-protection keychain
  (needs an entitlement and a provisioning profile); Tauri's default macOS
  menu (its Quit would bypass `AppControl::quit`); hiding the Dock icon
  (an `Accessory` app has no menu bar while its window is open).
- **Consequences:** macOS code is compiled and tested only on GitHub's
  macOS runners: the development machine has no Mac, so no build has run
  on real Mac hardware or been seen on screen; signing and notarization
  are untested until a Developer ID certificate exists. An unsigned build's
  keychain items ask for permission again after every rebuild (the
  keychain ties access to the binary's signature). The menu bar icon is the
  coloured app icon, not a monochrome template image. New dependencies:
  `apple-native-keyring-store` 1.0.2 (macOS only); `security-framework`
  3.7.0 was already in the tree.

## ADR-038: Releases are published to a separate public repository (`casualsoty/sotyware-releases`)

Status: Superseded by
[ADR-039](#adr-039-releases-are-published-in-the-public-source-repository-with-github_token-signing-credentials-live-in-protected-environments)
(2026-11-15): the maintainer made the source repository public, so releases are published
there and the release repository, its token and its checks were removed.
`check-key` and the release-key guards stay. Its statement that environment
secrets can never reach a reusable workflow was wrong: a caller cannot pass
them, but a called job that names an environment receives that
environment's secrets. Was: Accepted (2026-11-15), superseding ADR-036 in
one point: where the releases live.
Code (then): `src-tauri/src/updates.rs` (`release_repository!`,
`RELEASE_REPOSITORY`, `MANIFEST_URL`), `.github/workflows/release.yml`,
`scripts/update-manifest.mjs` (`release-repository`, `check-key`);
procedure: the "public release repository" section of release.md, removed
with ADR-039.

- **Context:** ADR-036 takes updates from the latest GitHub release, which
  installations must download without signing in. The source repository
  is private and stays private, and GitHub serves a private repository's
  release assets only to signed-in clients.
- **Decision:** releases are published to the public repository
  `casualsoty/sotyware-releases`, which holds distribution files and
  release metadata only: per release the installers, their minisign
  signatures, `latest.json`, `latest.json.sig` and `SHA256SUMS`, and on its
  default branch nothing but a README, a licence or similar notes. The
  installed app fetches
  `https://github.com/casualsoty/sotyware-releases/releases/latest/download/latest.json`
  (+ `.sig`) anonymously; the manifest's package URLs point into that
  repository's tag folder. The repository is written in one place, the
  `release_repository!` macro in `updates.rs`, from which `RELEASE_REPOSITORY`
  and `MANIFEST_URL` are built; `release.yml` reads it from there
  (`update-manifest.mjs release-repository`) and refuses it if it is the
  source repository itself, is not public, or holds anything besides those
  notes on its default branch (a release also carries GitHub's "Source
  code" archives of that branch). Builds, tests and signing stay in the
  private source repository; only the publish job writes to the release
  repository, with a fine-grained token (`SOTYWARE_RELEASES_TOKEN`:
  Contents read and write on that repository only) given to exactly the
  steps that call `gh release`; `GITHUB_TOKEN` stays read-only. The release
  tag is created in the release repository, on its default branch, when the
  draft is published; the source tag keeps its signature in the source
  repository. Signature verification is unchanged (ADR-033, ADR-036): the
  release key, not the repository, is the authority. The release key file
  is checked so the signing fixtures' throwaway keys (test-only) and a
  pasted private key can never become the release key
  (`update-manifest.mjs check-key` in `test:headless` and `release.yml`, and
  a Rust test).
- **Rejected:** making the source repository public (decided against by
  the maintainer); another host for the files (a domain, TLS and hosting
  again, ADR-036's reason); GitHub Pages in the release repository (one
  more publishing path and a branch with content; release assets suffice);
  `GITHUB_TOKEN` (it cannot write to another repository); a classic
  personal token (it would reach every repository of the account).
- **Consequences:** the maintainer creates the release repository once
  (public, initialised with a README) and a fine-grained token for it,
  which expires and must be renewed. A compromised token can publish to
  the release repository but cannot sign: installations refuse anything
  not signed by the release key, and the version floor refuses replays. The
  release notes (the source tag's message) become public. Moving releases
  to another repository later means a release built with the new
  `release_repository!` published at the old place first, since
  installations follow only the URL compiled into them.

## ADR-039: Releases are published in the public source repository with `GITHUB_TOKEN`; signing credentials live in protected environments

Status: Accepted (2026-11-15). Supersedes
[ADR-038](#adr-038-releases-are-published-to-a-separate-public-repository-casualsotysotyware-releases).
Code: `src-tauri/src/updates.rs` (`release_repository!`,
`RELEASE_REPOSITORY`, `MANIFEST_URL`), `.github/workflows/release.yml`,
`.github/workflows/macos.yml`, `scripts/release-assemble.sh`,
`scripts/update-manifest.mjs` (`release-repository --expect`,
`check-key`); procedure:
[release.md](../development/release.md#github-releases).

- **Context:** the maintainer made `casualsoty/sotyware` public on
  2026-11-15. That removes ADR-038's reason for a second repository: GitHub
  serves a public repository's release assets to anyone, without signing
  in. Being public also changes what GitHub offers the repository (standard
  hosted runners, macOS included, cost nothing; environments with
  deployment restrictions and required reviewers exist on GitHub Free) and
  who can start workflows (anyone can open a pull request from a fork).
- **Decision:**
  - Releases are published on GitHub Releases of `casualsoty/sotyware`.
    Installations fetch
    `https://github.com/casualsoty/sotyware/releases/latest/download/latest.json`
    (+ `.sig`); package URLs point at the release's tag folder.
    `release_repository!` names this repository, and `release.yml` refuses
    to publish unless it equals `GITHUB_REPOSITORY` (a fork's or a renamed
    repository's release would reach no installation).
  - Publishing uses the workflow's own `GITHUB_TOKEN`: `contents: write`
    only in the publish job, and only in the steps that call the API;
    read-only everywhere else. No personal token or app. The draft is
    created with `--verify-tag` on the pushed tag. Before it is published
    the job checks that the tag still names the commit every job built,
    compares the uploaded names and sizes and downloads the files back with
    the token; published as a pre-release, every file is downloaded again
    anonymously over HTTPS and verified with the committed public key; only
    then is the release marked latest (`prerelease=false`,
    `make_latest=true`; the pre-release is published with
    `make_latest=false`). After a failed or cancelled run the draft this
    run created is deleted (never one the job found when it started; not
    after a force-cancel or a lost runner, which skip that step); a
    published pre-release is left for the maintainer, and a failure after
    the promotion request leaves a full release that GitHub was asked to
    make the latest. Every step finds the release by its tag name, so a
    second release of the tag made during the run, which takes write
    access, can be the one a later step acts on
    ([limitations](../status/limitations.md#updates-adr-033-adr-036-adr-039)).
  - The update signing key (`TAURI_SIGNING_PRIVATE_KEY`, `…_PASSWORD`) is a
    secret of the environment `release`, which admits only `v*` tags
    (recommended: a required reviewer, administrators not bypassing). Only
    the publish job names that environment and only its signing step
    receives the key; that job installs dependencies with
    `--ignore-scripts` and restores no cache. `prepare` refuses a real
    release unless the environment exists and admits exactly the tag rule
    `v*`, and while
    the key (or an Apple credential) is a repository or organisation
    secret, which every workflow run could read.
  - The Apple credentials move from repository secrets to the environment
    `macos-signing` (`main` and `v*` tags), named only by `macos.yml`'s new
    `package` job; its `test` job never has a secret.
  - A dry run (the default for a manual run, now allowed on any branch)
    never touches the release key or the `release` environment: the job
    `rehearse` signs with a throwaway key made in the run, so every
    platform and the whole manifest chain can be rehearsed before the key,
    the `release` environment or a tag exist. `macos-signing` must exist
    first: the macOS package job runs in it, and GitHub creates a missing
    environment that a running job names, without protection (a skipped
    job, such as `publish` in a dry run, creates none). Signing and
    checking are one script, `scripts/release-assemble.sh`, shared by
    `rehearse` and `publish` and tested with the real Tauri CLI.
  - `macos.yml` runs like `ci.yml`, on every pull request to and push to
    `main`, on both architectures natively (`macos-15`, `macos-15-intel`;
    each job checks it is not translated by Rosetta and that rustc's host
    is the expected one). Release builds there restore no cache.
  - Unchanged from ADR-036 and ADR-038: signature verification and the
    version floor, `check-key` refusing fixture and private keys,
    draft → pre-release → latest, one release at a time, unsigned Windows
    installers only with `SOTYWARE_ALLOW_UNSIGNED_WINDOWS=true`, macOS only
    when both builds are signed and notarized.
- **Rejected:** keeping the separate release repository (a second
  repository and a long-lived token that expires and can leak, for a reason
  that no longer exists); a personal access token or a GitHub App for
  publishing (`GITHUB_TOKEN` can publish the repository's own releases);
  repository secrets for the signing key (readable by every workflow run,
  including one on any branch a collaborator pushes); the real key in dry
  runs (more exposure, and the publish job checks the key against
  `update-key.pub` before signing anyway); `pull_request_target` or
  `workflow_run` triggers (they run with secrets or a write token next to
  code from a fork); an environment chosen by an expression (whether an
  empty name means "no environment" is not documented, and a placeholder
  environment would be created unprotected); building the Intel Mac
  package on Apple Silicon (its tests would not run natively).
- **Consequences:** the source code and the release notes are public, and
  every release also carries GitHub's "Source code" archives of the tagged
  commit. The maintainer configures, once, the two environments, a tag
  ruleset for `v*` and the repository's Actions settings
  ([release.md](../development/release.md#repository-settings)); all of
  them exist since 2026-11-15, and `release` holds the signing key. A
  publish job's token can publish files, but installations
  refuse anything the release key did not sign, and the version floor
  refuses replays. Whoever can push a `v*` tag can start a release; the tag
  ruleset and the environment's reviewer decide whether it reaches the
  key. macOS CI time is free but slow (two Mac jobs per pull request). Intel
  Mac builds end when GitHub retires its last Intel image (announced for
  2027).

## ADR-040: On Windows the dashboard draws its own title bar; the window opens at half the primary work area and remembers its place

Status: Accepted (2026-11-15). Code: `src-tauri/src/title_bar.rs`,
`src-tauri/src/window_state.rs`, `storage.rs` (`window-state.sqlite3`),
`lib.rs` (`setup`, `on_window_event`, `show_dashboard`,
`release_resources`), `src/TitleBar.svelte`, `src/App.svelte`;
details: [frontend.md](frontend.md#title-bar-windows),
[lifecycle.md](lifecycle.md#placement-and-chrome).

- **Context:** on Windows the system title bar sat above the dashboard as a
  separate strip in the system's colours. The window opened at a fixed
  1120 × 760, wherever Windows put it, and forgot any size or place the
  user chose. Tauri 2.12 supports an undecorated window with a page-drawn
  title bar (`decorations: false`, `data-tauri-drag-region`, the window
  API) and keeps native behaviour for it on Windows: `tauri-runtime-wry`
  attaches a resize border (a child window on the top edge, the DWM frame
  elsewhere), the DWM shadow gives Windows 11's rounded corners, and tao
  keeps `WS_CAPTION`, `WS_SYSMENU`, `WS_SIZEBOX` and the maximize and
  minimize boxes, hiding only the frame. There is no native "window
  controls overlay" in Tauri for Windows.
- **Decision:**
  - The dashboard is created hidden (`visible: false`). In `setup`, after
    the mode is known (never after a fatal tray error), Windows first gets
    the runtime capability `window-controls` (start dragging, the drag
    region's double-click toggle, minimize, toggle maximize, is maximized,
    close), and only then loses its decorations, so an undecorated window
    always has controls; a failure keeps the native title bar. The page
    asks `isDecorated()` (a read-only permission in the static capability)
    and draws `TitleBar.svelte` only for an undecorated window: the name,
    a drag region over everything that is not a control (double click
    maximizes or restores), and Windows 11-style Minimize, Maximize/Restore
    and Close buttons in the design system's tokens (Close in the system's
    red). Close sends the same close request as Alt+F4, which Rust turns
    into hiding in tray mode (ADR-002). macOS and Linux keep their native
    title bars.
  - Placement (`window_state`): with nothing saved, half the width and
    half the height of the primary monitor's work area, at least 900 × 540
    logical pixels (`DEFAULT_MIN`: half of a 1366 or 1280 px wide screen
    would fall below the 760 px breakpoint and collapse the sidebar into an
    overlay; a first run of the virtual-display test showed exactly that)
    and at most the work area, centred; on 1920 × 1080 that is 960 × 540.
    The window can still be resized down to 640 × 480. Otherwise the
    saved normal bounds (outer position, inner size, physical pixels) and
    maximized state, restored on the monitor they overlap most, rescaled
    when that monitor's scaling changed, and moved (and shrunk if needed)
    to lie fully inside its work area; bounds on no connected monitor give
    the default. Showing a hidden dashboard first moves it back onto a
    connected monitor if it lies on none. The geometry is pure functions,
    unit-tested.
  - The bounds are tracked in memory from the window's Moved and Resized
    events (not while minimized, hidden or maximized) and written to
    `window-state.sqlite3` when the window is hidden or loses focus (off
    the event loop) and at exit. Its own database file, so an older
    sotyware, which never opens it, meets no unknown schema.
- **Consequences:** one cohesive window on Windows with native moving,
  snapping, resizing and keyboard behaviour. The Snap Layouts flyout that
  Windows 11 shows when hovering a native maximize button does not appear
  (Win+Z still opens it). On Windows 10 an undecorated window with a shadow
  has a 1 px border (Windows 10 is not supported). The page's title bar is
  covered by unit tests and by checks in `tests/desktop/windows.ps1` that
  have not run yet (no native Windows build in this session); a person's
  visual check on Windows 11 is still to do. A placement change during a
  drag is written only once the window is hidden, loses focus or sotyware
  quits: a crash loses it. Wayland compositors do not let a client choose
  its position.

## ADR-041: Storage usage is measured by listing; costs are estimates from versioned price lists; "snapshots" of a bucket are sotyware's backup snapshots

Status: Accepted (2026-11-15). Code: `src-tauri/src/cloud/usage.rs`,
`src-tauri/src/cloud/pricing.rs`, `src-tauri/pricing/*.json`,
`cloud/s3/manage.rs` (`usage_versions_page`, `list_parts_page`),
`storage.rs` (`storage-usage.sqlite3`), `backup/engine.rs`
(`delete_snapshot`, the shared `delete_chosen`), `backup/mod.rs`
(`start_delete_snapshot`, `backup_snapshot_details`), `src/CloudUsage.svelte`,
`src/CloudSnapshots.svelte`, `src/CloudBrowser.svelte` (tabs); details:
[cloud-storage.md](cloud-storage.md#storage-usage-and-cost-estimates),
[cloud-storage.md](cloud-storage.md#snapshots-and-backups-of-a-bucket),
[backup.md](backup.md#deleting-a-snapshot).

- **Context:** users want to see how much each bucket stores and costs, and
  to manage "Backblaze B2 snapshots" from sotyware. Read on 2026-11-15 from
  Backblaze's and Hetzner's official pages: no API reports a bucket's size
  or the account's bill (`b2_list_buckets` has no size field; Hetzner shows
  bucket statistics in its console only); Backblaze snapshots are ZIP files
  created, downloaded and deleted only in the web console, kept in a
  read-only `b2-snapshot-…` bucket, with statuses shown only there; no API
  creates or lists them. The 2026-11-11 proposal for a cost estimator
  ([cloud-storage.md](cloud-storage.md#storage-usage-and-cost-estimates))
  required prices as data with their source and date.
- **Decision:**
  - **Usage** is measured on request, read-only: every version and delete
    marker (`ListObjectVersions`, falling back to the current objects with
    `ListObjectsV2` where versions cannot be listed, and saying so), and
    unfinished multipart uploads with their stored parts (`ListParts`, up
    to 100 uploads). One measurement at a time in its own slot, progress on
    a per-call channel, cancellable, at most 20,000 pages (then marked
    incomplete). Results go to `storage-usage.sqlite3` (newest 100 per
    account): the history is sotyware's own measurements.
  - **Prices** are one JSON file per provider in `src-tauri/pricing/`
    (format `sotyware-pricing` v1: currency, taxes excluded, `checkedOn`,
    https sources, the provider's own units), compiled in and validated by
    tests. A provider without a file gets usage and no estimate.
  - **Estimates** are computed in Rust for 30 days per provider account
    (Backblaze: buckets of one region; Hetzner: all buckets, one base fee),
    as components (base price, storage, downloads at the amount the user
    states, API calls) with the assumptions written out, in the provider's
    currency, never summed across currencies, and labelled an estimate,
    not a bill. No value is presented as billing data.
  - **Snapshots:** the bucket view's "Snapshots & backups" tab explains
    Backblaze's console snapshots without pretending to manage them, and
    manages sotyware's backup snapshots (ADR-031) of the bucket: list,
    details from the manifest, Back up now, Verify, and a new deletion of
    one chosen snapshot behind a typed confirmation, run as the backup
    task `delete-snapshot`. It reuses retention's deletion: every manifest
    is read first, the chosen manifest is deleted, then only blobs no
    remaining manifest references and older than a day before the oldest
    remaining one. Health ignores a deleted snapshot.
- **Consequences:** five new commands (83 in all), two new database files
  in the test-profile handshake. A measurement of a large bucket takes
  minutes and one listing request per 1,000 entries (free at both
  providers today). The estimate misses what sotyware cannot see:
  downloads by other programs (stated by the user), Hetzner's billed
  metadata, prices of contracts, VAT. Price files must be updated by hand
  when providers change prices (the tests pin the figures read on
  2026-11-15). Deleting a snapshot is destructive at the destination; a
  versioned destination keeps the data until its lifecycle rules remove
  it.

## ADR-042: An enrolled device syncs its vault automatically on events, never on a timer

Status: Accepted (2026-11-15). Code: `src/accountSync.svelte.ts`,
`src/App.svelte`, `src/Sidebar.svelte`, `src/CloudStorage.svelte`
(`onlocalchange`, `generation`); details:
[accounts.md](accounts.md#when-sync-runs).

- **Context:** with ADR-032, a computer synced only after account actions
  and on "Sync now": a storage account added on one computer reached the
  others only when someone clicked there, and the shell showed nothing
  about sync.
- **Decision:** a device that is signed in and enrolled (the account key is
  on it) syncs when sotyware starts, when the window is focused again (at
  most every 15 minutes) and after a storage account was added, changed or
  removed on it. The page drives it (one run at a time); Rust is
  unchanged and records the outcome (`lastSyncMs`, `lastSyncError`). After
  a sync the shell reads the storage accounts again. The sidebar's Account
  item shows the state (synced, not synced and why, waiting for unlock,
  conflicts). No timer or background loop: a window that stays unfocused
  does not sync.
- **Consequences:** offline, a sync fails quietly, the reason is shown, and
  every storage account keeps working locally. Builds without an account
  service (release builds today) only read the local status. A change made
  on one computer reaches another when that one starts, is focused, or
  changes something itself.

## ADR-043: Folder sync keeps a chosen folder and a bucket in step by a three-way comparison, with guarded deletions and one background engine per sync

Status: Accepted (2026-11-16). Code: `src-tauri/src/folder_sync/`,
`src-tauri/src/storage/folder_sync.rs`, `src-tauri/src/features/folder_sync.rs`,
`S3Store::upload_with` (`cloud/s3/upload.rs`), `src/CloudSync.svelte`,
`src/folderSync.ts`, `src/folderSyncModel.svelte.ts`; details:
[folder-sync.md](folder-sync.md).

- **Context:** users want to work with a bucket's files as ordinary files on
  their computer, in a folder they choose, in both directions and in the
  background, as with Google Drive for desktop, Dropbox or OneDrive. Until
  now sotyware transferred only files the user picked, never replaced an
  object, ran no background work against a provider on its own, and its page
  never received a local path.
- **Decision:**
  - **One sync** is one storage account's configured bucket (all of it; the
    configuration has a prefix field, `""`, for a later selective sync) and
    one folder the user chose in the native folder dialog Rust opens. Each
    path has three states: the **synced state** (what both sides last agreed
    on; persisted), the **local scan** and the **remote listing** (per
    session). `folder_sync::model::decide` turns them into one decision per
    path (the table is in [folder-sync.md](folder-sync.md#the-decision-for-one-path)).
    Equal content (SHA-256) is recorded without a transfer; a change wins
    over a deletion; a file changed on both sides is **kept twice**: this
    computer's version keeps the name, the bucket's becomes
    `name (conflicted copy YYYY-MM-DD HHMM).ext` on both sides, and the user
    settles it later (keep this computer's, keep the other one, keep both).
  - **Safety rules.** Every action checks the live file and the live object
    right before it changes anything, so a decision taken on an older scan or
    listing can only do less. A modified file replaces only the version that
    was synced: `S3Store::upload_with` with `Destination::Replace { e_tag }`
    refuses another object or none (the HEAD-then-write race of every
    sotyware upload stays, ADR-021, ADR-029). Files deleted in the bucket
    are moved to the **sync trash** (`.sotyware-sync/trash/<day>/` in the
    sync folder, kept 30 days), never unlinked; deletions in the bucket add
    delete markers where the bucket keeps versions. Nothing below a folder
    that could not be read, and nothing from a listing that did not finish,
    counts as deleted. The **deletion guard** holds the deletions of a pass
    that are at least 1,000, or at least 50 and more than half of the synced
    files, until the user answers (delete them, or restore them). A
    **marker** (`.sotyware-sync/root.json`, naming the sync) must be in the
    folder: a folder that is gone (a disconnected drive) makes the sync wait
    and look again every 30 s; a folder without the marker (another disk at
    the same place, an unmounted mount point) stops it until the user
    chooses the folder again (which then syncs from scratch). A sync never
    follows its account to another bucket or endpoint.
  - **Background.** One async task per sync (`engine.rs`) runs while the new
    built-in feature `folder-sync` runs (on by default). A pass runs at
    start, after changes the file watcher reports (`notify`:
    ReadDirectoryChangesW, inotify, FSEvents; 1.5 s after the last event, at
    most 10 s), when the remote check is due (every 5, 15, 30 or 60 minutes,
    15 by default: S3 has no change feed, so the bucket is listed), on "Sync
    now", when a failed item's retry is due (30 s doubling to an hour), after
    sotyware itself changed the bucket (an upload batch, a file operation or
    a new folder of the same account nudges its sync), and every 30 s while
    the folder is unavailable. These are sotyware's first timers against
    remote state; each exists because nothing notifies, and each is bounded.
    Full local scans happen at start, after a watcher overflow and when the
    folder comes back; watcher events otherwise lead to scans of the named
    paths only.
  - **Paths reach the page.** The page receives the chosen folder's path, to
    show it before confirming and on the Sync tab: an exception to "no
    command returns a local path" (ADR-020, ADR-022), limited to the folder
    the user chose for sync. The page still never sends a path: a choice is
    a token kept in Rust, a sync an id. "Open folder" calls
    `tauri_plugin_opener::open_path` from Rust (the official plugin's
    function; the plugin is not registered and the page gets no `opener:`
    permission).
  - **Moving a sync folder:** "move" (into an empty folder only: renamed on
    one drive; between drives every file copied, read back and compared by
    SHA-256 before any original is removed; the synced state stays valid)
    or "start fresh" (the old folder is left as it is; the new one is merged
    with the bucket; nothing is deleted on either side because of the
    switch). Turning sync off forgets the configuration and the synced
    state and removes the marker; no file or object is deleted.
  - **Persistence:** `folder-sync.sqlite3` (configurations as JSON, the
    synced state, per-path issues, the last 500 activity items per sync),
    SQL in `storage/folder_sync.rs` only. The local scan and the remote
    listing live in TEMP tables, so planning streams through one SQL query in
    path order and a large bucket is never held in memory.
  - **Dependencies:** `notify` 8 (desktop targets; new in the lock:
    `notify`, `notify-types`, `inotify`, `inotify-sys`, `kqueue`,
    `kqueue-sys`, `objc2-core-services`), `tauri-plugin-opener` 2 (new:
    `tauri-plugin-opener`, `open`, `is-wsl`, `is-docker`), and direct
    declarations of `rustix` (Unix: `statvfs` for free space, safe) and
    `windows-sys` 0.61 (Windows: `GetDiskFreeSpaceExW`, and
    `SetFileAttributesW` to hide `.sotyware-sync`), both already in the tree.
    The two Windows calls are sotyware's first `unsafe` blocks, each with a
    `SAFETY` comment.
  - **16 commands** (99 in all), one `allow-<command>` permission each. The
    live status reaches the page over a `Channel` per subscription
    (`watch_folder_syncs`), not as an event.
- **Alternatives considered:** a virtual file system or the platforms' cloud
  file APIs (files online until opened): not for this first version, which
  keeps every file available offline; the design leaves room for it (the
  synced state could mark a file online-only). A two-way mirror without a
  synced state: it cannot tell a deletion from a creation, so it either
  loses deletions or brings deleted files back. Local scans without a
  watcher: kept as the safety net, not the only source. "The bucket keeps
  the name" for conflicts (Dropbox's way): it renames the user's file, which
  fails on Windows while an editor holds it open and moves the work they are
  doing.
- **Consequences:** each remote check costs one listing request per 1,000
  objects (for a large bucket a real request count; the interval is the
  user's); a provider whose `HeadObject` sends no ETag cannot sync changed
  files (the replacement is refused, the file reported); on a bucket without
  versioning a file deleted or changed in the folder is deleted or replaced
  in the bucket for good (said before the sync starts and on the tab); a
  sync upload interrupted by a crash is listed under Interrupted work like
  any upload (ADR-030), while the sync redoes it; a file system that ignores
  case cannot hold two keys that differ only in case, and Windows cannot
  hold names it refuses: those objects are reported as not synced. Tested
  only against the in-process servers and the WSL2 file system; never at a
  real provider, on native Windows or macOS, or on a real Linux desktop.

## ADR-044: The account service delivers its outbox through any SMTP relay, with lettre

Status: Accepted (2026-11-16). Code: `server/src/mail.rs`, migration 2 in
`server/src/db.rs`, the wake-ups in `server/src/api.rs`, `send-test-mail`
in `server/src/main.rs`; operations: [server.md](../development/server.md#email).
Replaces ADR-032's "SMTP is an external gate" for the code; choosing and
configuring a relay stays one.

- **Context:** the service queued verification codes, reset codes and
  notices in an `outbox` table that nothing sent, so no real person could
  verify an address or reset a password. The maintainer chose a free email
  plan with SMTP (Brevo suggested) beside a small VM.
- **Decision:**
  - **SMTP, not a provider's HTTP API.** Every transactional email
    provider accepts SMTP submission, so changing provider is a change of
    environment variables (`SOTYWARE_SMTP_HOST`, `_PORT`, `_SECURITY`,
    `_USERNAME`, `_PASSWORD`, `SOTYWARE_MAIL_FROM`), not of code.
  - **`lettre` 0.11** (no default features; `smtp-transport`, `builder`,
    `hostname`, `tokio1-rustls`, `ring`, `rustls-native-certs`): the
    established Rust SMTP client, on the tokio runtime the service already
    uses, with rustls on ring as in the desktop app (no OpenSSL, no
    aws-lc-rs) and the system's root certificates. Writing an SMTP client
    with STARTTLS and AUTH ourselves would be more code to get wrong.
  - **The outbox stays the queue.** Handlers still only insert into it,
    inside the transaction that decided to send, and then wake one
    delivery task (`tokio::sync::Notify`; a sweep once a minute as a
    fallback). A sent mail is deleted; a temporary failure is retried after
    30 s, doubling up to 15 minutes; a permanent refusal (5xx, unusable
    address) or a day without success drops it. Delivery is therefore at
    least once: a mail in flight when the service stops is sent again.
  - **Encryption is required to any remote relay:** `starttls` (default;
    the upgrade is required, nothing is sent without it) or `tls`;
    `none` only to a loopback host. A setting error stops `serve` at
    startup.
  - **Logs carry no personal data:** the row id and the kind of failure
    (SMTP code, timeout, TLS, connection), never the address, subject, body
    or the relay's reply text. Only the operator's `send-test-mail` prints
    the relay's full answer.
- **Consequences:** 62 more packages in the service's lock file (81 →
  143; many are Windows-only platform crates that a Linux build does not
  compile: `lettre`, `rustls` and its tree, `hostname`, email encoding);
  none in the desktop app. The relay's password lives on the host, in a root-only
  environment file. A queued mail holds its code in plaintext until sent.
  Tested only against an SMTP server in the test process, without TLS or
  authentication; the first real check is `send-test-mail` against the
  chosen provider.

## ADR-045: The account service runs on one free Google Cloud VM, and builds from `main` use it

Status: Accepted (2026-11-17). Code: `PRODUCTION_SERVER` and
`configured_server` in `src-tauri/src/account/mod.rs`; operations:
[server-setup.md](../development/server-setup.md).

- **Context:** the service (ADR-032) could send mail since ADR-044 but ran
  nowhere, and release builds had no service (`PRODUCTION_SERVER = None`).
  The maintainer wanted it running at no recurring cost besides the
  domain. Oracle Cloud's Always Free tier, the first choice, had no
  capacity for either free shape in its EU home region on 2026-11-17.
- **Decision:**
  - **Hosting:** one Google Cloud free-tier e2-micro (2 shared vCPUs,
    1 GB, 30 GB standard disk) in `us-east1`, Ubuntu 24.04, the service
    under systemd as an unprivileged user, Caddy in front for HTTPS with
    Let's Encrypt and HSTS, Brevo's free plan as the SMTP relay, the domain
    `sotyware.com`. The e2-micro cannot compile the service, so it is
    built in WSL (the same Ubuntu and architecture) and copied.
  - **`PRODUCTION_SERVER` is `https://accounts.sotyware.com`.** Release
    and development builds use it; development builds can still point
    `SOTYWARE_ACCOUNT_SERVER` elsewhere.
  - **Test-profile builds never use it.** Without `SOTYWARE_ACCOUNT_SERVER`
    a test-profile build has no service, so a desktop test cannot reach
    the users' accounts (the rule of ADR-027 for their data).
- **Consequences:** account data (email, device names, encrypted vaults)
  are stored in the US; the privacy notice must say so. One VM, no
  redundancy or monitoring; its backups stay on it until off-host copies
  exist. The VM's address is ephemeral: recreating the VM means a new DNS
  record and a new authorised IP at Brevo. Free-plan limits: 300 mails a
  day, about 1 GB of outgoing traffic a month. `v0.1.0` and `v0.1.1` have
  no service; the next release will be the first to offer accounts, so a
  privacy notice and an external review remain gates before it.

## ADR-046: The dashboard checks every storage account's connection once at startup

Status: Accepted (2026-11-17). Code: `src/startupChecks.svelte.ts`,
`src/App.svelte`, `src/CloudStorage.svelte` (`startupChecks`); details:
[cloud-storage.md](cloud-storage.md#dashboard).

- **Context:** check results live only in memory (ADR-018), so after every
  start each account read "Not checked yet" until the user pressed
  **Check connection** on each one. The maintainer asked for the check to
  happen by itself.
- **Decision:** when the dashboard starts, the shell runs the existing
  `check_cloud_account` for every account that has no result yet, a
  bucket and usable settings, one after another. No new command and no
  change in Rust: the same `HeadBucket` (and a one-key listing only after
  a refused HEAD), never a write. If a result says the credential store is
  locked or unavailable, the remaining accounts are left unchecked, so a
  locked Linux keyring asks at most once. A check that cannot run (the
  account vanished, the database failed) is skipped without an alert. The
  Cloud Storage page shows a running startup check like its own and
  merges each result; a newer check the user started wins. It runs once
  per dashboard start, not on focus or on a timer.
- **Consequences:** startup now reads credentials, which
  [cloud-storage.md](cloud-storage.md#operations-and-their-order) used to
  rule out: on Linux with a locked keyring an unlock prompt can appear
  when sotyware starts (also when it starts hidden in the tray, since the
  page loads either way), and on macOS the Keychain may ask. Each start
  sends one or two requests per account to its provider (a few class B/C
  transactions at Backblaze). Accounts added later in the session, or
  arriving through vault sync, are still checked by the button.

## ADR-047: The account service's backups are encrypted with age and kept 30 days in a Backblaze B2 bucket the VM cannot delete from

Status: Accepted (2026-11-17). Code: `server/ops/sotyware-backup` and its
systemd units; operations: [server-setup.md](../development/server-setup.md#11-backups),
[step 14](../development/server-setup.md#14-if-the-vm-is-lost).

- **Context:** the service's SQLite database is its only state (ADR-032).
  The hourly online backups of ADR-045's setup stayed on the VM, so losing
  the VM, its disk or the Google account would lose every account, device
  wrap and recovery wrap. Enrolled devices keep their vault contents
  locally, but not the accounts.
- **Decision:**
  - **Another provider.** Copies go to a Backblaze B2 bucket (S3 API),
    preferably under a Backblaze account of its own, not to Google Cloud
    Storage: a Google billing problem or suspension would take the VM and
    a bucket there together.
  - **Encrypted on the VM with age** to a public key; the private key is
    only with the maintainer (password manager and paper). The bucket and
    Backblaze see ciphertext only, although the database holds email
    addresses and password hashes. Losing the private key makes the
    backups useless; that is accepted as the price of keeping it off the
    VM.
  - **The VM cannot destroy them:** a Write Only key limited to the
    bucket, Object Lock in Compliance mode for 30 days as the bucket's
    default, and a lifecycle rule that removes copies after 31 days. A
    stolen key can add files or hide them, but no copy disappears before
    it is 30 days old.
  - **No new dependency in the service:** a shell script run hourly by a
    systemd timer: `sotyware-server backup` (online backup with integrity
    check), `age -r`, then one SigV4 `PUT` with curl's `--aws-sigv4` (in
    Ubuntu 24.04's curl 8.5) with a signed `x-amz-content-sha256` and a
    `Content-MD5` (Object Lock buckets require one); the stored ETag must
    equal the file's MD5. The key reaches curl on stdin, never on a
    command line. `age` is the only package added on the VM. rclone or
    the AWS CLI would do the same with a larger footprint; code in the
    service would put backup credentials into its process.
  - **A dead-man's switch:** each successful run pings a healthchecks.io
    check (period and grace 1 hour); failures ping its `/fail` URL. Missed
    pings mail the maintainer, which also covers a VM that stopped.
  - **Local copies** (unencrypted, beside the live database) are kept 7
    days for quick restores of a damaged database without downloading.
  - **Restores are practised:** a monthly decrypt and `restore` into a
    scratch file in WSL, and a written procedure for a lost VM.
- **Consequences:** at most about an hour of changes is lost (accounts
  registered since, vault writes until devices sync again). A deleted
  account remains in backups for up to 31 days; the privacy notice must
  say so and name the bucket's region. The script is tested against a
  local stand-in that verifies SigV4 independently, not yet at Backblaze;
  the first run on the VM is its first real upload. Cost: within B2's free
  10 GB (720 copies of a database of a few MB).

## ADR-048: The account service purges by retention period every hour

Status: Accepted (2026-11-17). Code: `db::purge` in `server/src/db.rs`,
`run_purge` in `server/src/lib.rs`, started by `serve`; tests in
`server/tests/api.rs`; details:
[server.md](../development/server.md#data-retention-and-deletion).

- **Context:** drafting the privacy notice ([privacy.md](../user/privacy.md))
  found that the service removed nothing by age: the `audit` table grew
  forever, also after an account was deleted; an account whose address
  was never verified stayed for good; expired codes stayed; and
  `prune_sessions`, which server.md said ran, had no caller. A notice
  cannot promise retention periods the service does not keep.
- **Decision:** one task in the service, at start and then every hour,
  runs one transaction:
  - sessions a day after their refresh token expired (as documented);
  - verification and reset codes once expired;
  - accounts never verified, 7 days after they were created, unless a
    verification code is still valid (registering again near the limit
    sends a new one and keeps the account while it lasts); such an
    account cannot sign in, so it holds no device, session or vault;
  - security log events older than 365 days: long enough to answer a
    user's or an investigator's question about the past year, and the
    events the Account page shows go back that far;
  - all events of a deleted account once its last event is 31 days old,
    the time the account itself stays in the backups (ADR-047), so after
    that nothing of it remains anywhere.
  It logs counts only. An in-process task, like the mail delivery
  (ADR-044), rather than a systemd timer: it needs no second program
  holding the database and runs wherever the service runs.
- **Consequences:** an address registered by someone else and never
  verified is free again after at most 7 days (it could always be taken
  over by registering again, ADR-032). Expired enrollments are not
  purged (they end with their account). Backups keep purged rows until
  they age out (31 days). The periods are constants in `db.rs`; changing
  one means changing the privacy notice.

## ADR-049: Feedback, bug reports and the privacy notice open GitHub pages in the browser

Status: Accepted (2026-11-17; amended the same day, before any release:
the command `open_feedback_page` became `open_github_page` and gained
the privacy notice). Code: `src-tauri/src/github_page.rs`,
`src/Feedback.svelte`, `src/githubPage.ts`, the sign-up form in
`src/Account.svelte`; forms in `.github/ISSUE_TEMPLATE/`.

- **Context:** the maintainer asked for a feedback button and a bug report
  button in the app. sotyware has no telemetry (privacy notice) and no
  server of its own for messages besides the account service, which
  should not take free text from people without an account. The
  repository is public and already where bugs are tracked.
- **Decision:** Settings › About & updates has **Send feedback** and
  **Report a bug**. Each calls one new command, `open_github_page`,
  with only `page` (`feedback` or `bug`); Rust builds
  `https://github.com/<RELEASE_REPOSITORY>/issues/new?template=…` and
  opens it in the default browser through `tauri-plugin-opener`'s
  `open_url`, called from Rust (the plugin stays unregistered, no
  `opener:` permission), so the page can never make sotyware open an
  address of its choosing. A bug report fills the form's `version`
  (`CARGO_PKG_VERSION`) and `os` (system name and architecture) fields
  through the URL, nothing else; the user writes and submits the issue
  with their own GitHub account. The forms warn that issues are public
  and send security and privacy matters to privacy@sotyware.com.
- **The privacy notice** is the third page (`privacy-notice`):
  `docs/user/privacy.md` on `main`, so the app always shows the current
  notice. The GDPR wants it given when data is collected, so the account
  form's **Create account** mode links to it, with the minimum age, before
  anything is sent; Settings › About & updates links to it beside the
  feedback buttons. A web page of its own would need hosting that does
  not exist; GitHub renders the Markdown.
- **Consequences:** reporting needs a GitHub account and is public; no
  log or diagnostic data is attached (none is collected). The privacy
  notice names the connection. One more command (100) and one more
  permission (`allow-open-github-page`). A template file renamed in
  `.github/ISSUE_TEMPLATE/`, or the notice moved, breaks a button; unit
  tests read all three. Showing the notice needs a browser and GitHub.
  A test-profile build (ADR-027) never starts a browser: it appends the
  address to `opened-pages.txt` in the run's profile, so the desktop
  tests (`cloud-ui.sh account`, `windows-cloud-ui.ps1 -Mode account`)
  check the exact URLs without reaching GitHub.

## ADR-050: The autoclicker sends and records input in Rust through native APIs, one session at a time, behind an opt-in feature

Status: Accepted (2026-11-17; amended 2026-11-18, before any release:
while a session runs, the emergency stop is also registered with every
other combination of modifiers). Code: `src-tauri/src/automation/`,
`src-tauri/src/storage/automation.rs`, `src-tauri/src/features/autoclicker.rs`,
`src/Autoclicker*.svelte`, `src/automation*.ts`. Details:
[automation.md](automation.md).

- **Context:** the maintainer asked for an autoclicker and a mouse and
  keyboard macro engine: configurable clicking, global shortcuts that work
  while sotyware is hidden, recording with timing, an editor, playback with
  repetitions and speed, a library, profiles, and safety (an emergency
  stop, nothing stuck, nothing running unasked). Sending and recording
  another program's input is system-wide and sensitive: it must not live in
  the page, must not start by itself, and must never leave a key held.
- **Decision:**
  - **Rust owns all input**, behind one `Backend` trait (send, read the
    pointer, monitors and the active window, shortcuts, capture). Windows:
    `SendInput`, `WH_MOUSE_LL`/`WH_KEYBOARD_LL` hooks only while recording,
    `RegisterHotKey`, all through `windows-sys` (already a dependency; only
    features the tree compiles already). Linux: XTest, RECORD and
    `XGrabKey` through `x11-dl` (already in the tree through tao and wry;
    the libraries are loaded at runtime), refused on Wayland; rustix's
    `event` and `pipe` features (already compiled in the tree) for the
    shortcut thread's `poll`. macOS: no backend yet. The page sends ids and
    documents only; the import and export dialogs are Rust's (no `fs:` or
    `dialog:` permission).
  - **Shortcuts are native on the input thread, not
    `tauri-plugin-global-shortcut`**: the backends need native code for
    sending and recording anyway (no official plugin does either), so the
    plugin would add a dependency tree on every platform for no platform
    the backends do not already cover; its handler runs on the event loop,
    while the emergency stop must work when the UI thread is busy; and on
    Linux it needs an X display at initialisation. `enigo`/`rdev` were not
    taken for the same reason and because `rdev`'s macOS capture is known
    to crash; page-level key listeners only see keys while the window has
    the focus.
  - **Engines are pure over the trait and a `Clock`**, with absolute
    deadlines, so every timing is unit-tested exactly with a mock backend
    and a fake clock; real-input tests are opt-in only (a private Xvfb on
    Linux, the user's desktop on Windows with input confined to the test's
    own window), never in CI.
  - **Safety rules**: one session at a time; every key and button a session
    holds is tracked and released on stop, pause, end, error, the feature's
    stop, quitting, and from a panic hook; a shared emergency stop
    shortcut, which while a session runs is also registered with every
    other combination of Ctrl, Alt, Shift and the Windows key (the system
    matches a shortcut's modifiers exactly, so with Shift held by a macro
    F8 arrives as Shift+F8; found by the Linux desktop test, where it
    stopped nothing); fail-safe screen corners; sotyware's own window is never
    clicked or typed into; an endless run started from the dashboard
    without a registered emergency stop needs confirming; sessions are
    never stored, so nothing restarts after a restart.
  - **The built-in feature `autoclicker` is off by default**: until the
    user turns it on (the page explains what that does), no shortcut is
    registered and no input is sent or recorded.
  - **Persistence**: `automation.sqlite3` with JSON documents (settings,
    profiles, macros with a summary column), validated strictly; macros
    are data only (eight action kinds, bounded values, unknown fields
    refused) and the export file is a versioned envelope of macros and
    profiles.
  - **Status on a per-call channel** (`watch_automation`), like folder
    sync: no custom event.
- **Consequences:** 29 more commands (129) and permissions; the page is a
  separate JavaScript chunk so the shell stays small. One more database
  in the test-profile acknowledgement (the drivers' store lists include
  it). The Windows backend is validated by type checks, unit tests and an
  opt-in desktop test the maintainer runs; the X11 backend against Xvfb
  only (no real Linux desktop exists here). Input cannot reach programs
  running as administrator (UIPI) or the secure desktop, Wayland sessions
  get nothing, and macOS has no backend: each is stated on the page and in
  [limitations.md](../status/limitations.md#autoclicker-adr-050).
  Recorded macros hold whatever was typed, in plain text on this computer,
  as the Recorder tab warns; they never leave the computer unless
  exported. The panic hook is process-wide (it chains to the previous
  hook and only sends pending releases).

## ADR-051: A new snapshot is never dated before the newest one, and the run history is read in the order recorded

Status: Accepted (2026-11-19). Code: `engine::snapshot_time` and
`engine::run` (`src-tauri/src/backup/engine.rs`), `model::health`,
`Backups::status`, `SqliteBackupStore::runs` (`src-tauri/src/storage.rs`).

- **Context:** a snapshot's name and `created` carried the wall clock of
  the computer that wrote it, in whole seconds, and the last name counted
  as the newest snapshot everywhere: the snapshot a run compares with,
  "Verify", the Snapshots & backups tab, the restore list,
  `sotyware-restore.py --latest` and retention (ADR-031). The run history
  was read by each run's start time, and health counted a verification
  only if it ended after its snapshot's run, by time. A clock set back
  between two runs by more than the time between them, or two runs ending
  in one second, made the newer count as the older: retention with
  keep-last 1 deleted the snapshot a backup had just written and verified,
  a failed verification hid behind an earlier passed one (health Healthy,
  so retention was allowed), a large change showed as Healthy, and a
  verification counted as older than its snapshot. Found on 2026-11-18,
  when WSL2's clock, which Hyper-V time sync steps back about 0.7 s every
  half minute, failed backup tests
  ([status](../status/status.md#backup-tests-and-backward-steps-of-the-wall-clock-2026-11-18)).
- **Decision:**
  - A backup run dates its snapshot (name and `created`) at the current
    time, or one second after the newest snapshot of the job it found at
    the destination when the clock does not read later than that. The
    run already lists the snapshots and reads the newest, so this costs
    no request, and the manifest format is unchanged. A clock behind the
    newest snapshot is logged.
  - The run history is read in the order it was recorded (`ORDER BY id`),
    and health counts a verification only if it was recorded after its
    snapshot's run. On one computer runs are recorded one at a time as
    they end, so that order is the order they happened in. Their times
    stay for display, the schedule and "out of date".
  - Not chosen: refusing to back up while the clock is behind the newest
    snapshot (visible, but no backup until the clock catches up, which can
    take days); a sequence number in the manifest (a format change that
    does not help two computers without locking either); keeping the
    snapshot a task just wrote out of its own retention (redundant on one
    computer with the dating rule); a clock only the tests control (they
    would pass while the app kept the fault).
- **Consequences:** on one computer the last name is the last snapshot
  written, retention keeps it and health follows the runs as they
  happened, whatever the clock did; the backup tests need no waits. While
  the clock is behind the newest snapshot, new snapshots are dated a
  second after it, so the dates shown run ahead of the real time and
  retention's days and weeks count by them. Two computers running one job
  at the same time still date their snapshots by their own clocks, and
  retention's one-day margin for data is still measured from the
  remaining snapshots' dates
  ([limitations](../status/limitations.md#backups-adr-031)). No schema
  change: older builds read the same databases and repositories.

## ADR-052: The gaming notes overlay is a second window created at runtime, with its notes in SQLite and its own native shortcuts, behind an opt-in feature

Status: Accepted (2026-11-23; amended 2026-11-25: four more places to
open at, the middle of the left and right edges and mid centre left and
right, a third of the way across). Code: `src-tauri/src/overlay/`,
`src-tauri/src/storage/notes.rs`, `src-tauri/src/features/notes_overlay.rs`,
`src-tauri/src/automation/claims.rs`, `src-tauri/capabilities/overlay.json`,
`overlay.html`, `src/overlayMain.ts`, `src/NotesOverlay.svelte`,
`src/NoteView.svelte`, `src/noteMarkdown.ts`, `src/noteAutosave.ts`,
`src/notesOverlay.ts`, `src/NotesOverlaySettings.svelte`,
`src/overlayModel.svelte.ts`. Details: [notes-overlay.md](notes-overlay.md).

- **Context:** the maintainer asked for a gaming notes overlay: a compact
  window of several notes (Markdown, checklists, links) that stays above a
  game or any other program, can be moved, resized, made see-through,
  collapsed and hidden, remembers its place across monitors and scalings,
  has an interactive mode and a passive one in which clicks go through to
  the game, global shortcuts (show/hide, interactive/passive, new note,
  next/previous note), a section in Settings, autosaved notes that survive
  crashes and restarts, and no effect on the game's input or speed while
  nobody uses it. ADR-002 made the dashboard sotyware's one window, never
  destroyed; ADR-050 gave the autoclicker native global shortcuts.
- **Decision:**
  - **A second webview window**, label `overlay`, **created at runtime**
    by Rust the first time the overlay is shown and **destroyed when the
    feature stops**; `tauri.conf.json` keeps the dashboard as its only
    window. While the feature is off there is no overlay webview at all;
    while it is on and hidden the window stays (showing it is instant and
    keeps the page's state). It loads its own page, `overlay.html`, a
    second entry of the Vite build with its own small chunk. It has no
    frame (the page draws a title bar that drags the window and a corner
    that resizes it; Windows keeps its native resize border), a
    transparent background (the page paints its panel at the chosen
    opacity, the text stays opaque), stays above other windows, has no
    taskbar button, cannot be maximized or minimized, takes no dropped
    files, is always dark and is created hidden. Its close (button, Alt+F4,
    the window manager's) hides it in both operating modes.
  - **Its own capability** `notes-overlay` (window `overlay`): its 16
    commands, `core:window:allow-start-dragging` and
    `core:window:allow-start-resize-dragging`, nothing of the dashboard's.
    The dashboard's capability gets the 7 commands that watch, configure,
    reset, show, hide and switch it. 19 new commands in all.
  - **Passive** lets clicks through and never takes the keyboard: on
    Windows the window's extended style `WS_EX_TRANSPARENT | WS_EX_LAYERED
    | WS_EX_NOACTIVATE` (what tao's `set_ignore_cursor_events` and
    `set_focusable(false)` set); on X11 those two calls (an input shape
    without the window, no input focus). The page then shows the note only
    (no tab, field or button) and drops the keyboard. Going passive gives
    the keyboard back if the overlay had it: on Windows to the window the
    overlay took it from, else the first usable window below it.
  - **Showing never takes the keyboard** from the game. On Windows, after
    creating the window, sotyware shows and hides it itself
    (`SetWindowPos` with `SWP_SHOWWINDOW | SWP_NOACTIVATE`, at the top of
    the topmost windows, and `SWP_HIDEWINDOW`), sets its extended style
    itself (a tool window: no taskbar button, not in Alt+Tab) and never
    changes tao's window flags again: tao shows a window with
    `ShowWindow(SW_SHOW)`, which activates it even with `WS_EX_NOACTIVATE`
    (seen on Windows 11 on 2026-11-23), and rewrites the extended style
    from its flags whenever they change. The overlay takes the keyboard
    with `SetForegroundWindow` alone (tao's `set_focus` presses Alt when
    Windows refuses, which the game would get). Elsewhere the window is
    made unfocusable for the show and focusable again when interactive.
    Should a system activate it anyway, the keyboard goes straight back
    (logged). Only switching to interactive or creating a note by
    shortcut, or a click, gives it the keyboard.
  - **Never stuck in passive**: the mode shortcut, Settings › Notes overlay
    (Make interactive), the Overview's card (show/hide), a restart (the
    default mode) and turning the feature off each bring it back; the
    passive badge names the shortcut, or says to switch back from sotyware
    when none is registered.
  - **Shortcuts through a second instance of the autoclicker's platform
    backend** (ADR-050: `RegisterHotKey` on its input thread on Windows,
    `XGrabKey` on X11; none on Wayland and macOS, where the overlay works
    without them and says why), of which only the shortcut methods are
    used, with their own dispatcher thread. Not
    `tauri-plugin-global-shortcut`, for ADR-050's reasons (a dependency
    tree on every platform for no platform the backends do not cover, a
    handler on the event loop, an X display at initialisation). Not the
    autoclicker's instance: the overlay must work with the autoclicker off.
    Because the system would refuse the second of two sotyware features
    wanting one chord as if "another program" held it, both record the
    chords they hold in a shared registry (`automation::claims`): each
    refuses a chord the other holds with its name, and retries its refused
    shortcuts when the other gives one up. **Suggested chords
    Ctrl+Shift+F1 to F5**: games rarely use Ctrl+Shift with a function key
    (they take plain function keys; Alt+F1–F10 is NVIDIA's overlay,
    Shift+Tab Steam's, Win+G the Xbox Game Bar), Ctrl+Shift never types an
    AltGr character (Ctrl+Alt would on many keyboards), and the
    autoclicker's suggestions (F6–F10, Shift+F11) stay free; every one can
    be changed or switched off.
  - **Notes in `notes.sqlite3`**: one row per note (title, Markdown text,
    pin, place, times, a revision), the settings and the overlay's state
    (collapsed, the note shown, its place) as JSON documents with their own
    format version; schema in `PRAGMA user_version`, append-only
    migrations, a database that cannot be used left untouched. Every save
    names the revision it edited. The page saves half a second after
    typing stops and at least every two seconds while it goes on, one save
    at a time per note, and at once on a tick, a note switch, hiding, a
    mode change, the window losing the focus and the page going away; the
    state is written only when it changed, on hide, focus loss and exit.
    Rust keeps the notes' order and titles in memory, never their text.
  - **Markdown, rendered safely, edited without a mode switch**: a small
    subset (headings, paragraphs with their line breaks, nested bulleted
    and numbered lists, checklists, quotes, fenced code, rules, bold,
    italic, struck, inline code, links) parsed in the page into a tree that
    Svelte renders as its own elements, never as HTML. The note shows
    rendered; a click on it opens a plain-text editor at the line clicked
    (Escape or Done closes it). In the editor Enter continues a list or a
    checklist, Tab indents list lines, Ctrl+B, Ctrl+I, Ctrl+Shift+X and
    Ctrl+K format, Ctrl+Enter ticks the line's checkbox; checkboxes tick
    in the rendered note too.
  - **Links** open in the browser only when the note holds that `http` or
    `https` address (Rust checks the stored text): the page can still not
    make sotyware open an address of its choosing (ADR-049's rule).
  - **The window is driven from worker threads only**, one operation at a
    time and never while the service's state is locked: a window call can
    wait for the event loop, whose handlers only record where the window
    is. At exit (which runs on the event loop's thread) the window is left
    to the process; the shortcuts are unregistered and the state saved.
  - **Placement** reuses the dashboard's rules (ADR-040,
    `window_state::restore_placement`): a remembered place is used where it
    still overlaps a connected monitor, moved inside it and rescaled for a
    changed scaling; otherwise the overlay opens at the chosen place (a
    corner, the middle of the left or right edge, a third of the way across
    from either side, or the centre) of the monitor the pointer is on, 24
    logical pixels in, at the default size in logical pixels. Collapsed, it
    is as high as its title bar and remembers its expanded height. On X11,
    for 1.5 s after each show, a position elsewhere than asked is never
    remembered and the first is answered with a move back: openbox may place
    a window mapped again anew, and the first position reported after a
    window is mapped can be one it never had (both found by the Linux
    desktop test).
  - **The built-in feature `notes-overlay` is off by default**: until the
    user turns it on, no shortcut is registered and no window exists.
    Turned on by the user, the overlay shows at once; at startup only if
    its settings ask for it.
- **Consequences:** 19 more commands (148) and permissions; a second Vite
  entry; one more database in the test-profile acknowledgement (the
  drivers' store lists include it). A shown or hidden overlay costs one
  more webview renderer while the feature runs. A game in exclusive
  fullscreen owns the screen and shows no window above it; above a
  borderless fullscreen game the overlay makes Windows compose the screen
  while it is shown. Wayland sessions get no global shortcut and no
  guarantee of staying on top; macOS gets no shortcut and an opaque
  background (the private API transparency needs is not enabled). Notes
  are plain text on this computer, not encrypted and not synced. A game
  that reads the keyboard below Windows' shortcut handling can keep the
  shortcuts from arriving. Each is stated in
  [limitations.md](../status/limitations.md#gaming-notes-overlay-adr-052)
  and the [user guide](../user/notes-overlay.md).

## ADR-053: The notes overlay's emojis are Guild Wars 2's tango profession icons, bundled with the page as GFDL files

Status: Accepted (2026-11-26). Code: `src/noteEmoji.ts`,
`src/noteMarkdown.ts`, `src/NoteView.svelte`, `src/NotesOverlay.svelte`,
`src/assets/emoji/gw2/`. Details:
[notes-overlay.md](notes-overlay.md#markdown).

- **Context:** the maintainer asked for custom emojis in the notes
  overlay, available from a menu: the tango profession icons of the Guild
  Wars 2 Wiki
  (<https://wiki.guildwars2.com/wiki/Guild_Wars_2_Wiki:Profession_icons>),
  scaled to a line of the note. A note is Markdown text drawn by Svelte,
  never as HTML, and the overlay's CSP loads images only from the page
  itself (`img-src 'self' data:`).
- **Decision:**
  - **A shortcode in the text** (`:guardian:`), not a picture or a
    private Unicode character: the note stays plain, searchable,
    portable text, and the parser turns a known shortcode into an inline
    node drawn as an `<img>` with the icon's name as its text. Unknown
    shortcodes and `\:id:` stay text.
  - **The icons are files in the repository**, bundled by Vite with the
    overlay's page: never fetched from the wiki at run time (no network
    from a note, CSP unchanged). The 48 px versions of all 45 icons (9
    professions, 36 elite specializations up to Visions of Eternity),
    downloaded on 2026-11-26 and copied unchanged; about 190 KB.
  - **One line high**: `height: 1lh` (`1.45em`, the note's line height,
    where the webview lacks `lh`), so an icon follows the text size and a
    heading's taller line.
  - **The set is data**: `PROFESSIONS` lists the names in the game's
    order; `import.meta.glob` finds the files; an icon without its file is
    neither offered nor read.
- **Licence:** each file is tagged `{{GFDL image}}` on the wiki (GNU Free
  Documentation License); `src/assets/emoji/gw2/README.md` names the
  source, licence and the authors the file pages name. The symbols are
  ArenaNet's trademarks; sotyware is not affiliated with ArenaNet. The
  GFDL asks that a copy distributed carry the licence's text: since 0.1.6
  (2026-11-26) every installer does, as Tauri resources
  (`bundle.resources` in `tauri.conf.json`): `licenses/GFDL-1.2.txt`
  (from `src-tauri/licenses/`, gnu.org's text unchanged) and the README
  as `licenses/gw2-profession-icons.md`, so source, authors and licence
  have one home in the repository and travel together. Not a licence page
  in the installers' wizard: the icons' licence binds what is
  distributed, not the person installing
  ([limitations](../status/limitations.md#gaming-notes-overlay-adr-052)).
- **Consequences:** about 190 KB more in the overlay's page; no new
  dependency, command or permission. Notes with shortcodes read as
  shortcodes in older versions.

## ADR-054: The dashboard edits the notes overlay's notes too, each window told of the other's changes

Status: Accepted (2026-12-01). Amends ADR-052 (the notes were edited only
in the overlay's window). Code: `src-tauri/src/overlay/mod.rs`
(`Origin`, `notes_changed`, the note commands),
`src-tauri/capabilities/default.json`, `src/Notes.svelte`,
`src/noteEditing.ts`. Details:
[notes-overlay.md](notes-overlay.md#notes).

- **Context:** the maintainer asked that notes can also be edited
  directly in sotyware's own window, not only in the overlay over a game.
  ADR-052 gave the dashboard only the commands that configure and drive
  the overlay; its page assumed it was the notes' only editor and reread
  them only after a shortcut created one.
- **Decision:**
  - **A Notes section in the dashboard** (sidebar, Ctrl+5) edits the same
    `notes.sqlite3` through the same commands, whether or not the
    `notes-overlay` feature runs: the notes are data, the feature is the
    window and its shortcuts. The dashboard's capability gains
    `open_note_link`, `list_notes`, `create_note`, `save_note`,
    `delete_note`, `duplicate_note`, `set_note_pinned` and `move_note`
    (Rust still checks that a link is in the note). Not `select_note`:
    which note the overlay shows stays the overlay's choice, and a note
    created or duplicated on the dashboard does not take the overlay over
    (unless it had none). No new command.
  - **Each window is told of the other's changes** through the status it
    already watches: the note commands take the calling window
    (`Origin::of`), and a change bumps the sequence of every *other*
    page (`notesSeq` for the overlay, the new `dashboardNotesSeq` for the
    dashboard; a shortcut bumps both). Two counters instead of one plus
    "who changed it", because status sends are gathered for 40 ms: a
    page would miss the other's change when its own came in the same
    batch. A page never rereads after its own save, so the text being
    typed is not replaced under the cursor.
  - **Conflicts stay whole-note, last save wins**: both pages keep what
    they have not saved yet when they reread, and after a `conflict`
    save again with Rust's revision. With one person at one computer,
    typing the same note in two windows within a second or two is rare;
    a merge or a conflict copy would cost a second editor model for that
    case ([limitation](../status/limitations.md#gaming-notes-overlay-adr-052)).
  - **One editor's rules for both pages**: formatting, emojis and the
    editor's keys moved from `NotesOverlay.svelte` to `noteEditing.ts`;
    `NoteView.svelte` reads its code, preformatted and checked-item
    colours from variables, so the dashboard draws it in its own theme.
- **Consequences:** every note change now sends a status (before, a save
  sent none), at most one per 40 ms; while one window autosaves, the
  other rereads the list (at most every two seconds of typing). No new
  dependency or command; two capability files' tests and the status
  shape test changed.

## ADR-055: The notes overlay keeps open notes per program, following the window in front through native window events

Status: Accepted (2026-12-02). Amends ADR-052 (every note was a tab) and
ADR-050 (the input backend gains the window in front). Code:
`src-tauri/src/automation/input.rs` (`FrontWindow`, `FrontEvent`,
`Backend::front_window`, `watch_front`, `track_window`),
`automation/windows.rs`, `automation/x11.rs`,
`src-tauri/src/overlay/model.rs` (`Program`, `NoteSet`, `SetKey`),
`overlay/mod.rs`, `src/NotesOverlay.svelte`,
`src/NotesOverlaySettings.svelte`. Details:
[notes-overlay.md](notes-overlay.md#programs).

- **Context:** the maintainer asked that the overlay detect a game or
  other program and open the notes for it: opening Guild Wars 2 should
  bring back the notes open the last time they played it. Until then
  every note was always a tab and only the note shown was remembered,
  once for everything.
- **Decision:**
  - **Open notes**: the tabs are the notes *open*, a subset of all notes
    (in their display order); closing a tab keeps the note, the search
    (with nothing typed: the notes not open) opens one again. A **note
    set** is the open notes and the one shown: one general set, one per
    program. A state from before has every note open, so nothing changes
    for a user who adds no program.
  - **Programs are the user's**, not guessed: a file name (`Gw2-64.exe`,
    compared without case), optionally part of the window title (for
    programs sharing one file: Java, emulators, Wine), a name and whether
    to show the overlay with it, kept in the overlay's settings (at most
    50; a reset keeps them like the notes). The overlay keeps its open
    notes for the program in front in one click; Settings offers the
    programs seen in front since the overlay started (in memory only) or
    takes a file name. Following every program automatically would switch
    notes when the user looks something up in a browser, and would
    record what they use.
  - **The window in front, not the processes running**: a game is played
    in front, and Windows and X11 both say when the window in front
    changes, so nothing polls (AGENTS.md). Windows: an out-of-context
    WinEvent hook (`EVENT_SYSTEM_FOREGROUND`) on the backend's existing
    input thread, whose message loop calls it; X11: `PropertyNotify` of
    the root's `_NET_ACTIVE_WINDOW` on the shortcut connection, whose
    thread already waits in `poll`. A second instance of the
    autoclicker's backend already served the overlay's shortcuts
    (ADR-052), so it now also reports the window in front.
  - **Sticky while the program's window exists**: a program's window in
    front brings its set (the note shown last there, or the first open
    one as `openNote` says); another program's window changes nothing,
    so the game's notes stay while the user looks something up;
    sotyware's own windows never count. The window that brought the set
    is *tracked*: when it is destroyed, the general set comes back unless
    another window of the program is in front. Its end comes from the
    system too: on Windows an `EVENT_OBJECT_DESTROY` hook limited to that
    window's process (a hook for every process would wake the thread for
    every window, menu and tooltip destroyed), on X11 `DestroyNotify`
    with `StructureNotifyMask` on that window only; the hook or mask is
    set before the window is checked, so one gone already is reported at
    once. Waiting for the process to end would keep the game's notes for
    as long as a game takes to shut down after its window closed.
  - **Shown with the program** (each program's choice, on by default):
    hidden when its notes open, the overlay shows without taking the
    keyboard, and hides again when its window closes, but only if it was
    hidden before.
  - **Two commands**, for the overlay's window only: `close_note` and
    `keep_notes_for_program` (no argument: the program in front);
    `select_note` opens a closed note and returns the open notes. The
    rest goes through the settings and the status (`program`, `front`,
    `recentPrograms`, `programsSeq`, `frontNote`).
- **Consequences:** 150 commands. `windows-sys` gains the feature
  `Win32_UI_Accessibility` (`SetWinEventHook`), compiled in the tree
  already. The backends' threads wake on every change of the window in
  front (and on X11 every property change of the root window, and
  structure changes of the tracked window), each handled in
  microseconds. Window titles and file names of programs in front stay
  in memory while the feature runs; only the programs the user keeps
  are stored. No detection on Wayland or macOS (no backend), and on
  Linux a Wine game's file is the Wine loader's (its title tells it
  apart). Settings and state documents written by this version are
  not read by an older one (unknown fields are refused), as for every
  new field before.

## ADR-056: Notes and macros sync through the sotyware account as encrypted items the vault refers to

Status: Accepted (2026-12-03). Amends ADR-032 (what the vault holds, the
service's API, the merge) and ADR-042 (what a sync carries). Code:
`server/src/api.rs` (`/v1/items`), `server/src/db.rs` (migration 3,
`items`), `src-tauri/src/account/items.rs` (`Blob`, `ItemSource`,
`NoteItems`, `MacroItems`, `SyncedItem`), `account/mod.rs`
(`local_items`, `apply_items`, `upload_blob`, `download_blob`,
`collect_garbage`), `account/vault.rs` (`DOC_FORMAT_V2`, `KNOWN_KINDS`),
`account/crypto.rs` (`encrypt_item`). Details:
[accounts.md](accounts.md#sync-items).

- **Context:** the maintainer asked that as much as possible be saved
  through the sotyware account, so that switching computers loses
  nothing (never the buckets' content). Until then only storage accounts
  and backup jobs were synced. The notes overlay's notes (up to 500 of
  50,000 characters) and the autoclicker's macros (up to 100,000 steps)
  do not fit the vault: it is one document of at most 1 MiB, re-encrypted
  and uploaded whole on every change.
- **Decision:**
  - **Items beside the vault.** A note's text and a whole macro document
    are each a *blob*: encrypted (XChaCha20-Poly1305) under its own random
    key, in chunks of at most 1 MiB, each stored at the service as an
    immutable item with a random id (`PUT`/`GET`/`DELETE
    /v1/items/{id}`, `GET /v1/items`; writes need the key proof, reads an
    enrolled device). Each chunk's associated data binds the account, its
    id and its place (`index/count`), so chunks cannot be swapped,
    reordered or cut off unnoticed; the vault records the blob's key,
    SHA-256, size and chunk ids, checked after decrypting. The vault keeps
    small metadata: a note's title and place, a macro's name.
  - **Per-blob keys, not the account key:** a key rotation re-encrypts
    only the vault (which holds the blob keys) in the same single
    transaction as before; re-uploading every item there would not fit a
    request. A revoked device could open the blobs it could already read,
    as it keeps what it decrypted (ADR-032), and it can no longer fetch
    any.
  - **A device's own merge base for items.** For each item the device
    keeps what it last agreed with the vault on (`LocalState.items`: a
    hash of its metadata and content, and the record). That is the item's
    base in the three-way merge, not the last vault: an upload that
    failed (offline, quota) leaves the item *held* (its change is not
    lost and nothing synced overwrites it), and a download that failed
    leaves it as it was, and both are tried again next time, never taken
    for a change. Unchanged content reuses a blob the vault already refers
    to (a note moved or renamed uploads nothing).
  - **Old chunks are deleted by any sync** once no record refers to them
    (`data.blob.chunks`, the convention every item kind keeps) and they
    are an hour old by the service's clock, so a blob another computer
    uploaded for a vault it has not written yet survives.
  - **Older versions must not see items.** `v0.1.2` to `v0.1.7` tombstone
    every record they do not hold: they would delete every note and macro
    everywhere. A vault holding items is written as
    `sotyware-vault-doc-2`, which they refuse (their sync fails with an
    error until they update); a vault without items stays in the old
    format. From now on a sync tombstones and replaces only kinds it
    knows (`KNOWN_KINDS`), so a later kind needs no new format.
  - **Limits at the service:** 64 MiB and 20,000 items per account, an
    item envelope of at most 1,500,000 bytes, and a rate limit per account
    for items (2,000, refilling 600 a minute: a new computer fetches
    every note at once).
  - **What a page sees:** a sync that could not upload, download or write
    single items still succeeds; `syncNotice` names them on the Account
    page and in the sidebar's sync summary. Concurrent edits of a note on
    two computers are a conflict copy like any other record.
- **Alternatives:** a larger vault (simple, but every keystroke-saved
  note re-uploads everything, and a ceiling remains); items encrypted
  under the account key (a rotation would have to re-encrypt all of them
  at once); content-addressed ids (they would tell the service which
  computers hold equal content).
- **Consequences:** the service must be deployed with migration 3 before
  notes and macros sync (an older service is detected and they stay on
  the computer, said in `syncNotice`). The service holds more
  ciphertext, so its database and its hourly backups grow (ADR-047).
  Settings (the overlay's, the autoclicker's settings and profiles,
  feature switches, theme) and favorites are still per computer.

## ADR-057: A change to something synced starts one sync shortly after, from Rust

Status: Accepted (2026-12-03). Amends ADR-042 (syncs ran only on startup,
focus, a storage account change and "Sync now"). Code:
`AccountService::local_change` and `CHANGE_DELAY` in
`src-tauri/src/account/mod.rs`; `on_edit` in `overlay/mod.rs` and
`automation/mod.rs`; the wiring in `run()`. Details:
[accounts.md](accounts.md#when-sync-runs).

- **Context:** notes are often edited in the overlay while a game has the
  focus, so the dashboard's focus trigger never fires; a computer switched
  off after a gaming session had not sent its notes, which defeats the
  point of syncing them (ADR-056). The maintainer chose a sync shortly
  after each change.
- **Decision:** the notes overlay and the autoclicker tell the account
  service of every change the *user* makes to what syncs (an `on_edit`
  hook, set in `run()`; what a sync writes goes through other entry
  points and is not reported, so syncs cannot chain). The service starts
  one sync 30 seconds after the last reported change (a generation
  counter: an earlier change's delayed task finds itself outdated and
  ends), only if the device may sync by itself (service, session and
  account key present; local reads only). The trigger lives in Rust
  because changes come from two windows and from global shortcuts.
- **Why not a timer:** this is one delayed sync per burst of changes, an
  event's consequence, not periodic work (AGENTS.md); with no change,
  nothing runs. 30 seconds makes typing (autosaved every few seconds)
  one sync and keeps the window in which a switched-off computer loses
  an edit short.
- **Consequences:** the sidebar's sync state and the storage account
  list catch up at the shell's next status read or sync. Settings that
  will sync later report through the same hook.

## ADR-058: Settings sync as vault records; the vault's value wins and a setting never set is no opinion

Status: Accepted (2026-12-03). Extends ADR-032 and ADR-056; changes
ADR-035 (the theme was a per-webview preference with no Rust command) and
ADR-015 (`preferences.sqlite3` schema version 2). Code:
`src-tauri/src/account/settings.rs`, `local_settings` and
`apply_settings` in `account/mod.rs`, `vault::SETTING_KINDS`, the
`synced_*`/`apply_synced_*` methods of `NotesOverlay`, `Automation`,
`CloudPlaces` and `FeaturePreferences`, commands `appearance_theme` and
`set_appearance_theme`. Details: [accounts.md](accounts.md#settings).

- **Context:** the maintainer wants as much as possible to survive a
  change of computer through the sotyware account, and chose on
  2026-12-03 to sync the notes overlay's settings (without its window
  placement and size), the autoclicker's settings and profiles, every
  feature switch, the theme and the favorites. All are small, so they are
  vault records, not sync items.
- **Decision:**
  - One record per setting (`overlay-settings:default`,
    `autoclicker-settings:default`, `autoclicker-profile:<id>`,
    `feature:<id>`, `appearance:theme`, `favorite:<hash>`), each kind
    behind a `SettingSource`. Records of these kinds need
    `sotyware-vault-doc-2`, like sync items, because `v0.1.2` to `v0.1.7`
    would delete them.
  - A setting never set on a computer is not exported, and its record
    stands as in the vault: a computer joining the account takes the
    account's settings instead of overwriting them with its defaults.
    "Never set" is what each store can tell: overlay settings never
    saved, autoclicker settings and profile as at the first start, a
    feature with no stored choice, no theme in Rust. Only profiles and
    favorites can be deleted. The overlay's reset now stores the defaults
    instead of deleting the document, so a reset is a change, not "never
    set".
  - When two computers changed a setting differently, the vault's value
    (the computer that synced first) wins, with no conflict copy:
    settings are small and a copy of a feature switch or a theme is
    nothing a user should have to choose between.
  - A synced value a computer cannot take is held: not offered back
    while that computer's value is unchanged, so versions cannot undo
    each other.
  - The theme moves into Rust (`preferences.sqlite3`, migration 2) behind
    two commands (152 in all); the page keeps its own copy for the first
    paint and takes Rust's after it.
  - Every feature switch syncs, the autoclicker and the notes overlay
    included, at the maintainer's choice (2026-12-03), knowing that
    turning one on at one computer turns it on at the others.
- **Rejected:** syncing settings as one record (every change would
  conflict with every other); conflict copies for settings (no UI value);
  per-setting modification times in each store (more storage changes for
  little gain over "first to sync wins", now that changes sync within 30
  seconds, ADR-057).
- **Consequences:** a concurrent change on two offline computers loses
  one; a downgrade below this version ignores `preferences.sqlite3`
  (newer schema) until upgraded again; the privacy notice covers settings
  only from 2027-01-02, and since they need no service change, no release
  may carry this before then.

## ADR-059: What each computer does is synced as its own records; note sets and usage history sync too

Status: Accepted (2026-12-03). Extends ADR-058. Changes ADR-031's
`backup.sqlite3` (migration 2: `backup_run_origins`). Code:
`SettingSource::per_device` and `observe`, `NoteSets`, `UsageHistory`,
`FolderSyncSetups`, `BackupRuns` in `src-tauri/src/account/settings.rs`;
`Backups::synced_runs`/`observe_runs`, `FolderSyncs::synced_setups`/
`set_elsewhere`, `StorageUsage::synced_history`/`apply_synced_history`,
`NotesOverlay::synced_note_sets`/`apply_synced_note_set`. Details:
[accounts.md](accounts.md#settings).

- **Context:** the maintainer asked (2026-12-03) to sync what was still
  lost on a new computer: which notes the overlay keeps open for each
  program, folder sync setups, the storage usage history and the backup
  run history.
- **Decision:**
  - Note sets: one record per set, the open notes only (the note shown
    changes with every tab click and stays per computer). A set naming a
    note not here yet is held and retried at every sync.
  - Usage history: merged. Each computer adds what it lacks and offers its
    newest 30 per account; the union converges.
  - Folder syncs and backup runs are what *a computer* did, so each
    computer owns its records (`<kind><device id>/<id>`), exports and
    deletes only its own, and is told of the others' after each sync
    instead of applying them. A folder sync elsewhere is a suggestion on
    the Sync tab, never set up by itself (a path means nothing on another
    computer; only the folder's last name is synced). Another computer's
    backup runs are recorded only if they finished after every run
    recorded here, so the history's order (ADR-051) stays the order things
    happened in; health and the schedule then count them, which also keeps
    a scheduled job from running on every computer.
- **Found on the way:** a computer joining the account applied a backup
  job before the storage accounts it names (keys sort `backup-job:` first),
  skipped it, and its next sync took the missing job for a deletion and
  removed it everywhere. Storage accounts are now applied first, and a job
  that cannot be held here yet is no opinion and retried.
- **Rejected:** syncing every backup run as one shared list (computers
  would undo each other's lists and older runs would become "the latest");
  setting up a folder sync automatically.
- **Consequences:** suggestions appear only after the first account sync
  since sotyware started; a run from elsewhere older than this computer's
  newest is not shown here; a downgrade below this version ignores
  `backup.sqlite3` (newer schema) until upgraded again.

## ADR-060: Before 2027-01-02, notes, macros and settings sync only for accounts whose user turned it on

Status: Accepted (2026-12-03). Changes when ADR-056 to ADR-059 apply.
Code: `SYNC_MORE_FROM_MS`, `SYNC_MORE_KEY`, `AccountService::syncs_more`,
`accept_sync_more` (command `account_accept_sync_more`) in
`src-tauri/src/account/mod.rs`; the Account page's **Sync these too**.
Details: [accounts.md](accounts.md#before-2027-01-02-syncing-more-is-turned-on).

- **Context:** the maintainer wants to release the full sync before
  2027-01-02. The privacy notice in force promises 30 days' notice before
  a change to what is collected applies, and the change was announced on
  2026-12-03 for 2027-01-02.
- **Decision:** a release may carry it; before the date it applies to an
  account only after its user turned it on, on the Account page, after
  reading what it sends (the notice says so). The choice is the
  account's, recorded as an encrypted vault record every computer of the
  account sees, and cannot be undone (from the date it is how sync works
  for everyone, and undoing it would need deleting data on every
  computer's behalf). Until it is on, nothing new is sent and the vault
  keeps the format older versions read.
- **Rejected:** applying it to everyone at release (breaks the notice's
  promise); a per-computer choice (the data is the account's: one
  computer's notes would reach another that never agreed); waiting for
  the date (the maintainer wants it sooner).
- **Consequences:** one command more (153). Older versions stop syncing
  with an account once it is turned on, as they would from the date; the
  card says so.

## ADR-061: Each release deploys the account service before it is published

Status: Accepted (2026-12-03). Changes how ADR-045's service is updated.
Code: the `server` job of `.github/workflows/release.yml`,
`server/ops/sotyware-deploy` (with `sotyware-deploy.test.sh`, run by
`ci.yml`), `sotyware-server version`. Setup:
[server-setup.md](../development/server-setup.md#15-deploy-from-github-on-each-release).

- **Context:** the maintainer asked (2026-12-03) for GitHub to update the
  service when a version is published, without approving each time.
  Until now it was built in WSL and installed by hand (server-setup.md
  step 12).
- **Decision:** a job of `release.yml`, after the builds and before
  `publish`, so updated apps never reach a service without the endpoints
  they need, and a failed deploy stops the release. It builds on Ubuntu
  24.04 (the VM's system) and pushes the binary over SSH with a key that
  can only run `sotyware-deploy` as root through a forced command and
  sudo rule, and a pinned host key. The script verifies the SHA-256 and
  that the binary starts, skips an unchanged binary, backs up off the host
  (ADR-047), stops the service, copies the database while nothing writes,
  installs, and rolls back binary and database when `/healthz` does not
  answer within 30 s. The key and host key live only in the
  `server-deploy` environment, which admits only `v*` tags; `prepare`
  refuses a release otherwise.
- **Rejected:** a pull from the VM (a timer polling GitHub, or a webhook
  receiver: more code on the VM, and polling); deploying after publish
  (updated apps could meet the old service); a required reviewer (the
  maintainer wants none; one can be added to the environment at any time).
- **Consequences:** whoever can push a `v*` tag can run new code on the
  VM, as they can already ship new code to every installation. SSH (port
  22) must stay reachable from GitHub's runners; keys only. A release
  whose publish fails after the deploy leaves the new service running,
  which must therefore keep serving older apps (it does: `/v1` only
  grows).

## ADR-062: On Linux an exit closes the webviews before the process ends

Status: Accepted (2026-12-09). Code: `src-tauri/src/webview_exit.rs`,
its arm in the `app.run` handler of `lib.rs`; rustix's `process` feature
(already compiled in the tree) on the Linux-only `rustix` dependency.

- **Context:** tao ends the process with `process::exit` while every
  webview is still open. Each WebKitGTK web process then sees its
  connection close and leaves its `main`, and `exit()` runs the shared
  libraries' destructors (libEGL's, Mesa's `libgallium`) while about 25
  of its threads still run. Now and then glibc finds the heap corrupt
  there and the web process dies: `SIGABRT` (`corrupted double-linked
  list`, `free(): corrupted unsorted chunks`) or `SIGSEGV` in
  `unlink_chunk` under libEGL's destructor (a core dump's stack,
  2026-12-09). Seen on GitHub's Ubuntu 26.04 runner and on a real Ubuntu
  26.04.1 GNOME desktop (Mesa 26.2.4, WebKitGTK 2.52.6): 4 of 80 quits in
  a quit loop there, each leaving an apport crash report. sotyware had
  already ended with 0, but a crash report every twentieth quit is a
  defect the user sees.
- **Decision:** on Linux, the first explicit exit request
  (`ExitRequested { code: Some(_) }`, not a restart) is held back when
  sotyware has web processes: the webview windows are destroyed, so
  WebKit closes their pages and ends the web processes in order, and a
  thread waits in `poll` on their pidfds (found as children named
  `WebKitWebProces` in `/proc`), at most 2 s, then asks for the same exit
  again, which goes through to `RunEvent::Exit` and `release_resources`
  as before. The notes overlay is told it is exiting first, so its service
  does not drive the window as it goes. Without web processes, on a
  restart, or if the thread cannot start, the exit is not held back.
- **Rejected:** destroying the windows in `RunEvent::Exit` (the event loop
  is already ending; destroying there needs GTK calls and a nested main
  loop, a direct `gtk` dependency); killing the web processes (loses
  nothing persistent today, but bypasses WebKit's own shutdown);
  environment variables that change WebKit's rendering
  (`WEBKIT_DISABLE_DMABUF_RENDERER` and the like: a different renderer for
  everyone, to avoid a crash at exit); waiting for a WebKitGTK or Mesa fix
  (not ours to schedule; it can still be reported upstream with the
  stacks).
- **Consequences:** a quit takes about 0.1 to 0.2 s longer on Linux (the
  web process's own shutdown); at most 2 s if a web process hangs, which
  is then logged. In the same quit loop on the same desktop, 0 of 80
  quits crashed with the change (and 0 of 80 with a first version), against
  4 of 80 without
  ([status](../status/status.md#webkits-web-process-no-longer-crashes-at-quit-on-gnome-2026-12-09)).
  On GitHub's runner (Xvfb, Mesa 26.2.4) it did not help: two web
  processes still crashed in one run, in `libgallium`'s destructors while
  ending in order
  ([status](../status/status.md#hosted-runs-at-2119dcb-the-web-process-still-crashes-on-the-runner-2026-12-09)).
  The network process, which commits the page's storage after sotyware
  ends, is not waited for and not touched. Windows and macOS are
  unchanged.

## ADR-063: Gold is a grow-only counter per wallet, its coins chosen by Rust

Status: Accepted (2026-12-10); the currency renamed Coins by ADR-071
(2026-12-16), the code below moved to `coins.rs`. Code: `src-tauri/src/gold.rs`,
`src-tauri/src/storage/gold.rs` (`gold.sqlite3`),
`src-tauri/src/features/gold.rs` (feature `gold-coins`),
`account::settings::GoldWallets`; page side `src/gold.ts`,
`src/goldModel.svelte.ts`, `src/GoldCoins.svelte`, `src/GoldCoin.svelte`
and the sidebar's amount. Three commands: `gold_status`,
`gold_next_coin`, `gold_collect`.

- **Context:** the maintainer asked for a currency, "gold", shown near the
  account in the sidebar: coins appear at random places on the dashboard,
  one every 1 to 60 s, and a click adds 10. Gold cannot be spent yet. It
  belongs to the sotyware account when one is signed in, else to the
  computer, and syncs between the account's computers. A single synced
  number would lose coins: two computers collecting before either syncs
  both change the same setting, and the vault's value wins (ADR-058). A
  computer's device id also changes each time it signs in again, so a
  per-device total would be counted twice.
- **Decision:**
  - *Where gold is.* Signed out, a coin adds to this computer's
    *unsynced* gold. Signed in, it adds to this computer's *wallet* in
    that account (a random id, kept per account in `gold.sqlite3`, the
    same after signing in again). The account's sync moves the unsynced
    gold into the wallet, so gold collected before signing in joins the
    account once. Signed out again, the account's gold is not shown (it
    is the account's); the unsynced gold is.
  - *Sync.* Each wallet is a per-device setting record (ADR-058,
    ADR-059), `gold:<device id>/<wallet id>` with `{ "wallet",
    "collected" }`. After each sync the other records are read and each
    wallet kept at the highest amount ever seen for it. The gold shown is
    the unsynced gold plus every wallet of the account, each counted once
    at its highest. A wallet only grows, so concurrent collecting loses
    nothing, and the old record a computer left under its previous device
    id names the same wallet and is not added twice. A coin collected for
    an account starts a sync shortly after (ADR-057). Gold syncs for
    every account from `gold::SYNC_FROM_MS`, 2027-01-09 00:00 UTC: 30
    days after the privacy notice announced it on 2026-12-10, as the
    notice promises. Before it, only for accounts that turned on syncing
    everything (ADR-060, since ADR-067; at first not even for them).
    Otherwise the account's sync leaves the `gold:` source out
    (`SettingSource::syncs_from_ms`), so nothing about gold is sent or
    read, a coin starts no sync, and each computer shows only its own
    gold; from then on, as everything else, only when the account syncs
    everything.
  - *Coins.* Rust decides: `gold_next_coin` returns a coin id and its
    wait (uniform 1 to 60 s, from the OS random generator through
    `account::crypto::random_id`), replacing any coin waiting;
    `gold_collect(id)` adds 10 only for that coin, only once its wait is
    over (100 ms tolerance), and only once. The page chooses where the
    coin is drawn, waits, shows it until it is clicked, then asks for the
    next. No coin while the window's page is not running; nothing in Rust
    runs in the background.
  - *Feature.* `gold-coins` ("Gold coins", on by default) lets coins
    appear; switched off, none appears and the one waiting goes, and the
    amount still shows. A test-profile build starts with it off (ADR-027),
    because the desktop drivers click by screen position and a coin there
    would take the click.
  - Amounts saturate at 10^15 (exact in the page's numbers); values from
    other computers that are not a plain wallet id and amount are skipped.
- **Rejected:** one synced total (loses coins on concurrent collecting);
  a per-device total keyed by device id (counted twice after signing in
  again); a new vault mechanism for counters (a per-device setting record
  already gives each computer its own record); letting the page add gold
  (`add_gold(n)`: a double click or a page bug would add gold that no
  coin gave); a timer in Rust that pushes coins to the page (a custom
  event or channel and a background task, for what the page can wait for
  itself); keeping coins on screen for a limited time (not asked).
- **Consequences:** three commands more (156), one database more
  (`gold.sqlite3`, listed in the test profile's acknowledgement), one
  vault kind more (`gold:`, in `KNOWN_KINDS` and `SETTING_KINDS`; older
  versions keep it as an unknown kind). Gold collected for an account but
  not yet synced stays in that account's wallet on this computer; it
  reaches the vault the next time this computer syncs with that account.
  A damaged `gold.sqlite3` cannot be read, so this computer's wallet is
  left in the vault as it is. If the file is deleted while this computer
  stays signed in, a new wallet replaces the old one: the gold collected
  since the last sync is gone, and the next sync removes the old wallet's
  record (a per-device record this computer no longer exports). The other
  computers keep counting it (a wallet they saw never goes down); this
  one no longer does.
  The privacy notice announces gold as its own change, applying from
  2027-01-09, or earlier with "Sync these too", which lists it (ADR-067).

## ADR-064: Google Calendar is linked through the browser and its link synced as a setting

Status: Accepted (2026-12-11). Code: `src-tauri/src/calendar/`
(`model.rs` pure rules, `google.rs` HTTPS to Google, `mod.rs`: `Calendar`
managed state and seven commands), `src-tauri/src/features/calendar.rs`
(feature `calendar`), `account::settings::CalendarLink`; page side
`src/calendar.ts` and `src/CalendarCard.svelte` on the Overview. Commands:
`calendar_status`, `calendar_link`, `calendar_cancel_link`,
`calendar_unlink`, `calendar_events`, `calendar_save_event`,
`calendar_delete_event`. Details: [calendar.md](calendar.md).

- **Context:** the maintainer asked for today's calendar on the Overview
  page, from their Google Calendar, linked with sotyware and with the
  sotyware account, and for editing events in sotyware if possible.
  Google's API needs an OAuth 2.0 client of the maintainer's Google Cloud
  project and the user's consent; its token gives access to the user's
  calendars, so it is a credential.
- **Decision:**
  - *Linking.* OAuth 2.0 for installed apps: Rust opens Google's sign-in
    in the default browser (as the feedback links, ADR-049) with a PKCE
    challenge and a random `state`, and receives Google's answer on a
    port of 127.0.0.1 opened for that sign-in only (Google's "loopback IP
    address" redirect for desktop clients). Only a request with that
    `state` ends it; each connection is served on its own task, so a
    browser's idle pre-connection cannot hold it up. Five minutes at
    most; the user can cancel. Rust exchanges the code for a refresh
    token. The page never sees a code or a token.
  - *Scopes:* `calendar.calendarlist.readonly` (which calendars there are
    and which the user shows) and `calendar.events` (their events, read
    and write). Not the Google profile (the primary calendar's id gives
    the address shown), not the calendars' settings or sharing.
  - *The link* (refresh token, the Google account's address, when) is
    kept in the OS credential store as entry `google-calendar` beside the
    account's (ADR-017, ADR-032), never in a file; access tokens stay in
    memory. Unlinking asks Google to revoke the token, then forgets it.
  - *With the sotyware account,* the link is a setting record
    `calendar-link:google` (ADR-058) holding the refresh token, inside the
    end-to-end encrypted vault: the account's other computers show the
    same calendar without linking again, and unlinking on one (a deleted
    record) unlinks on all. Linking or unlinking starts a sync (ADR-057).
    It syncs from `calendar::SYNC_FROM_MS`, 2027-01-10 00:00 UTC, 30 days
    after the privacy notice announced it on 2026-12-11, as the notice in
    force promises, and earlier for accounts that turned on syncing
    everything (ADR-067); from then on only when the account syncs
    everything (ADR-060), as gold (ADR-063).
  - *Reading.* One day at a time (the page's local day as RFC 3339 times,
    at most 31 days), the primary calendar and those the user shows in
    Google Calendar, at most 20 calendars and 250 events each, recurring
    events expanded. A calendar that cannot be read is named, the others
    shown.
  - *Editing.* Add, change (PATCH) and delete through Google, a change or
    deletion with the event's `etag` in `If-Match`: an event changed
    elsewhere meanwhile is refused (412), never overwritten, as sotyware
    never overwrites files (ADR-021, ADR-026). Only events the user may
    change are editable: in a calendar they own or write, organised by
    that calendar (or whose guests may change it), of the plain kind
    (not birthdays, working locations, events from Gmail), not locked.
    A change to one occurrence of a repeating event changes that one only.
  - *The client* (id and secret of a "Desktop app" client) is compiled in
    from `SOTYWARE_GOOGLE_CLIENT_ID` and `SOTYWARE_GOOGLE_CLIENT_SECRET`
    (repository variables in the release workflows: Google treats a
    desktop client's secret as public, it ships in every copy; PKCE
    protects the sign-in). Without them the card says this build cannot
    link. Debug and test-profile builds also read them, and Google's
    addresses, from the environment (tests, development).
  - *Feature* `calendar` ("Calendar", on by default): reading and editing
    only while it runs; the status, linking and unlinking always.
- **Rejected:** a server-side link at the account service (the service
  would hold a token to the user's calendars it could read; the vault
  keeps it unreadable to us); a per-computer link only (the maintainer
  asked for it with the account); a custom URL scheme redirect (needs
  registration per platform, and any app can claim a scheme); the
  read-only scope (no editing); `calendar` (full) scope (more than
  needed: sharing and settings); ICS subscription URLs (read only, and a
  secret address that cannot be revoked per app); overwriting on a
  conflict.
- **Consequences:** seven commands more (163), one credential store
  entry, one vault kind (`calendar-link:`, in `KNOWN_KINDS` and
  `SETTING_KINDS`; older versions keep it as an unknown kind), tokio's
  `net` feature (already compiled in the tree through reqwest and hyper).
  The app now connects to Google (`accounts.google.com` in the browser,
  `oauth2.googleapis.com`, `www.googleapis.com`) when the user links a
  calendar and while the card shows it: listed in the privacy notice.
  Until the maintainer's Google project is verified by Google for these
  scopes, at most 100 test users can link and Google ends their links
  after 7 days ([limitations.md](../status/limitations.md#calendar-adr-064)).

## ADR-065: A backup job can back up folders on this computer; Guild Wars 2's add-ons are the first preset

Status: Accepted (2026-12-14). Code: `src-tauri/src/backup/` (`model.rs`:
`FolderSource`, `FolderRoot`, `Preset`; `engine.rs`: `Source::Folders`,
`list_folders`, `transfer_file`), `src-tauri/src/gw2/` (`model.rs` pure
rules: which files are kept, the registry's install path; `mod.rs`: the
game's folders and two commands; `watch.rs`: a backup when the game
closes), `automation::native::{window_process, wait_for_exit}` (Windows),
the `backup-scheduler` feature; page side `src/backup.ts`,
`src/Gw2BackupForm.svelte` and `src/Backup.svelte`. Commands:
`find_gw2_folders`, `save_gw2_backup_job`. Details:
[backup.md](backup.md#backups-of-folders-on-this-computer-guild-wars-2).

- **Context:** the maintainer wants their Guild Wars 2 add-ons and add-on
  settings backed up by sotyware rather than by a script. On their
  computer that is the game folder's `addons/` (about 330 MB, the Nexus
  loader's ~30 add-ons and their settings) and `d3d11.dll`, Blish HUD's
  settings and arcdps' mechanics under `Documents/Guild Wars 2/addons/`,
  keybind profiles, graphics settings and screenshots; never the 92 GB
  game archive, 21 GB of arcdps combat logs, update leftovers, caches or
  `Local.dat` (the saved login). Backups (ADR-031) only read a bucket;
  folder sync (ADR-043) keeps one folder and a bucket the same both ways,
  and these files are in three folders.
- **Decision:**
  - A backup job's source is a bucket or, new, a **folder source**: named
    folders on this computer (`install`, `documents`, `appdata`) and a
    **preset** that says which files in them are kept. Each file is the key
    `<folder name>/<relative path>`; everything after the listing is the
    run of ADR-031: blobs by SHA-256, one manifest per run, verification,
    retention, health, the change check and restores that never overwrite.
  - *Listing:* the folders are walked without following links; a missing
    required folder (the game folder) stops the run, a missing optional one
    adds nothing. A file is unchanged when its size and modification time
    (RFC 3339 with the file system's precision, in the entry's
    `lastModified`; `etag` stays empty) equal the previous snapshot's, and
    is then neither read nor sent.
  - *Reading:* a file is copied into a spool file while it is hashed; when
    its size or modification time changed meanwhile (the game or an add-on
    writing it), that file fails and the run ends partial, so no manifest
    describes a half-written state.
  - *Manifest:* `source.provider` is `local-folders`; endpoint, bucket and
    prefix stay empty. A manifest still holds no local path; the keys say
    which folder a file came from. The standalone restore tool needs no
    change.
  - *The Guild Wars 2 preset* (`gw2::model::included`): at the game
    folder's top the loaders and ReShade files (`d3d11.dll`, `dxgi.dll`,
    `d3d9.dll`, `*_chainload.dll`, `addonLoader.dll`, `*.ini`),
    `addons/` without `common/` (shared download cache) and `Nexus/Temp/`,
    `reshade-shaders/`, and `bin64/d3d9.dll` and `bin64/arcdps.ini` (very
    old arcdps); in Documents `addons/` and, as chosen, `InputBinds/` and
    `Screens/`; in `%APPDATA%` the `GFXSettings.*.xml` files when chosen.
    Never anywhere: `*.dll_*`, `*.old_*`, `*.tmp`, `*.log`, `*.dmp`,
    `logs/`, `arcdps.cbtlogs/`, `Local.dat`. Names compare without case.
    The three choices default to on.
  - *Finding the folders:* the game folder from the registry
    (`HKLM\SOFTWARE\ArenaNet\Guild Wars 2`, value `Path`, the full path
    of `Gw2-64.exe`, checked on the maintainer's computer), else four
    usual places (Program Files, Steam), else a folder the user chooses in
    a dialog Rust opens (it must hold `Gw2-64.exe`). Documents and
    `%APPDATA%` through Tauri's path resolver (so a Documents folder moved
    to OneDrive is followed), each plus `Guild Wars 2`. The paths are fixed
    in the job when it is saved and found again when it is edited.
  - *When the game closes* (Windows): while the `backup-scheduler`
    feature runs and a Guild Wars 2 job asks for it, a third instance of
    the automation input backend reports the window in front (ADR-055's
    WinEvent hook, no polling). When a `Gw2-64.exe` window comes to the
    front, a thread waits for its process (`OpenProcess(SYNCHRONIZE)`,
    `WaitForSingleObject`). 30 seconds after the last game process ended,
    if none started meanwhile, each such job runs as an unattended
    "Back up now" (it waits up to 30 minutes for another backup task to
    end; one that cannot start is recorded as a failed run). The pause lets
    the add-ons finish writing and a launcher hand over to a new process.
    Elsewhere the option is off with a note.
  - *Not synced:* a job with a folder source names this computer's paths,
    so the sotyware account never exports it or its runs; a synced job
    with the same id neither replaces nor deletes it, and is left in the
    vault as it was (no opinion). The bucket form refuses to change it.
  - *Commands:* `find_gw2_folders` (where the folders are, how the game
    folder was found, whether "when the game closes" works here) and
    `save_gw2_backup_job` (create or change; `chooseInstall` opens the
    folder dialog first, `null` when cancelled). They and `list_backups`
    return the game's folders, a new exception to "only the folder sync
    commands return a local path" (ADR-043): the page shows the folders
    the backup reads. The page still never sends a path.
- **Rejected:** a PowerShell script or scheduled task (outside sotyware,
  no verification or health); folder sync of each folder (two-way: a
  deletion in the bucket would delete add-on files, and three syncs for
  one game); a plain dated copy to a local folder (the maintainer chose
  the bucket: no deduplication, verification or retention, and on the
  same disk); a timer that looks for the game's process (polling; AGENTS'
  rules); following the window's destruction (the launcher shares
  `Gw2-64.exe` and the game hides a window at exit, ADR-055's roadmap
  note); restoring into the game's folders in place (restores never
  overwrite, ADR-031; the user copies the restored folders back with the
  game closed); a general "back up any folder" form (only Guild Wars 2 is
  asked for; the folder source is ready for another preset).
- **The destination is asked for, and blobs are listed, not asked
  about one by one** (2026-12-14, after a first look at the maintainer's
  folders: 3,942 files, 413 MB). The form chooses no bucket for the user:
  the bucket (one storage account each) and the folder in it, with a
  folder picker over that bucket. A game folder is thousands of small
  files, and a backup sent a `HeadObject` per new blob before uploading
  it and one per blob of the snapshot in the quick verification after
  every run: about 15,000 Backblaze class B transactions for the first
  backup and 3,900 for each later one, far above the account's free daily
  cap of 2,500, so the job would have failed every day. Every backup (not
  only these) now lists the repository's blobs once per run and per
  quick verification (one class C transaction per 1,000) and checks name
  and size against the listing. The upload keeps its own existence check
  and its check afterwards (ADR-021), so a first backup still costs two
  class B transactions per file; a run that changes nothing costs a
  handful. Given up: the quick verification's comparison of each blob's
  `sotyware-sha256` metadata with its name; it caught only an object
  written under a blob's name by something else, and the full
  verification, which reads every blob, still catches any damage.
- **Consequences:** two commands more (165), `Win32_System_Registry` named
  in `windows-sys` (already compiled in the tree through tao), one more
  input-backend thread on Windows while such a job asks to run when the
  game closes. Waiting for the game was not run against the real game,
  and the job has not been run on the maintainer's folders
  ([limitations.md](../status/limitations.md#guild-wars-2-backups-adr-065)).

## ADR-066: The volume mixer sets volumes through the platform's audio API, asked only by its page

Status: Accepted (2026-12-14). Code: `src-tauri/src/mixer/` (`model.rs`
pure rules: channel ids, levels, one channel per program; `wasapi.rs`:
Windows; `pulse.rs`: Linux; `mod.rs`: `VolumeMixer` managed state, the
`AudioBackend` trait, three commands), the built-in feature
`volume-mixer` (`features/volume_mixer.rs`); page side
`src/volumeMixer.ts` and `src/VolumeMixer.svelte`, the sidebar's **Volume
Mixer** (Ctrl+6). Commands: `volume_mixer`, `set_mixer_level`,
`set_mixer_muted`. Details:
[features.md](features.md#volume-mixer).

- **Context:** the maintainer asked for a volume mixer in sotyware: the
  computer's volume and each program's, changed from the dashboard, the
  sliders following the mouse wheel.
- **Decision:**
  - *What is shown:* the default output device's own volume (the master
    volume) and one channel per program with an audio stream on it (on
    Linux, on any sink). A program's sessions or streams are one channel,
    grouped by process (Windows' "System sounds" first): its level is the
    highest of them, it is muted only if all are, and setting it sets every
    one, so they agree again. Levels are whole percent from 0 to 100; a
    PulseAudio or PipeWire level above 100 % reads as 100, and sotyware
    never sets one above.
  - *Windows:* the Core Audio interfaces Windows' own mixer uses, on the
    default render endpoint (`eConsole`): `IAudioEndpointVolume` for the
    output (`SetMasterVolumeLevelScalar`, `SetMute`) and
    `IAudioSessionManager2`'s sessions (`ISimpleAudioVolume`), expired ones
    left out. A program is named by its session's display name, else its
    executable's file name (`QueryFullProcessImageNameW`). These are COM
    interfaces, which `windows-sys` does not bind, so the `windows` crate
    is a direct dependency now; the same version (0.62) is already in the
    tree through webview2-com and tao, and only its audio, device-property
    and process modules are compiled in addition. Each call enters the
    multithreaded apartment for its duration on its blocking thread and
    asks for the default device again.
  - *Linux:* `pactl`, the command-line client of PulseAudio that
    PipeWire's `pipewire-pulse` serves too, with its JSON output (`-f
    json`, PulseAudio 16 or later): `info` (the default sink), `list sinks`
    and `list sink-inputs`; `set-sink-volume`/`set-sink-mute` on
    `@DEFAULT_SINK@` and `set-sink-input-volume`/`set-sink-input-mute` for
    each stream of a program. No client library is linked; parsing is
    plain code with unit tests. Without `pactl`, a sound server or a new
    enough `pactl`, the page says why instead of showing the mixer.
  - *macOS:* no backend; the feature fails to start there with the reason,
    and is off by default (on by default on Windows and Linux).
  - *Asked only by its page:* nothing runs in the background and no level
    is stored; the system keeps them. The page reads the volumes when it
    opens, when the window gets focus or becomes visible, and on
    **Refresh**; switched off, the commands refuse and nothing is read.
  - *The wheel:* over a slider (its track and the number next to it), the
    page takes the wheel from scrolling: one notch up raises by 1 %, down
    lowers by 1 % (the finest step a level has; Windows' own volume flyout
    moves 2 %, which the maintainer found too coarse), a touchpad's small
    movements add up to a notch (`wheelSteps`). Levels go to Rust one
    request at a time per channel, only the latest waiting
    (`LevelSender`), so a fast wheel or a dragged slider ends at the last
    level asked for.
- **Rejected:** a timer that reads the volumes again (polling; AGENTS'
  rules), and Core Audio's change notifications (`IAudioSessionEvents`,
  `IAudioEndpointVolumeCallback`) for now: implementing COM callbacks and
  a channel to the page for a page open now and then; `libpulse-binding`
  (a C library linked into every Linux build, where `pactl` is installed
  with the sound server); `amixer`/ALSA (no per-program volume, and the
  default device is PipeWire's or PulseAudio's anyway); every output
  device at once (only the default one is asked for; Windows' own Settings
  switch it).
- **Consequences:** three commands more (168); `windows` 0.62 a direct
  Windows dependency. The Windows backend set and restored real volumes
  once (an opt-in test); the Linux one and the page in the app ran
  against fakes only; a change made outside sotyware shows at the next
  read; on Linux each read runs `pactl` three times
  ([limitations.md](../status/limitations.md#volume-mixer-adr-066)).

## ADR-067: "Sync these too" also turns on gold and the calendar link early

- **Status:** accepted, 2026-12-16. Changes part of ADR-063 and ADR-064.
- **Context:** gold (ADR-063) and the Google Calendar link (ADR-064) were
  announced in the privacy notice after "Sync these too" (ADR-060), each
  with its own date 30 days later (2027-01-09, 2027-01-10), and at first
  even accounts that had turned on syncing everything had to wait for
  them. A user who signed in on a second computer expected the gold of
  the first to follow, as their notes did. The maintainer asked for
  everything sync can carry to be part of the opt-in.
- **Decision:** a setting kind with a date of its own
  (`SettingSource::syncs_from_ms`) syncs before that date for an account
  whose user turned on syncing everything: `AccountService::sync_with`
  keeps such a source when the vault, its last synced copy or this
  computer's state holds the opt-in (`sync-more:account`, ADR-060), else
  only from its date. A coin collected for such an account starts a sync
  (`Gold::opted_with`, `AccountService::sync_more_turned_on`). The
  Account page's opt-in lists gold and the calendar link, with their
  dates for everyone else; the privacy notice says "Sync these too" turns
  them on earlier. For an account that did not opt in nothing changes:
  gold from 2027-01-09, the link from 2027-01-10, as announced.
- **Rejected:** moving the dates earlier for everyone (breaks the 30 days
  the notice promised for these changes); a separate switch per kind
  (one opt-in is what the user asked for, and the existing record already
  reaches every computer of the account).
- **Consequences:** an account that turned on "Sync these too" before
  this version starts syncing gold and the calendar link as soon as a
  computer runs it; its user agreed to an opt-in that did not list them,
  so the release notes name the change and the notice's "Last changed"
  records it. Between 2027-01-02 and 2027-01-09 the opt-in card is no
  longer shown (everything else syncs for everyone), so gold then waits
  for its date for accounts that did not opt in.

## ADR-068: Without `pactl`, the Linux volume mixer uses `pw-dump` and `wpctl`

- **Status:** accepted, 2026-12-16. Changes part of ADR-066.
- **Context:** ADR-066's Linux backend drives `pactl`. Stock PipeWire
  systems (Ubuntu 26.04 with GNOME, and Fedora) run `pipewire-pulse` but
  do not install `pactl` (package `pulseaudio-utils`), so the page only
  said it was unavailable there; the maintainer met this on their Ubuntu
  machine.
- **Decision:** a second Linux backend, `mixer/pipewire.rs` (`Wpctl`),
  used when `pactl` is not on `PATH` but `wpctl` (WirePlumber) and
  `pw-dump` (PipeWire) are; `pactl` keeps priority where it is installed.
  The choice is made again on every call (`mixer::Linux`, a look at
  `PATH` without starting a process), so a tool installed while sotyware
  runs is used at the next read. `pw-dump` lists the graph as JSON: the
  default sink from the `default` metadata, the programs as
  `Stream/Output/Audio` nodes without a `node.link-group` (loopbacks and
  filters are not programs), their process id from the node or else its
  client (native PipeWire programs set it only on the client). Levels and
  mutes go through `wpctl get-volume`, `set-volume` and `set-mute` (on
  `@DEFAULT_AUDIO_SINK@` for the output, on each node of a program), not
  through the nodes' `Props`: WirePlumber resolves where a volume really
  lives (a Bluetooth output's default sink is a loopback whose own volume
  stays at 100 % while the device's is on an internal node behind it).
  `wpctl`'s scale is cubic, like `pactl`'s percent, so both show the same
  levels. Without either set of tools the page names both.
- **Rejected:** reading `channelVolumes` from `pw-dump` (wrong for
  loopback and filter sinks, as above); `wpctl status` (text for people,
  not for parsing); a PulseAudio or PipeWire client library (ADR-066's
  reasons); asking users to install `pulseaudio-utils` (the page would not
  work on a stock install).
- **Consequences:** each read runs `pw-dump` once and `wpctl` once per
  stream plus once for the output; a program's change runs `pw-dump` once
  more to find its nodes. Run on real PipeWire 1.6.2 (Ubuntu 26.04, a
  Bluetooth headset and a `pw-play` stream) through the opt-in test
  ([status](../status/status.md#volume-mixer-without-pactl-2026-12-16)).

## ADR-069: Deleting an account needs the key proof and is carried out a week later

- **Status:** accepted, 2026-12-16. Changes part of ADR-032 and ADR-048.
- **Context:** `DELETE /v1/account` asked only for the password, from any
  signed-in session, and deleted at once. Anyone with the password, or
  with the mailbox (through a password reset), could remove the vault and
  every sync item at the service in one request; the computers keep their
  local copies, but getting the account back meant a manual restore from
  the service's backups. Everything else that changes the vault already
  needs the key proof.
- **Decision:** once sync is set up (`key_proof_hash` set), the request
  must carry the key proof, so only a computer holding the account key
  can ask; without one the service answers `403 key-proof-needed`, with
  a wrong one `403 wrong-key`. An account without sync has nothing
  encrypted to protect and still needs the password only. The service
  then does not delete: it records `accounts.deletion_due_ms` (migration
  4) at `DELETION_GRACE_MS`, 7 days, later and answers `202
  {deletionDueMs}`; a second request keeps the first date. Until then the
  account works as before, `GET /v1/account` reports the date, and any
  signed-in session can cancel it with `DELETE /v1/account/deletion` (a
  computer that is not unlocked too: keeping an account is never
  harmful). The hourly purge (ADR-048) deletes the accounts that are due,
  each with a mail and an `account-deleted` event; the request and the
  cancellation are mailed and logged too (`deletion-requested`,
  `deletion-cancelled`). On the desktop, `AccountService::delete` sends the
  proof when this computer holds the key and returns the date, the
  status carries `deletionDueMs`, the Account page shows a notice with
  **Cancel deletion** on every computer of the account (new command
  `account_cancel_deletion`), and nothing is cleared locally until the
  account is gone.
- **Rejected:** deleting at once with the proof only (a computer in the
  wrong hands, or a slip, still loses everything at once); a cancel link
  in the mail (the service has no web pages, and whoever reads the
  mailbox could already reset the password); signing the computer out
  when it asks (the cancel button would then need a new sign-in first);
  making the grace period a setting (one rule is easier to explain in the
  privacy notice).
- **Consequences:** an account is removed from the live database up to 7
  days and an hour after the request, and from the backups 31 days after
  that; the privacy notice says so. Clients from before this decision
  (`v0.1.2` to `v0.1.11`) cannot delete an account with sync set up (they
  show the service's message to update) and, for one without, sign out
  locally believing it deleted while the mail gives the date. A computer
  still signed in when the deletion is carried out finds its session
  ended, as after a revocation. A deletion asked of the operator by email
  (privacy notice) is not bound by the week.

## ADR-070: The account service is checked from outside by a scheduled GitHub workflow

- **Status:** accepted, 2026-12-16.
- **Context:** the service runs on one VM with no redundancy (ADR-045),
  and nothing noticed when it stopped answering: the backup monitor
  (ADR-047) only sees the backups, from the VM itself. An outage, an
  expired certificate or a broken DNS record would reach the maintainer
  only through a user.
- **Decision:** `.github/workflows/uptime.yml` runs every 15 minutes (and
  by hand) on a GitHub runner, outside Google Cloud, and calls
  `server/ops/sotyware-uptime`: `GET /healthz` over HTTPS with the
  certificate verified must answer `status` and `database` ok (the
  handler queries SQLite), and the certificate must stay valid 14 more
  days (Caddy renews at 30, so fewer means its renewal fails). A failure
  is tried three times a minute apart, longer than a deploy's restart
  (ADR-061). A failed scheduled run is mailed by GitHub. With the
  repository secret `SOTYWARE_UPTIME_PING_URL`, each run also pings a
  healthchecks.io check (the same free account as the backups), on
  failure its `/fail` with the reason, so an alert also comes when GitHub
  stops running the schedule. The script has a self-test with stubs in
  `ci.yml`'s account service job.
- **Rejected:** a check on the VM (would not see DNS, the firewall, Caddy
  or the VM being gone); a hosted uptime service such as UptimeRobot (a
  new account and another party for the one-person operation, while
  GitHub and healthchecks.io are already used; checks every 5 minutes
  would be its only gain); Google Cloud Monitoring uptime checks (billed
  beyond a free quota and alerting tied to the same provider as the VM).
- **Consequences:** an outage is reported after up to about half an hour
  (15-minute schedule plus the retries; GitHub may start scheduled runs
  late). The healthchecks.io alarm needs its secret set by hand
  ([server-setup.md](../development/server-setup.md#16-uptime-monitoring)).
  Disk space, memory and the mail relay stay unwatched. A public
  repository's schedule stops after 60 days without activity; the second
  alarm catches that.

## ADR-071: The currency is called Coins; stored names keep "gold"

- **Status:** accepted, 2026-12-16. Amends ADR-063.
- **Context:** the maintainer asked for the currency collected on the
  dashboard to be called **Coins**, with the capital letter, everywhere.
  Its old name is also in places older versions read: the database file
  `gold.sqlite3`, the vault records `gold:<device>/<wallet>` that every
  version from `v0.1.9` syncs and merges, and the feature id
  `gold-coins` that keys the saved switch in `preferences.sqlite3` and
  in the vault.
- **Decision:** every name a person reads, and every name in the code,
  says Coins: the sidebar ("1,230 Coins"), the coin's button ("Collect a
  coin, 10 Coins"), the feature ("Coins" in Settings), the Account page,
  error messages, the documentation and the privacy notice; the modules
  `coins.rs`, `storage/coins.rs`, `features/coins.rs`, the types `Coins`,
  `CoinStore`, `CoinsStatus`, `CoinWallets`, `CoinsModel`, the commands
  `coins_status`, `coins_next_coin`, `coins_collect` (their permissions
  renamed with them; page and Rust ship together, so nothing else calls
  the old names). The status field that says whether coins appear is
  `appearing`, no longer `coins`. The stored names stay: `gold.sqlite3`,
  its tables, the `gold:` record kind and the feature id `gold-coins`,
  each with a comment that says why.
- **Rejected:** renaming the stored names with a migration (a new
  `coins:` record kind would hide each wallet from computers still on an
  older version, which would show a smaller sum and could not merge the
  two kinds; renaming the feature id would forget every saved switch and
  split the synced one; moving the database file gains nothing the user
  sees); keeping the code's names and changing only the text (two names
  for one thing in every file that touches it).
- **Consequences:** the old name stays visible only as the database's
  file name in sotyware's data folder. The privacy notice's announcement
  of 2026-12-10 now names the currency Coins and says it was called gold
  then; what syncs and when is unchanged.

## ADR-072: A NAS on the local network is a provider profile that may use plain HTTP there

- **Status:** accepted, 2026-12-16.
- **Context:** the maintainer will use a UGREEN DXP2800 NAS and wants
  Cloud Storage to treat it like Backblaze. sotyware speaks only S3
  (ADR-016). No S3 server built into UGOS Pro was found; the NAS runs
  Docker, where S3 servers such as MinIO or Garage run. Such a server is
  reached at an IP address or a local name, usually over plain `http`,
  which `check_endpoint` refused for anything but this machine, and
  virtual-hosted addressing cannot work with an IP address.
- **Decision:** a fourth profile, `nas` ("NAS on your network"): a custom
  endpoint, path-style addressing, Amazon S3's limits and the same
  capabilities as `s3-compatible` (the server is not known, so nothing is
  established), and a new profile field `local_network`. With it, plain
  `http` is accepted for a host on the local network
  (`account::is_local_network_host`): a private or link-local IPv4
  address (RFC 1918, RFC 3927), a unique-local or link-local IPv6
  address, a name without a dot, or a name ending in `.local`,
  `.home.arpa`, `.internal` or `.lan`. The name is not resolved. Every
  other host still needs `https`, and the other profiles keep plain `http`
  to this machine only. `https` uses the operating system's root
  certificates as before, so a NAS's self-signed certificate works once
  the system trusts it. A `local_network` profile gets no cost estimate
  (usage only, "no storage bill"); the account form shows a LAN example
  and a hint; the Snapshots tab says the NAS's own snapshots are made on
  the NAS.
- **Rejected:** allowing plain `http` to any host for `s3-compatible`
  (signed requests and data in the clear across the internet); a switch
  in the form to allow it (one more choice to get wrong, and a NAS is the
  only case found); trusting a NAS's certificate inside sotyware
  (certificate pinning UI, a second trust store beside the system's); a
  UGREEN-specific profile (nothing in sotyware depends on the NAS's brand,
  only on the S3 server it runs, which the user picks); allowing the
  carrier-grade NAT range `100.64.0.0/10` that some VPNs use (also used
  by ISPs between customers).
- **Consequences:** on a home network files travel unencrypted; the
  secret key itself is never sent (SigV4 signs with it). A local name
  that the user's DNS points to a public address would also be accepted
  over `http`. Nothing was run against a real NAS or a real MinIO or
  Garage server; the user guide is [user/nas.md](../user/nas.md).

## ADR-073: An update does not bring back a desktop shortcut the user deleted

- **Status:** accepted, 2026-12-16.
- **Context:** the maintainer saw a desktop icon come back on Windows
  after an update. Their installation is the MSI (`v0.1.0` at
  `D:\Program Files\sotyware`), and an MSI installation updates through
  the MSI (`windows-x86_64-msi`, ADR-033). Tauri's WiX template installs
  its desktop shortcut component in every installation, and every update
  is a major upgrade that installs the new product anew, so the shortcut
  is created again even if the user deleted it. Tauri's NSIS template
  already skips the desktop shortcut when the updater passes `/UPDATE`.
  The Linux packages make no desktop icon, and on macOS the app bundle is
  swapped in place.
- **Decision:** the MSI is built from `src-tauri/windows/main.wxs`
  (`bundle.windows.wix.template`), Tauri's template of tauri-bundler
  2.10.4 (`@tauri-apps/cli` 2.12.4) with two marked changes: an AppSearch
  property `SOTYWARE_DESKTOP_SHORTCUT` set when `sotyware.lnk` is in
  `[DesktopFolder]` (the public desktop, as the package is per machine),
  and the condition `NOT WIX_UPGRADE_DETECTED OR
  SOTYWARE_DESKTOP_SHORTCUT` on the shortcut's component. A first
  installation still creates the shortcut; an update creates it only
  while it is there, so a kept shortcut stays owned and is removed on
  uninstall, and a deleted one stays deleted. `scripts/check-wix-template.mjs`
  fails in `test:headless` when the installed CLI is not the one the copy
  was taken for (its bundler may have changed the template), and checks
  the built MSI's tables in `release-build.yml`.
- **Rejected:** dropping the MSI's desktop shortcut altogether (an update
  would remove the shortcut of everyone who kept it); a custom action to
  delete it after an update (runs code in the installer, and would remove
  shortcuts users kept); dropping the MSI from the releases (existing MSI
  installations would get no update); asking MSI users to switch to the
  NSIS setup (two installations side by side).
- **Consequences:** the template is a copy to carry over by hand when the
  Tauri CLI changes. The change takes effect from the first update whose
  new version was built with it (the installer of the version being
  installed decides). Not yet run on Windows: the condition is checked in
  the built MSI's tables by the release build, the behaviour on a real
  update is not.

## ADR-074: The Backpack shows collected items in slots arranged by the user, kept on this computer

- **Status:** accepted, 2026-12-16. Extends ADR-063.
- **Context:** the maintainer asked for an inventory, the **Backpack**,
  showing what the user has collected in sotyware: for now only Coins, in
  one slot with no maximum. Stacks are dragged to other slots; Alt held on
  release asks how many to move, so one item can fill several slots; two
  stacks of the same item dropped on each other merge; hovering an item
  shows its information; nothing can be deleted yet. The Coins themselves
  are kept by `coins.rs` (unsynced Coins plus one wallet per account) and
  change under the Backpack: a coin collected, a sync, signing in or out.
- **Decision:** `crate::backpack::Backpack` (managed state) keeps only the
  *arrangement*, which slot of 40 holds how many of which item, in its own
  file `backpack.sqlite3` (table `slots`). Every read checks it against
  the Coins shown (`arrange`): Coins collected since go into the first slot
  holding Coins (else the first empty slot), Coins no longer there leave
  the last slots holding Coins first, so the slots always add up to the
  Coins and the same arrangement comes back after signing out and in.
  Reading writes nothing. Two commands: `backpack_contents` (the slots,
  each with the item's name, description, count and total) and
  `backpack_move` (`from`, `to`, an optional `count`): Rust checks the move
  (`apply_move`: a whole stack onto an empty slot, merged onto the same
  item or swapped with another; part of one only onto an empty slot or the
  same item) and saves the result. Not a feature: nothing runs, and the
  Backpack shows what was collected even while coins do not appear. The
  sidebar's Coins became the **Backpack** link with the amount beside its
  name. The page drags with pointer events, since Tauri's file drop
  handling takes HTML drag and drop on Windows, and has the same moves on
  the keyboard (Enter picks up, arrows, Enter or Alt+Enter puts down).
- **Rejected:** a table in `gold.sqlite3` (an older version refuses a
  database with a newer schema, so going back to one would lose the
  Coins); keeping the arrangement in the page's `localStorage` (Rust keeps
  every other state, and could not check a move); storing every stack's
  count and treating the Coins as their sum (the Coins are kept and synced
  by `coins.rs`; two sources of one amount would disagree); syncing the
  arrangement (it is per computer, and the amounts it divides differ per
  account until Coins sync for everyone); HTML drag and drop.
- **Consequences:** two more commands (171). The arrangement is not
  synced: another computer shows its own. Alt with a drag may be taken by
  the window manager on some Linux desktops before the page sees it; the
  keyboard's Alt+Enter still splits. A new item needs an id, an entry in
  `item_info`, its picture on the page and its own rule in `arrange`.

## ADR-075: The coin is a 3D model played as pre-rendered sprite sheets

- **Status:** superseded by [ADR-086](#adr-086-the-coin-is-a-flat-picture-again).
  Accepted 2026-12-21; amended 2026-12-23 (60 fps, a new
  `idle`, whole device pixels; sheets cut, ADR-084). Extends ADR-063 and ADR-074.
- **Context:** the maintainer asked for a 3D coin made in Blender, looking
  as close as possible to `src/assets/coins/coin.png`, with animations for
  what happens to a coin in sotyware: appearing on the dashboard, waiting,
  the pointer over it, being collected, and in the Backpack being picked
  up, carried and put down. The page had a flat picture with CSS
  animations (`coin-in`, `coin-bob`, a brighter hover).
- **Decision:** the model is built by a script,
  `design/coin-3d/build_coin.py` (Blender 5.3.1, run headless): a thick,
  slightly irregular coin with a low rim, worn relief, scratches, the
  picture's gouge and a dark edge, in the picture's pose, with seven
  animations that start and end on shared poses (rest, hover, held) so
  they chain without a jump: `spawn`, `idle` (loops), `hover`, `collect`,
  `lift`, `held` (loops), `drop`. Cycles renders each twice, the coin
  alone and its shadow alone (a shadow catcher, the key light the only
  one casting it, faded out before the frame's edges so no square border
  shows), so the page can move or hide the shadow on its own;
  `export_app_sprites.py` writes them to `src/assets/coins/sprites/` as
  WebP sprite sheets (`coin-<name>`, 192 px frames; `shadow-<name>`,
  96 px; 10 a row, 60 fps) with `sprites.json` (frame counts, loops, the
  length of `spawn`'s fall, how far `idle` floats along `hover`, where the
  coin sits in a frame). The page
  plays them, nothing is rendered at run time:
  `src/coinSprite.ts` holds the pure rules (which frame a step shows,
  where a reversed animation picks up, where the frame goes around the
  coin) and `src/CoinSprite.svelte` shows one frame as a background
  position, stepped by `requestAnimationFrame` only while an animation
  runs or loops. `CoinLayer.svelte` plays `spawn`, its coin falling from
  above the top of the window (the page continues the rendered fall with
  the same ease) while its shadow grows on the spot, then `idle`, `hover`
  while the pointer or the focus is on the coin (reversed from the frame
  shown when it leaves), and `collect` in a copy left where the collected
  coin was. The Backpack shows a coin at rest in its slot, `lift` then
  `held` for a stack picked up (the dragged ghost, without a shadow since
  it is carried over the page; the keyboard's Enter, in its slot) and
  `drop` where one is put down (also after Escape), its shadow fading in. With reduced
  motion nothing moves: each animation shows its last frame at once. The
  sidebar keeps `coin.png` (16 px).
- **Smoothness (2026-12-23):** the maintainer saw the waiting coin shake.
  Since then the sheets hold 60 frames a second (30
  before), and a step is the nearest one, not rounded down, so timer jitter
  on a 60 Hz screen neither repeats nor skips a frame; a frame is a whole
  number of device pixels, because the browser rounded each frame's place
  in the sheet differently otherwise; and `idle`, which rocked the coin by
  less than a pixel, now floats it up along the start of `hover`'s path and
  back, still at rest where it loops, so `hover` can start from where the
  coin is. `held` also starts exactly in its shared pose, and the wobble
  after a landing builds up instead of starting tilted. The exporter
  averages each frame of the two loops with its neighbours, because
  separately denoised frames sparkled.
- **Not committed:** the Blender scene, the glTF file with the same
  animations and baked textures, and previews: generated output.
- **Rejected:** a 3D engine in the page (three.js or similar: a new
  runtime dependency, WebGL in WebView2 and WebKitGTK for a 48 px coin,
  and lighting that would not match the renders); CSS `steps()` on a
  one-row strip (an `idle` strip would be 180 frames wide, beyond texture
  limits, and CSS cannot reverse from the frame shown or chain a loop
  after a one-shot); animated WebP or APNG (no control: cannot reverse,
  stop on a frame or chain); video with alpha (support differs between
  WebView2 and WebKitGTK).
- **Consequences:** about 1.5 MB of WebP in the bundle
  (780 KB at 30 fps). While a coin waits
  on the dashboard, `idle` keeps an animation frame request running (its
  cost in the app is not measured). Changing the coin means running the
  script in Blender and exporting the sheets again
  ([README in `v0.1.15`](https://github.com/casualsoty/sotyware/blob/v0.1.15/design/coin-3d/README.md),
  removed by ADR-086). The model was made to look
  like `coin.png`, whose origin and licence are still not recorded
  (`src/assets/coins/README.md`).

## ADR-076: The Network page reads the system's own network data, keeps its history on this computer and asks Cloudflare only on a click

- **Status:** accepted, 2026-12-22.
- **Context:** the maintainer asked for a detailed analytics page of the
  network (download and upload speed, IP addresses and so on), with
  nothing about it synced through the sotyware account. "Speed" is two
  things: what passes through the network cards now, which the system
  counts, and what the internet connection can do, which only a test
  against a server measures. The public address, too, only a server knows.
- **Decision:**
  - *What the system knows:* `crate::network::Network` (managed state)
    reads the interfaces through the `netdev` crate (addresses, gateway,
    DNS, MTU, link speed, on all three platforms), and what it lacks
    itself: packets, errors and drops (`/proc/net/dev`; `GetIfEntry2`) and
    the connections with their programs (`/proc/net/{tcp,udp}*` with
    `/proc/<pid>/fd`; `GetExtendedTcpTable`, `GetExtendedUdpTable`). macOS
    has byte counters only and no list of connections.
  - *The total* counts network cards only (`model::mark_counted`): a VPN's
    or a bridge's traffic also passes through a card.
  - *Live speed* is the difference between two readings, so the page asks
    again every second while it is open, visible and not paused
    (connections and interfaces every 10 s, the history every minute).
    This is the one page that polls: a speed does not exist without it.
  - *History:* while the `network` feature runs (on by default), one timer
    reads the counters once a minute; traffic per hour and card is written
    every five minutes, on reading and at exit to `network.sqlite3`, kept
    400 days, and deleted on request. Rust keeps UTC hours, the page
    makes local days of them.
  - *Asking the internet:* the public addresses (once over IPv4, once over
    IPv6) and the speed test go to `speed.cloudflare.com` over HTTPS,
    each only on the user's click. The addresses are not stored; a test's
    speeds, latency, data used, interface and data centre are (the newest
    100). A test runs 10 s each way over four connections, does not count
    the first 2 s, and stops a direction at 1 GB.
  - *Never synced:* the page has no `SettingSource`, and its feature's
    switch, which would sync like every other (ADR-058), is left out in
    both directions (`features::LOCAL_ONLY`).
- **Rejected:** writing the interface list for three platforms by hand
  (netlink, IP Helper, SystemConfiguration: much unsafe code, one platform
  of it never run by a person); `sysinfo` (no gateway, DNS or link speed);
  running `ip`, `ss`, `netstat` or PowerShell (missing tools, translated
  output, a process per second); looking the public address up when the
  page opens (tells a third party without being asked); a test server of
  sotyware's own (the service is one free-tier VM); reverse DNS or
  geolocation of the connections' addresses (would tell others whom the
  user talks to); traffic per program (needs administrator rights: ETW,
  eBPF).
- **Consequences:** eight more commands (179); a new dependency, `netdev`,
  with `mac-addr`, three `netlink` crates on Linux and
  `objc2-system-configuration` on macOS. Cloudflare's test address is not
  a documented API: if it changes, the test and the address fail with a
  message and the rest keeps working. The sections after Cloud Storage
  moved one key: Network is Ctrl+5, Notes Ctrl+6, Volume Mixer Ctrl+7.

## ADR-077: The network map traces the route with pings, only on a click

- **Status:** accepted, 2026-12-23.
- **Context:** the maintainer asked for a map on the Network page that
  shows each step of the network (computer, router and so on). The system
  knows the first two; the steps after the router only answer when asked.
- **Decision:**
  - *Always drawn,* without contacting anyone: this computer, its router
    (the gateway) and the internet, from `network_status`.
  - *Every step* on the user's click (**Trace the route**), as ADR-076
    asks of anything that leaves the computer: `trace_network_route` pings
    `1.1.1.1` with a rising TTL and notes which router each ping ends at.
    Cloudflare, because the page asks that company already.
  - *Without administrator rights:* `IcmpSendEcho` on Windows; on Linux an
    ICMP datagram socket, whose error queue (`IP_RECVERR`) names the
    router. Both behind the `Prober` trait, with the rules tested apart.
  - *Not kept, not looked up:* the route lives on the open page only. A
    step is named by the kind of its address.
- **Rejected:** running `tracert` or `traceroute` (often missing,
  translated output); raw sockets (administrator rights); UDP probes (the
  target does not answer them, so the end is not seen); names by reverse
  DNS, places or providers of the steps (tells others the route, and
  places are often wrong); tracing when the page opens; scanning the local
  network for other devices (a different question, and looks like an
  attack to some networks); macOS (its sockets answer differently and no
  one could run it: the map is drawn there, the trace says why not).
- **Consequences:** one more command (180); `libc`, already in the tree, is
  a direct dependency on Linux, for the one message `rustix` does not know.

## ADR-078: The world map places the route with data on this computer, down to the city

- **Status:** accepted, 2026-12-23. Changes one point of ADR-077: a step's
  place may now be shown.
- **Context:** the maintainer asked for a real map to zoom into, to see
  which houses and antennas the network goes through. No such data exists:
  a trace gives addresses, and an address tells a city at best. They chose
  a city-level map with location data as an optional download.
- **Decision:**
  - *Data:* DB-IP's free city database (CC BY 4.0, monthly, 59 MB,
    unpacked 125 MB), downloaded only on the user's click and looked up in
    Rust. The page links to db-ip.com, as the licence asks.
  - *The route's end:* `1.1.1.1` is announced from hundreds of cities (the
    database says Sydney), so its own web server is asked which site
    answered; airport codes come with the background.
  - *Not the user's place:* the public address is where the provider
    registered it, often another city (satellite, mobile). It is labelled
    so, not joined to the route, and no step is judged by it. The first
    version called it "You", which was wrong for its first user.
  - *Honesty:* every step has a circle for how far off it may be, zooming
    stops at a city's surroundings, places the response time rules out are
    left out, and the steps without a place are listed with the reason.
  - *Background:* outlines, cities and airports from Natural Earth and
    OurAirports (public domain), built into the app (290 kB compressed),
    drawn as SVG.
- **Rejected:** a lookup service (tells it the route); MaxMind's GeoLite2
  (needs an account and key); the data in the installer (60 MB for
  everyone, old within a month); map tiles or a map library (loads from
  others while zooming, streets that suggest exactness; the few pieces of
  geometry are in `worldMap.ts`); memory-mapping the file (unsafe, for a
  lookup that takes 0.1 s without).
- **Consequences:** six more commands (186); a new dependency, `maxminddb`
  with `ipnetwork`; `flate2`, already in the tree, is a direct one. If
  DB-IP moves its files, the download fails with a message and a map
  already downloaded keeps working.

## ADR-079: The space sotyware takes is measured from its own files, when asked

- **Status:** accepted, 2026-12-23.
- **Context:** the maintainer wants to see in the app how much disk space
  it takes. The location data (ADR-078) made that more than the program.
- **Decision:** one command, `app_size`, adds up file sizes when Settings ›
  About & updates opens: the program (its file, uninstaller and licences;
  the whole bundle on macOS; the AppImage), its data, the location data
  and what the webview keeps in sotyware's folders. The page gets four
  numbers, no paths. Links are not followed.
- **Rejected:** the size of the program's folder (it may be `/usr/bin` or
  a downloads folder, full of other things); counting sync folders and
  downloads (the user's files); the space as the disk allots it, which
  Windows tells only file by file and which differs by a few kB a file.
- **Consequences:** one more command (187). The shared webview runtime
  (WebView2, WebKitGTK) is part of the system and not counted.

## ADR-080: The account service can run on a NAS at home: one container, a pinned certificate, updates sent by the app

- **Status:** accepted, 2026-12-23. Not run on a NAS yet.
- **Context:** the maintainer will move the account service from the VM
  (ADR-045) to a UGREEN DXP2800 (Intel, Docker), reachable on the home
  network only for now. GitHub then cannot deploy it (ADR-061), so the app
  must be able to update it. Setup must be easy and still safe.
- **Decision:**
  - *One container* (`server/nas/`): a static binary in a distroless image,
    not root, read-only but for the volume `/data`, no capabilities, no
    Docker socket. The image is a file of the release, imported once.
  - *TLS without a domain:* the server makes its own certificate on first
    start and logs its SHA-256 fingerprint; the user copies it into the app,
    which then accepts that certificate and no other, whatever the address.
    An empty fingerprint means a public certificate checked as usual, for
    the day the server gets a public name.
  - *Updates:* each release carries the server for Linux x86_64 as one more
    platform in the signed manifest (ADR-033). The app verifies it and sends
    manifest, signature and package; the server verifies them again with the
    key compiled into it, takes only newer versions, and only from the
    account named in `SOTYWARE_SERVER_ADMIN_EMAIL`. Being signed in is
    therefore not enough to run code on the NAS: the release key is needed.
  - *`supervise`*, the container's first process, runs the newest installed
    release: database copied before, one minute on trial, else the old
    binary and the old database come back and that release is not tried again.
  - *One version:* the server reports the app's version, so the app can tell
    whether it is behind.
  - *After the move* the repository variable `SOTYWARE_SERVER_ON_VM=false`
    turns off the VM's deploy job and the uptime check.
- **Rejected:** a public name for a private address with Let's Encrypt over
  DNS (a DNS provider's key on the NAS, blocked by routers' rebinding
  protection); plain `http` on the LAN (passwords readable there); trusting
  the first certificate seen; a proxy container (two things to set up);
  Watchtower or the Docker socket (root on the NAS); pulling from a registry
  (the NAS would trust the registry rather than the release key).
- **Consequences:** three more commands (190); new dependencies of the
  service: `rustls`, `tokio-rustls`, `rcgen`, `minisign-verify`, `semver`.
  The image's own base is replaced only by importing a new image. Off-site
  backups (ADR-047) do not run on the NAS yet.

## ADR-081: CI leaves out what already passed on the same files

- **Status:** accepted, 2026-12-23; its rule that a release needs an Apple
  Silicon pass on its very commit is replaced by ADR-082.
- **Context:** a release ran the same tests on the same commit up to three
  times (the push, the rehearsal, the tag) and needed five Apple Silicon
  jobs, which GitHub often has no runner for: in the last 75 runs, 18 of
  105 Apple Silicon jobs were cancelled after about 15 minutes in the
  queue, each failing its run. The slowest release job, the Intel Mac's package
  (median 20 minutes), builds a file no release contains, because it is not
  signed.
- **Decision:**
  - A first job, `plan` (`scripts/ci-plan.mjs`), leaves out each test job of
    `ci.yml` and `macos.yml` whose newest finished result, on a commit where
    every file the job reads is the same, is a pass at most 7 days old. The
    evidence is GitHub's own record of this repository's runs, never a pull
    request's; cancelled and skipped jobs prove nothing.
  - What a job reads is everything but a short list of folders none of its
    steps use, so a new folder is tested by default; the account service,
    which compiles in two files from outside its folder, lists its inputs.
  - A release accepts only passes on its very commit. A Mac pass stays
    required (the maintainer's choice): a shortage can still delay a
    release, but once a commit has passed, no longer its tag.
  - macOS packages are built in a release only with the repository variable
    `SOTYWARE_MACOS_PACKAGES=true`, to be set with the Apple credentials.
  - Doubt runs the job: an API error, an unknown name. Started by hand, a
    workflow runs everything unless `full` is unticked.
- **Rejected:** a cache entry as the mark of a pass (any run on `main` can
  write one, and it says less than the job's record); re-running starved
  jobs from another workflow (`workflow_run`, with write access to runs);
  releasing without a Mac result; testing only what a diff touches inside a
  job (a frontend change is compiled into the Rust program).
- **Consequences:** a green run may contain skipped jobs; `plan`'s summary
  links each pass it relied on. Raising the version changes files every job
  reads, so a release's commit is always tested once. A break in macOS
  packaging shows only in a run by hand (`macos.yml` with `package`).

## ADR-082: Apple Silicon is tested at night, and a shortage of its runners never stops a release

- **Status:** accepted, 2026-12-23 (the maintainer's choice). Changes ADR-081.
- **Context:** GitHub cancels a job that got no runner within about 15
  minutes, and its Apple Silicon runners run short: from 2026-12-22 13:00 UTC
  to 2026-12-23 16:00 UTC 3 of 17 attempts of `macos.yml`'s job got one.
  GitHub calls it a capacity issue and gives no date
  ([runner-images 15291](https://github.com/actions/runner-images/issues/15291));
  other arm64 images are reported short too. In the last 40 runs, all 10
  attempts between 20:00 and 09:00 UTC got a runner, and Intel nearly always
  did.
- **Decision:**
  - A push or pull request tests on the Intel Mac, which then also builds
    the app and its tests for `aarch64-apple-darwin` without running them.
  - The Apple Silicon tests run on a schedule, four times a night. `plan`
    leaves out the later ones once one passed on the same files, so a retry
    needs no code and no write permission.
  - A release needs the Intel job on its very commit. Its `apple-silicon` job
    (`ci-plan.mjs release-gate`) reads the newest finished Apple Silicon
    result on the release's history: a failure stops the release until a
    newer run passes; no pass in 7 days is a warning.
  - With `SOTYWARE_MACOS_PACKAGES=true` a release again runs, and needs, both
    architectures on its very commit: it then ships a Mac app.
- **Rejected:** re-running by hand or from another workflow (by day the next
  attempt mostly starves too); another arm64 label (same shortage); a Mac of
  our own as a runner (cost, upkeep, and a public repository must keep
  strangers' code off it); GitHub's larger runners (need a paid organisation
  plan); blocking a release on a missing result.
- **Consequences:** a failure that shows only when run on Apple Silicon is
  found the night after a push, possibly after a release that contains it (no
  release carries a Mac app yet). A starved night run still shows as failed.
  GitHub stops schedules in a public repository after 60 days without
  activity; the release then warns.

## ADR-083: A dashboard out of sight rests, a waiting coin rests, and a Performance page shows what sotyware uses

- **Status:** accepted, 2026-12-23; its rule for the coin is moot since
  [ADR-086](#adr-086-the-coin-is-a-flat-picture-again). The Windows part
  compiles; it has not run yet.
- **Context:** the maintainer wants sotyware as light as possible and a page
  to watch what it uses. Measured first (`tests/desktop/resources.py`,
  [status](../status/status.md#what-sotyware-uses-2026-12-23)): once started,
  the app is idle, and nothing in Rust was worth changing. Two things were
  not idle. A coin nobody clicks was drawn 60 times a second for as long as
  it waited, also behind other windows. And on Windows neither tao nor wry
  tells WebView2 that its window is hidden or minimized (WebKit notices by
  itself), so the page went on drawing, and its timers running, in the tray.
- **Decision:**
  - *Out of sight* (`dashboard_rest.rs`): when the dashboard is hidden or
    minimized, its webview is hidden too on Windows (`IsVisible`), and asked
    to give memory back (`MemoryUsageTargetLevel` low); both are undone when
    it is shown. The window's state is read on the event loop each time
    rather than passed along: a webview left hidden in a shown window would
    be a blank dashboard.
  - *The coin* (amends ADR-075): a loop plays only while the window has the
    focus, and rests on its first frame after ten rounds (30 s for `idle`)
    until the window gets the focus again or the pointer comes.
  - *The page:* one command, `performance_reading`, returns the system's
    counters for sotyware's own processes (the browser engine's included)
    and the computer. The page asks every 2 s while it is open and visible
    and computes the use itself. No timer, no history, no database, no
    feature to switch.
  - *In the background* is what matters most and what a page cannot watch:
    Rust reads the counters once when the dashboard goes out of sight and
    once when it is back, and the difference is shown.
  - Shares are of the whole computer, as Task Manager counts. Memory is what
    only sotyware takes: the proportional share on Linux, the private
    working set on Windows (private bytes before Windows 11 22H2), the
    footprint on macOS.
- **Rejected:** a history in the background (a monitor that wakes the app to
  show that it sleeps); suspending or destroying the hidden webview (its
  scripts keep the Coins' and the account sync's state; opening would be
  slow); the `sysinfo` crate (a dependency for a few calls already in the
  tree); fewer runtime threads and smaller page chunks (no measurable gain).
- **Consequences:** one more command (191); `webview2-com` (Windows) and
  `libc` (macOS too), both already in the tree, are direct dependencies. In
  the hidden webview timers slow down as in a background tab. On macOS the
  browser engine's processes cannot be told from other programs' and are not
  counted; the page says so. The keys follow the sidebar's order, so one
  moved: Performance is Ctrl+7, Volume Mixer Ctrl+8.

## ADR-084: The coin's sheets hold only what is drawn, cut on a 48 px grid

- **Status:** superseded by [ADR-086](#adr-086-the-coin-is-a-flat-picture-again).
  Accepted 2026-12-23. Amends ADR-075.
- **Context:** a browser keeps a decoded picture at 4 bytes a pixel, empty
  or not, and a waiting coin added about 100 MB to sotyware's memory. Most
  of every frame was empty: the frame has room for the fall, the toss and
  the shadow, while the waiting coin draws on a sixth of it.
- **Decision:** `export_app_sprites.py` cuts every sheet to the smallest box
  its animation draws on, and `sprites.json` says where each cut lies in the
  frame. The cuts lie on a grid of 48 frame pixels, and the page draws one
  grid square as a whole number of device pixels, so every cut still starts
  and ends on one (the coin shakes otherwise). The frame and its place in the
  sheet are given in percent instead of pixels: Chromium keeps lengths in
  1/64 px, and at display scales like 125 % long offsets moved some columns
  by a whole pixel, also before this change. A coin at rest (Backpack) shows
  the first frame of `hover`, the same pose, instead of decoding `idle`.
- **Rejected:** smaller frames or fewer of them (visible on a 200 % display,
  or in the motion); tighter cuts drawn on a `<canvas>` (about 10 MB less,
  for a drawing path of its own); lossless sheets (3 times the download).
- **Consequences:** decoded, the dashboard's sheets take 25 MB instead of 61,
  the Backpack's three moving ones 24 instead of 33, a coin at rest there 1
  instead of 33. The coin is drawn up to one device pixel wider or narrower
  than asked for. The committed sheets were cut from the previous ones, since
  the renders were no longer there, and encoded once more at quality 95:
  1.76 MB of WebP instead of 1.54. A test checks the sheets' sizes against
  `sprites.json` and a limit.

## ADR-085: On Linux the processor draws the pages, not the graphics card

- **Status:** accepted, 2026-12-23.
- **Context:** the browser engine is most of sotyware's memory. On Linux,
  WebKitGTK composites with the graphics card: it loads the OpenGL stack
  into its page process and keeps the page's layers in buffers, which an
  integrated card takes from the computer's memory and which no process's
  memory figure shows. Measured on Intel Arc graphics
  ([status](../status/status.md#the-browser-engines-memory-2026-12-23)): of
  420 MB, 194 were such buffers. sotyware's pages are small and mostly
  still.
- **Decision:** `software_drawing::choose`, the first thing `run()` does,
  sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` for sotyware's own process, unless
  the user has set it (`0` keeps the graphics card).
- **Rejected:** WebKitGTK's `hardware-acceleration-policy` setting, the
  documented way: Tauri hands out a webview only once its page is loading,
  and changing the setting between then and the first drawing crashed the
  page process every time on Wayland (WebKitGTK 2.52.6; a blank dashboard),
  though not on X11; changed later, about half of the buffers stay.
  `WEBKIT_DISABLE_COMPOSITING_MODE`: no gain on X11 with 2.54.3. Turning off WebGL,
  audio, media and the page cache (no gain); a smaller cache model (no
  gain); no JIT (10 MB, for slower scripts); on Windows, WebView2's
  `--disable-gpu` (Microsoft advises against browser flags in released apps,
  and it could not be measured here).
- **Consequences:** 196 MB instead of 420 on that computer. A moving coin
  costs half the processor time; scrolling without a pause costs over twice as
  much (81 % of a core instead of 34, still 60 frames a second at 1120 × 760),
  and more in a larger window or on a high-resolution screen. Programs
  sotyware starts inherit the variable: a browser built on WebKitGTK that a
  link opens draws without the graphics card too. If a later WebKitGTK drops
  the variable, only the memory comes back. Windows and macOS
  are unchanged: there the engine gives memory back only while the dashboard
  is out of sight (Windows, ADR-083).

## ADR-086: The coin is a flat picture again

- **Status:** accepted, 2026-12-24. Supersedes ADR-075 and ADR-084.
- **Context:** the 3D coin (ADR-075) was the heaviest thing on the
  dashboard, also after its sheets were cut (ADR-084) and its loop made to
  rest (ADR-083). The maintainer asked to take it back for performance.
- **Decision:** the dashboard and the Backpack draw `coin.png` through
  `src/Coin.svelte`, as before ADR-075, moved by CSS only: a coin grows in,
  then holds still, and is brighter under the pointer. It no longer bobs
  while it waits, so ADR-083's rule for a waiting coin has nothing left to
  stop. The "+10" keeps its readable form. The sprite sheets, their
  player, its tests and the Blender scripts in `design/` are removed; git
  history keeps them (last at `e6d378c`).
- **Rejected:** the endless bob of before ADR-075: on Linux, where the
  processor draws, it cost more than the 3D coin's loop (28 % of a core
  instead of 19), and little less without its shadow; a 3D coin that does not move
  (the sheets' memory for a still picture).
- **Consequences:** 1.76 MB of WebP less in the bundle, and one small decoded
  picture instead of the sheets
  ([measured](../status/status.md#the-flat-coin-again-2026-12-24)). No fall,
  toss, lift, landing or bob. The origin and licence of `coin.png` matter again
  for more than the sidebar (`src/assets/coins/README.md`).
