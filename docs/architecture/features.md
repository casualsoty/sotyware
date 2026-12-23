# Built-in features

How built-in features are defined, registered, started, stopped and shown to
the frontend. The code is in `src-tauri/src/features/`, and why it is built
this way is in
[ADR-014](decisions.md#adr-014-built-in-features-are-rust-modules-in-a-fixed-registry).
Only **built-in** features exist: native Rust modules compiled into sotyware.
The user's enable/disable choice is saved and survives restarts
([Persistence](#persistence), [ADR-015](decisions.md#adr-015-feature-preferences-are-stored-in-sqlite-behind-a-narrow-store-trait)).
Third-party plugins, WASM and a management UI do not exist
([what is deferred](#deferred)).

Today there are nine features: `backup-scheduler` ("Scheduled backups",
on by default, 2026-11-15, ADR-031), which starts and stops the backup
scheduler of `crate::backup` (see [backup.md](backup.md#scheduling)) and,
since 2026-12-14, the watch that runs Guild Wars 2 backups when the game
closes (ADR-065, Windows; see
[backup.md](backup.md#backups-of-folders-on-this-computer-guild-wars-2)),
`update-check` ("Automatic update checks", on by default, 2026-11-15,
ADR-033), which starts and stops the automatic update checks of
`crate::updates` (one minute after startup, then daily; nothing when no
update source is configured; see [updates.md](updates.md#flow)), and
`folder-sync` ("Folder sync", on by default, 2026-11-16, ADR-043), which
starts and stops the engines of `crate::folder_sync` (one per sync that is
not paused; switched off, no sync runs and the syncs stay configured; see
[folder-sync.md](folder-sync.md#lifecycle)), and `autoclicker`
("Autoclicker", **off by default**, 2026-11-17, ADR-050), which opens the
input backend and registers the autoclicker's global shortcuts while it
runs (switched off or at exit: any automation stops, held keys and buttons
are released, the shortcuts are unregistered; it fails to start, with the
reason as its error, where the system has no input backend; see
[automation.md](automation.md#lifecycle)), and `notes-overlay` ("Gaming
notes overlay", **off by default**, 2026-11-23, ADR-052), which lets the
gaming notes overlay exist while it runs: its global shortcuts are
registered (where the system has them) and its window shown at once when
the user turns it on, at startup only if its settings ask; switched off,
the shortcuts are unregistered and the window destroyed, the notes stay;
at exit the window is left to the process (see
[notes-overlay.md](notes-overlay.md#lifecycle)), and `gold-coins` ("Coins",
on by default, 2026-12-10, ADR-063; "Gold coins" until ADR-071), which
lets coins appear on the dashboard ([below](#coins)), and `calendar` ("Calendar", on
by default, 2026-12-11, ADR-064), which lets the Overview show and edit
the linked Google Calendar's events; switched off, the card is hidden and
no event is read or changed, the link stays
([calendar.md](calendar.md#feature)), and `volume-mixer` ("Volume mixer",
on by default on Windows and Linux, 2026-12-14, ADR-066), which lets the
Volume Mixer page read and change volumes; switched off, none is read or
changed; on macOS it fails to start ([below](#volume-mixer)), and
`network` ("Network", on by default, 2026-12-22, ADR-076), which lets the
Network page read this computer's network and counts the traffic for its
history once a minute; switched off, nothing is read and the history
stays. Its switch never syncs (`features::LOCAL_ONLY`)
([below](#network)).
The `example` feature of sotyware 0.1.0, which did nothing visible, was
removed on 2026-11-15: Settings › Features no longer lists it, and the
desktop tests switch "Scheduled backups" instead (with no backup job it
starts and stops nothing visible). A choice stored for `example` in an
existing `preferences.sqlite3` is ignored as an unknown ID and left in the
file ([Persistence](#persistence)); nothing is migrated or deleted.

## Pieces

| Piece | File | Role |
| --- | --- | --- |
| `Feature` trait | `features/mod.rs` | What a feature implements: `metadata()`, `start()`, `stop()` |
| `FeatureMetadata` | `features/mod.rs` | `id`, `name`, `description`, `version`, `enabled_by_default`; all `&'static str`/`bool`, fixed at compile time |
| `builtin()` | `features/mod.rs` | The one list of built-in features, in registration order: alphabetically by name, the order Settings › Features lists them in (a unit test keeps it so) |
| `FeatureRegistry` | `features/registry.rs` | Owns the features, validates registration, drives the lifecycle, isolates errors. Knows nothing about storage |
| `FeaturePreferences`, `PreferenceStore` | `features/preferences.rs` | The stored choices: decides at startup whether a feature runs (`enabled_at_startup`: stored choice, else the default) and saves each switch. `PreferenceStore` is the two-method storage trait |
| `SqliteStore` | `storage.rs` | The `PreferenceStore` implementation: `preferences.sqlite3`, schema and migrations |
| `list_features`, `set_feature_enabled` | `features/mod.rs` | The frontend's only access to features |
| `Autoclicker` | `features/autoclicker.rs` | Starts and stops `automation::Automation` through `automation::LINK` (off by default; its `start` can fail with the system's reason) |
| `NotesOverlay` | `features/notes_overlay.rs` | Starts and stops `overlay::NotesOverlay` through `overlay::LINK` (off by default; runs without global shortcuts where the system has none) |
| `BackupScheduler` | `features/backup.rs` | Starts and stops the backup scheduler through `backup::SCHEDULER_LINK`, set in `run()` before the event loop (without it, as in unit tests, start and stop do nothing) |
| `src/features.ts`, `src/Features.svelte` | frontend | Typed command wrappers that validate responses; the Features list in Settings › Features (ADR-035) |

## Registration

`run()` builds the registry once, before the app starts:
`FeatureRegistry::with_features(features::builtin())`, managed as Tauri state.
Registration:

- **Deterministic:** features are registered, started and listed in the order of
  `builtin()`. They are stopped in reverse order.
- **Validated:** the ID must be lowercase kebab-case (`backup-scheduler`,
  `clipboard-history`), and name, description and version must not be empty.
  A **duplicate ID is rejected** and the first feature with that ID is kept.
  A rejected feature is logged (`sotyware: feature not registered: …`) and
  skipped. The others are registered as usual. The unit test
  `builtin_features_register_without_errors` makes a bad built-in list fail
  `cargo test`, so this never happens in a release.
- **Fixed afterwards:** `register` needs `&mut self`. Once the registry is Tauri
  state it is shared as `&self`, so no feature can be added or removed while the
  app runs. There is no global or static registry.

## Lifecycle

| State | Meaning | `enabled` |
| --- | --- | --- |
| `registered` | Registered; startup has not decided yet | false |
| `disabled` | Not running, by choice or default | false |
| `initializing` | `start()` is running | true |
| `running` | `start()` succeeded | true |
| `failed` | `start()` returned an error; nothing of the feature runs | true |
| `stopping` | `stop()` is running | false |

`enabled` is the user's intent ("on"), so a failed feature counts as enabled.
Every transition goes through one table, `plan()` in `registry.rs`:

| From | Enable | Disable |
| --- | --- | --- |
| `registered` | `initializing` → `start()` → `running` / `failed` | `disabled` (no call) |
| `disabled` | `initializing` → `start()` → `running` / `failed` | invalid |
| `failed` | retry: `initializing` → `start()` → `running` / `failed` | `disabled` (no call, error cleared) |
| `running` | invalid | `stopping` → `stop()` → `disabled` |
| `initializing`, `stopping` | invalid (busy) | invalid (busy) |

An invalid transition calls nothing and returns
`ControlError::InvalidTransition` (to the frontend:
`cannot enable feature 'x' while it is Running`). An unknown ID returns
`unknown feature 'x'`.

When it happens:

- **Startup:** the stored preferences are loaded after `build()`, before the
  event loop runs ([Persistence](#persistence)). In `setup`, after the operating
  mode is chosen (in both modes),
  `start_all(|m| prefs.enabled_at_startup(m))` enables or disables every feature
  that is still `registered`, in order: the stored choice, or
  `enabled_by_default` if there is none. A disabled feature is never started. If
  the tray error is fatal (exit 1), no feature is started.
- **At runtime:** only `set_feature_enabled` from the frontend, which saves the
  choice afterwards.
- **Exit:** `RunEvent::Exit` (after an explicit `exit(code)`: tray Quit, close
  in dashboard-only mode, fatal tray error) calls `stop_all()`, which stops
  every `running` feature in reverse order without changing any stored choice,
  then `FeaturePreferences::close()`. Tauri 2.12.5 delivers `Exit` to the
  `app.run` callback before its own cleanup (`App::run`, `RuntimeRunEvent::Exit`).

## Errors and isolation

- **`start()` fails:** the feature becomes `failed` and the message is stored as
  its `error` and logged (`sotyware: feature 'x' failed to start: …`). By
  contract, a failing `start()` has already released what it acquired, so
  `stop()` is not called for it. The next feature is still started.
- **`stop()` fails:** the feature becomes `disabled` with
  `error: "stop failed: …"`, which is also logged. The registry treats it as
  stopped. A failing `stop()` during `stop_all()` does not keep the others from
  stopping.
- The next successful transition clears `error`.
- **One feature never blocks another.** Each feature has its own two locks: a
  status lock, held only to check and claim a transition, and a feature lock,
  held while `start()`/`stop()` runs. A slow `start()` keeps only that feature
  busy (`initializing`). The list stays readable and other features can still
  be switched. A second request for a busy feature is rejected, not queued.
- **Panics are not isolated.** Release builds use `panic = "abort"`, so a
  panicking feature ends the process. Return an error instead. (In debug builds
  a poisoned lock is recovered, so tests can still read the state.)
- Registry errors never touch the operating mode, the tray or the window.

## Threading

- `start()` and `stop()` are called synchronously: at startup and exit on the
  main thread, and from `set_feature_enabled` on Tauri's blocking thread pool
  (`#[tauri::command(async)]`), never on the event loop. They must return
  promptly. The preference save runs on that same pool thread, after the
  switch. Long-running work goes on a thread or task that the feature spawns
  in `start()` and joins in `stop()`.
- No polling or timers. A feature waits on events, channels or OS
  notifications.
- `Feature: Send` is required because the registry is shared state.

## Frontend

| Command | Permission | Returns |
| --- | --- | --- |
| `list_features` | `allow-list-features` | `{ features, storageError }`: every `FeatureInfo`, in registration order, and why the stored choices could not be loaded (`null` if they were) |
| `set_feature_enabled { id, enabled }` | `allow-set-feature-enabled` | `{ feature, saveError }`: the feature's new `FeatureInfo`, and why the choice could not be saved (`null` if it was); rejects only for an unknown ID or invalid transition, and then nothing changed or was saved |

`FeatureInfo` is `{ id, name, description, version, state, enabled, error }`,
with `state` in kebab-case and `error` a string or `null`. A failing start is a
`failed` state, not a rejection. A failed save is a `saveError`, not a
rejection: the switch did happen. Both commands are declared in `build.rs` and
granted to window `main` by the static capability `default`. There are no
events: the page reads the list on mount and replaces a feature with the
response of each switch. A change made elsewhere (startup, the notes
overlay's settings, the Autoclicker page) is not pushed: the page sees it
the next time it reads the list. `src/features.ts` validates every response
and throws on a mismatch.
`src/Features.svelte` shows each feature's name, version, state, description and
last error, with a checkbox to switch it. The checkboxes stay enabled while a
switch runs ([frontend.md](frontend.md#interaction); until 2026-11-25 every
checkbox was disabled meanwhile, and Space pressed again on one was lost).
Switches are sent one after another, in the order asked, so the page still
never asks for a second switch of a feature whose first is running; until
each is answered the feature shows the state asked for, Starting… or
Stopping…, and a refused switch goes back to what Rust said. A feature the
list showed `initializing` or `stopping` (switched elsewhere a moment before)
is read again before a switch of it is sent: the registry would refuse that
switch, so while the feature still is, nothing is sent and the page says it
is still starting or stopping. A `storageError` is shown as an alert
("Could not load the saved feature choices: …. Every feature uses its default,
and changes are not saved."), and so is a `saveError` ("Could not save the
choice for Scheduled backups: …. It stays disabled until sotyware quits; the next start
uses the last saved choice or the default."), with the checkbox showing the
feature's real, new state.

A feature that needs its own frontend call adds a `#[tauri::command]` in its
module, registers it in `generate_handler!` in `run()`, declares it in
`build.rs` and grants `allow-<command>` in the capability. This is a new
permission, so it gets an ADR. Such a command must check that the feature is
`running`. No feature has a command yet, so there is no helper for that.

## Persistence

The user's choice for each feature survives restarts. Why it is built this
way:
[ADR-015](decisions.md#adr-015-feature-preferences-are-stored-in-sqlite-behind-a-narrow-store-trait).

### Layers

| Layer | Knows | Does not know |
| --- | --- | --- |
| `FeatureRegistry` (`registry.rs`) | features and their states | that anything is stored |
| `FeaturePreferences` (`preferences.rs`) | the policy below; reads the registry's state to save it | SQL, files, paths |
| `PreferenceStore` trait | `load() -> [(id, enabled)]`, `save(id, enabled)`, `load_theme()`, `save_theme(theme)` | |
| `SqliteStore` (`storage.rs`) | the database file, schema, migrations | what a value means |

`run()` (`lib.rs`) wires them: it resolves the folder, opens the store, loads
the preferences and manages `FeaturePreferences` as Tauri state.

### Database

- **File:** `preferences.sqlite3` in Tauri's `app_local_data_dir()`:
  - Linux: `$XDG_DATA_HOME/com.sotyware.desktop/`, normally
    `~/.local/share/com.sotyware.desktop/`.
  - Windows: `%LOCALAPPDATA%\com.sotyware.desktop\` (local, not roaming). The
    webview's own data (`EBWebView`) is in the same folder.
  The folder is created if needed, private to the user (Linux `0700`, an
  existing wider one narrowed; Windows inherits `%LOCALAPPDATA%`'s per-user
  ACL; `storage::prepare_data_dir`, 2026-11-15). Default rollback journal (no WAL), so the
  only other file is a short-lived `preferences.sqlite3-journal` during a write.
- **Schema (version 2):**

  ```sql
  CREATE TABLE feature_preferences (
      feature_id TEXT PRIMARY KEY NOT NULL,
      enabled INTEGER NOT NULL CHECK (enabled IN (0, 1))
  ) STRICT;
  -- 2 (2026-12-03, ADR-058): the dashboard's theme, so the account syncs it
  CREATE TABLE appearance (
      key TEXT PRIMARY KEY NOT NULL,
      value TEXT NOT NULL
  ) STRICT;
  ```

  Version 2 means a sotyware from before it (up to `v0.1.7`) refuses the
  file after a downgrade and uses the defaults, as for any newer database;
  the file is left as it is and an upgrade reads it again.

  `feature_id` is the feature's stable `FeatureMetadata::id`, which is why an ID
  must never change once released. A row exists only for a feature the user has
  switched; there is no row for a feature left at its default.
- **Versioning:** `PRAGMA user_version` is the schema version (0 for a new,
  empty file). `storage::MIGRATIONS[n]` takes the schema from version `n` to
  `n + 1`.
- **Migration:** on open, if the version is behind, every pending step and the
  new version run in one `BEGIN IMMEDIATE` transaction: all or nothing. A
  version newer than this sotyware knows is refused and the file is not
  changed (no downgrade). To change the schema, append a step (never edit a
  released one) and add a test that migrates a database of the previous
  version with rows in it.
- **Checks on open:** `PRAGMA quick_check` must answer `ok`, so a file that is
  not a database, or has damaged pages, is refused.

### When it is read and written

- **Read once,** after `build()` and before `run()`: open, check, migrate,
  load. That is on the main thread before the event loop starts, so no database
  I/O runs on the event loop. A second launch hands over and exits inside
  `build()`, so only the primary instance opens the file.
- **Written** by `set_feature_enabled`, on Tauri's blocking thread pool, after
  a switch the registry accepted: one `INSERT … ON CONFLICT DO UPDATE`, which
  SQLite runs as its own transaction and which is durable when it returns. A
  rejected switch (unknown ID, invalid transition) writes nothing. Startup and
  exit never write.
- **What is written** is the feature's `enabled` in the registry at save time,
  read under the same lock as the write. So whichever of two concurrent saves
  runs last stores the state after the last change.

### Account sync

With a sotyware account (ADR-058, [accounts.md](accounts.md#settings)),
every stored choice (`FeaturePreferences::chosen`: the startup's and every
one saved since) syncs as `feature:<id>`, and the theme
(`appearance_theme`, `set_appearance_theme`) as `appearance:theme`. A
feature never switched here is not offered, so it takes the account's
choice. A synced switch goes through the registry and is saved like the
user's (`apply_synced_switch`), so another computer's choice can start or
stop a feature here, the autoclicker and the notes overlay included; a
feature this version lacks is left to the versions that have it. The
user's switches and theme choices start a sync shortly after (ADR-057).

### Behaviour

| Situation | Result |
| --- | --- |
| First launch, no database | File and table created; every feature uses `enabled_by_default` |
| Stored choice exists | Used instead of the default, both ways (a default-on feature can stay off, a default-off feature can stay on) |
| New feature, no stored choice | Its `enabled_by_default` |
| Stored ID that no built-in feature has | Ignored, logged (`ignoring stored preference for unknown feature 'x'`), kept in the file |
| Feature fails to start | Its intent is on, so "enabled" is saved and the next start retries; the user disables it to stop that |
| Database older schema | Migrated in one transaction, rows kept |
| Database newer schema, not a database, damaged, cannot be opened, migration fails | File left untouched; features use their defaults; logged (`feature preferences unavailable, using defaults: …`); `storageError` shown on the dashboard; every save fails with that reason until a restart. Recovery is manual: quit and move the file away |
| Data folder cannot be created | Tauri cannot create the webview data folder either and fails its own setup: sotyware does not start (this was already so before persistence) |
| Save fails (disk full, read-only file, …) | The switch stays for this session; the stored value is the old one; `saveError` shown; logged (`failed to save the preference for feature 'x': …`). After a restart: the last saved choice or the default |
| Exit (tray Quit, close in dashboard-only mode, exit 1) | Features stop; no choice changes; a save in progress finishes first, later ones fail with "sotyware is quitting" |
| Process killed mid-save | SQLite rolls the unfinished write back on the next open; earlier saves are intact |
| Two processes (single instance off without a D-Bus session bus) | SQLite's file locking serializes them; no corruption, last write wins. A save that cannot get the lock within the 2 s busy timeout fails with "database is locked" and changes nothing, handled like any failed save above |

## Coins

ADR-063, ADR-071. Coins (always with a capital C; called gold until
ADR-071) are a currency collected on the dashboard and not spent
(nothing to buy yet). `crate::coins::Coins` (managed state) keeps them in
`gold.sqlite3`: the *unsynced* Coins collected while signed out of the
sotyware account, and one *wallet* per account this computer collected
for (a random id, an amount that only grows). The sidebar shows the Coins
of the account signed in (the unsynced Coins plus every wallet of the
account, each at the highest amount known) or, signed out, the unsynced
Coins, with the coin picture (`src/assets/coins/coin.png`) shown by
`src/Coin.svelte`. Where the old name is stored or synced it stays:
the database file `gold.sqlite3`, the vault records `gold:` and the
feature id `gold-coins`; renaming them would lose what older versions
collected or split an account's wallets between versions.

- **Coins appearing.** While the feature runs, the page (`src/coinsModel.svelte.ts`)
  asks `coins_next_coin`; Rust answers with a coin id and a wait drawn
  uniformly between 1 and 60 s (none while the feature is off). After the
  wait `src/CoinLayer.svelte` draws the coin at a random spot of the window,
  above the page and under dialogs, until it is clicked; `coins_collect`
  adds 10 only for that coin, once its wait is over, and only once (a
  double click adds 10, not 20). Then the page asks for the next coin.
  The coin is the 3D coin's animations (ADR-075, `src/CoinSprite.svelte`):
  it falls in from the top of the window while its shadow grows on its
  spot (`spawn`), waits, floating gently (`idle`, only while the window has the focus and for 30 s at most, ADR-083), rises toward the pointer or the
  focus (`hover`, reversed when they leave) and is tossed away when
  collected (`collect`). Switched off, the coin
  waiting goes and none comes; the page learns it when it reads the
  status again (on focus, after a sync, on a page change, after a switch
  in Settings › Features). A test-profile build starts with the feature
  off: the desktop drivers click by screen position.
- **Sync.** Each wallet is a per-device setting record (`gold:<device
  id>/<wallet id>`, `{ "wallet", "collected" }`,
  [accounts.md](accounts.md#settings)); the account's sync first moves
  the unsynced Coins into the wallet, then records the other computers'
  wallets. Collecting a coin for an account starts a sync 30 s later
  (ADR-057). Not before 2027-01-09 (`coins::SYNC_FROM_MS`, the date the
  privacy notice gives) unless the account turned on **Sync these too**
  (ADR-067): until then the sync leaves Coins out and each computer shows
  its own. Signed out, the account's Coins are not shown; they come back
  when signing in again (a new device id, the same wallet).

## Backpack

ADR-074. The **Backpack** shows what the user has collected in sotyware,
in a grid of 40 slots (8 by 5); for now the only item is Coins.
`crate::backpack::Backpack` (managed state, not a feature: nothing runs)
keeps only how the user arranged them, which slot holds how many of which
item, in `backpack.sqlite3`; the amounts are `Coins`'s. Each read checks
the arrangement against the Coins shown: Coins collected since go into the
first slot holding Coins (or the first empty slot), Coins no longer there
(an account with fewer) leave the last slots first. A stack has no
maximum.

- **Moves.** `backpack_move` moves a whole stack to an empty slot, onto the
  same item (merged) or onto another item (swapped), or part of one
  (`count`) to an empty slot or onto the same item. Rust checks the move
  against the arrangement as it is now and saves it; nothing is deleted.
- **The page** (`src/Backpack.svelte`, `src/backpack.ts`): opened from
  **Backpack** in the sidebar, beside the Coins collected. A stack is
  dragged with the mouse (pointer events; HTML drag and drop is taken by
  Tauri's file drop handling on Windows); Alt held on release asks how
  many to move (half by default). Enter picks a stack up, the arrow keys
  choose a slot, Enter puts it down, Alt+Enter asks how many, Escape puts
  it back. Hovering or focusing a stack shows its name, how many are in
  the slot and in the Backpack, its description and where the Coins are
  kept. The page reads the Backpack again whenever the Coins change.
  Coins are drawn as the 3D coin (ADR-075): at rest in their slot, rising
  when picked up (`lift`, then `held` while carried, without a shadow when
  dragged) and landing where they are put down (`drop`, the shadow fading
  in).
- **Not synced:** each computer keeps its own arrangement.

## Volume mixer

ADR-066. `crate::mixer::VolumeMixer` (managed state) reads and sets the
default output device's volume and each program's through the platform's
[`AudioBackend`]: Core Audio on Windows (`mixer/wasapi.rs`); on Linux
`pactl` with PulseAudio or PipeWire (`mixer/pulse.rs`), else `pw-dump` and
`wpctl` with PipeWire and WirePlumber (`mixer/pipewire.rs`, ADR-068),
chosen on each call by what is on `PATH`; none on macOS.
Nothing is stored and nothing runs in the background.

- **Channels.** `volume_mixer` returns the output (`id` `output`) and one
  channel per program (`app:<key>`, the key a process id, else a
  PulseAudio application name or stream index; `app:system` for Windows'
  system sounds), each with its name, its level (whole percent, 0–100),
  whether it is muted and whether it plays now; or, where the system has
  nothing to use, why (`unavailable`). `set_mixer_level` and
  `set_mixer_muted` change one channel (every stream of a program) and
  return it as the system then has it; a program that ended meanwhile is
  refused with "no longer playing sound". Switched off, `volume_mixer`
  says so and the two others refuse.
- **The page** (`src/VolumeMixer.svelte`, Ctrl+8) reads the volumes when
  it opens, on window focus, when the window becomes visible and on
  **Refresh**. A slider follows dragging, the arrow keys and the mouse
  wheel: over the track or its number, one notch changes it by 1 %
  (`WHEEL_STEP`) and the page does not scroll; elsewhere the wheel
  scrolls the page. Levels reach Rust one at a time per channel, only the
  latest waiting (`LevelSender` in `src/volumeMixer.ts`).

[`AudioBackend`]: ../../src-tauri/src/mixer/mod.rs

## Network

ADR-076 to ADR-078. `crate::network::Network` (managed state) reads this computer's
network (`network/system.rs`: the `netdev` crate, `/proc` on Linux, the IP
Helper API on Windows), keeps a history in `network.sqlite3`
(`storage/network.rs`) and, on a click only, asks Cloudflare
(`network/cloudflare.rs`) or traces the route to it (`network/route.rs`). The rules are in `network/model.rs`.

- **Commands.** `network_status` (the interfaces with their addresses,
  gateway, DNS servers, MTU and link speed, and the computer's name),
  `network_traffic` (every interface's counters), `network_connections`
  (TCP connections and UDP sockets with their programs, at most 1,000,
  those in use first; or why there are none), `network_history` (traffic
  per hour and per interface from a time on, and the speed tests),
  `clear_network_history`, `find_public_addresses`, `run_speed_test`
  (progress on a channel; one at a time), `cancel_speed_test` and
  `trace_network_route` (the route, one at a time), and for the world map
  `location_data_status`, `download_location_data`,
  `cancel_location_download`, `delete_location_data`, `locate_addresses`
  and `open_location_source`. Switched
  off, `network_status` says so and the others refuse.
- **Counting.** Once a minute the network cards' counters are read
  (`Recorder`); the first reading after a start is only where counting
  begins, so traffic while sotyware or the feature is off is not counted.
  A counter that went down started again (macOS: wrapped at 4 GiB).
  Written every fifth reading, when the page reads the history, and when
  the feature stops or sotyware quits.
- **The map** (`src/NetworkMap.svelte`, rules in `src/networkMap.ts`):
  this computer, its router and the internet, drawn from the interface the
  internet is reached through; **Trace the route** adds every step between.
  `route::trace` pings `1.1.1.1` with a TTL of 1, 2, 3…, eight steps at
  once, three times each with 1 s to answer, until the target answers, a
  router refuses, eight steps in a row are silent, or 32 steps: about 4 s,
  at most 12. Silent steps are drawn as "No answer"; the router is
  recognised by the gateway's address, others are named by what their
  address tells (private, a provider's shared range, internet). A route is
  dropped when the interface, its gateway or IPv4 address changes, and
  when the page is left.
- **The world map** (`src/NetworkWorldMap.svelte`, rules in
  `src/worldMap.ts`): the traced steps that can be placed, joined in order,
  from the whole world to about 300 km across (drag, the wheel once the map
  was clicked or with Ctrl, arrow keys, `+`, `-`, `0`). Places come from
  DB-IP's city database (`network/location.rs`): downloaded on a click
  (this month's, else last month's), unpacked, checked and moved into place
  as `network-locations-<month>.mmdb`; read whole for one lookup and
  dropped. `trace_network_route` also asks `https://1.1.1.1` for the public
  address and for the site that answered, an airport's code: a database
  cannot place an address that is in hundreds of cities. A place too far
  away for the step's response time (100 km a millisecond, there and back)
  from Cloudflare's site is left out. The public address is shown where its
  provider registered it, apart from the route's line and without a circle:
  that is not where the computer is. What is not on the map is listed with the reason. The
  background, `src/assets/world-map.json`, is built by
  `scripts/build-world-map.mjs` from Natural Earth and OurAirports (public
  domain) and loaded as a chunk of its own.
- **The page** (`src/Network.svelte`, Ctrl+5; `src/network.ts` has the
  typed commands and pure rules): speed now with peaks, data used today,
  active connections; a live chart of one or five minutes
  (`NetworkLiveChart`), for all cards or one interface; that interface's
  details and the public address; the speed test (`NetworkSpeedTest`);
  data used by hour, day or month (`NetworkUsageChart`), also as a table;
  every interface's totals, packets, errors and drops; and the
  connections by program with a search (`NetworkConnections`). It reads
  the counters every second, interfaces and connections every 10 s and the
  history every minute, only while it is open, visible and not paused.
  Leaving it cancels a running speed test.
- **Not synced:** neither the data nor the feature's switch.

## Performance

ADR-083. Not a feature: nothing runs while its page is closed.
`crate::performance::Performance` (managed state) reads the system's
counters (`performance/system.rs`: `/proc` on Linux, the tool help and
process status APIs on Windows, `getrusage` and libproc on macOS).

- **Command.** `performance_reading`: sotyware's own processes and the
  browser engine's among what it started (processor time, memory, threads),
  the computer's processors, memory and processor time, how long sotyware
  runs, and the last time in the background. Counters only grow; the page
  computes shares from two readings (`src/performance.ts`).
- **In the background.** `dashboard_rest::follow` notices that the dashboard
  went out of sight (hidden, minimized) or came back, and has the counters
  read once each time; the last such period is kept in memory
  ([lifecycle.md](lifecycle.md#out-of-sight)).
- **The page** (`src/Performance.svelte`, Ctrl+7): processor and memory now
  and over five minutes (`LiveChart`), the background, the time running, the
  processes, and the features turned on. It reads every 2 s, only while it
  is open and visible, and does not average over a break.
- **Not counted:** on macOS the browser engine's processes (the system does
  not tell whose they are).

## Adding a built-in feature

1. Create `src-tauri/src/features/<name>.rs` with a type that implements
   `Feature`. Pick a lowercase kebab-case `id` and never change it once
   released. Make `start()` clean up after itself on error, and `stop()` release
   everything `start()` acquired (join threads, close handles).
2. Add `mod <name>;` and one `Box::new(...)` line to `builtin()` in
   `features/mod.rs`, at the feature's place in the alphabet by `name`
   (Settings lists them in this order, and it is also the start order).
3. Unit-test the feature in its own file: start, stop, and its error paths. The
   existing `builtin_features_*` tests check registration and a clean
   start/stop of every built-in feature automatically.
4. If the frontend needs more than enable/disable, add a command as described
   in [Frontend](#frontend), with an ADR.
5. Update [status.md](../status/status.md) and, if the feature changes what the
   desktop tests see, the tests.

Nothing else changes: no edits to `lib.rs`, the capability or the frontend for
a feature without its own command.

## Deferred

These are intentionally not built: events from Rust to the page (state changes are seen only by the page that made
them); a way for a running feature to report a later failure (it stays
`running`); feature dependencies or ordering beyond the list; a feature context
(for example an `AppHandle`) passed to `start()`, to be added when a feature
needs one; a per-feature command guard; a feature-management UI; third-party
plugins, WASM and hot reloading; automatic recovery from a corrupt preferences
database; sync of preferences between devices. See
[roadmap.md](../status/roadmap.md).
