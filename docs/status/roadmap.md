# Roadmap

Nothing on this page is implemented. Implemented features are listed only in
[status.md](status.md). Move an item there when it is done, and record any
architectural decision it needs in
[decisions.md](../architecture/decisions.md).

## Next: finish Milestone 0 (validation)

In priority order:

1. **Finish Windows validation.** Windows 11 is built and passes the headless
   suite and the automated
   [Windows desktop test](../development/testing.md#windows-desktop-test),
   including the NSIS-installed copy, at `e8834fd` (with the test fix `71442d3`);
   the built-in feature foundation passed the headless suite and the extended
   desktop test (90 checks) at `3a8a715`, from the build output only.
   Still to do: a person running the
   [manual checklist](../development/testing.md#manual-check-real-desktop-linux-or-windows)
   on Windows 11, the MSI installer (needs an elevated install), and everything on
   Windows 10. Record results in the [validation matrix](status.md#validation-matrix).
2. **Validate on real Linux desktops:** GNOME (with and without the AppIndicator
   extension), KDE Plasma, XFCE, and a real Wayland session. Since
   2026-12-03 a second, temporary development machine is a native Ubuntu
   26.04.1 desktop: GNOME on Wayland with the Ubuntu AppIndicators extension
   enabled, so GNOME with the extension and a real Wayland session can be
   run there while it is in use (the
   [2026-11-10 survey](status.md#real-linux-desktop-availability-2026-11-10)
   describes the main machine, WSL2). There, on 2026-12-09,
   `tests/desktop/gnome.py` drove the manual check's steps 1–7, 9 and
   11–13 (dashboard-only mode in a private session bus): 51 passed, 3
   failed (a minimized dashboard was not restored), 1 skipped
   ([status](status.md#real-gnome-desktop-on-wayland-driven-2026-12-09));
   after the fix the same day, 55 passed
   ([status](status.md#a-minimized-dashboard-restored-on-gnome-wayland-2026-12-09)).
   Step 10 (Cloud Storage with GNOME Keyring) is driven too since the
   same day, against a local server: the whole driver 77 passed, 0
   failed, 1 skipped
   ([status](status.md#step-10-on-gnome-cloud-storage-with-gnome-keyring-driven-2026-12-09)).
   Still to do there: a person's look at the icon and menu in the top bar
   and the keyring's unlock prompt. KDE Plasma, XFCE and GNOME without
   the extension still need a VM (for example VirtualBox), a live USB
   session or another Linux machine, which is the user's decision. With the `ksni`
   backend, check in particular that the icon shows and that a left click opens the
   dashboard. Without a tray host (vanilla GNOME, an XEmbed-only panel), run the
   dashboard-only steps of the manual checklist.
3. **Install and run the bundles** (`.deb`, `.rpm`, AppImage, the Windows MSI). The
   NSIS installer is done on Windows 11 (silent mode), at `e8834fd`, before
   the cloud storage work.

## Releases (Windows 11 only)

Releases `v0.1.0` (2026-11-15) to `v0.1.8` (2026-12-03) are published,
unsigned ([first release](status.md#first-release-v010-2026-11-15),
[latest](status.md#release-018-2026-12-03)). What is still open before any
platform may be called supported is below. Scope and procedures:
[release.md](../development/release.md).

1. Done 2026-11-14 at `369d0cb`: `ci.yml`, `isolation-guard.yml` and a
   manual `release-build.yml` passed on GitHub
   ([status.md](status.md#ci-coverage-of-the-test-profile-and-recorder-tests-2026-11-14)).
2. Choose and obtain code signing (certificate or signing service), wire it
   into a protected, manual release job, verify the signatures.
3. Run the [installation test plan](../development/release.md#installation-test-plan-disposable-windows-11)
   on a disposable Windows 11 VM or machine, with signed installers.
4. Drive Windows drag and drop from Explorer and the keyboard shortcuts
   with real input once (the manual procedure in release.md, test-profile
   build only).
5. Done 2026-11-14: the placeholder icons are replaced
   ([status.md](status.md#application-icons-2026-11-14)); seen in the
   running test-profile app on Windows 11 at 100 % (window, taskbar, tray,
   [status](status.md#application-icons-in-the-running-app-on-native-windows-11-2026-11-14));
   pushed and passed `ci.yml`, `isolation-guard.yml` and `release-build.yml`
   at `f9a0c71` ([status](status.md#hosted-runs-at-f9a0c71-icons-pushed-2026-11-14));
   Explorer, Start menu, other scalings and the installers are part of the
   installation test (3).
6. Updates through GitHub Releases (ADR-036, ADR-039): the repository
   settings, the `release` environment, the release key and
   `SOTYWARE_ALLOW_UNSIGNED_WINDOWS` are in place and releases are
   published from `casualsoty/sotyware`; one update was installed for real
   on the maintainer's Windows 11, 0.1.0 → 0.1.1
   ([status](status.md#the-first-update-through-the-app-010-to-011)).
   Still to do: the same on a disposable machine as part of the
   installation test (3), checking the data folder and credentials
   survive; Authenticode signing replaces the unsigned variable with (2).
7. The redesigned dashboard passed `windows.ps1` on the real Windows 11
   desktop, 130/0 with every title bar, frame and placement check
   ([status](status.md#release-011-2026-11-16)). Still to do: a person's
   look at it in WebView2 at 150 % and on several monitors (see
   [Desktop UX](#desktop-ux-usage-snapshots-accounts-after-adr-040-to-adr-042) 1).

## The account service on the maintainer's NAS (after ADR-080)

1. Publish a release that carries the server's files.
2. Set it up on the UGREEN DXP2800 and correct
   [nas-server.md](../user/nas-server.md) where UGOS differs.
3. Move the service ([server-setup.md](../development/server-setup.md#17-move-the-service-to-a-nas)),
   after deciding about other people's accounts and changing the privacy
   notice.
4. Update it once from the app with the release after that.
5. Off-site, encrypted backups from the NAS.
6. Later, if wanted: reachable from outside (a public name and certificate;
   the app already accepts a server without a fingerprint).

## Desktop UX, usage, snapshots, accounts (after ADR-040 to ADR-042)

1. `tests/desktop/windows.ps1` with its title-bar and placement checks:
   passed 130/0 on native Windows 11 on 2026-11-16
   ([status](status.md#release-011-2026-11-16)). Still to do: the manual title
   bar check (snapping by dragging and by Win+Arrow) in [testing.md](../development/testing.md#manual-check-title-bar-and-window-placement-windows-11),
   at 100 % and 150 % scaling and on two monitors.
2. Measure a real bucket at Backblaze (read-only) and compare with the
   Backblaze console; the same at Hetzner when an account exists.
3. Delete a sotyware snapshot at a real destination (a throwaway backup)
   and check what the provider kept.
4. Production account service: deployed on 2026-11-17 (ADR-045) and
   `PRODUCTION_SERVER` set. Still open before a release enables accounts
   for other people: once, a rebuild on a scratch VM by
   [server-setup.md step 14](../development/server-setup.md#14-if-the-vm-is-lost)
   (the off-host backups of ADR-047 run since 2026-11-17), a
   privacy notice (data stored in the US, mail through Brevo; drafted in
   [privacy.md](../user/privacy.md), its open points settled 2026-11-17;
   `privacy@sotyware.com` working, linked from the app, no legal review
   wanted; in effect since 2026-11-17 with `v0.1.2`), an external
   review of the service and the vault design. `v0.1.2` was released on
   2026-11-17 without the rebuild and the review
   ([status](status.md#release-012-2026-11-17)); both stay open.
5. Notes and macros through the account (ADR-056, implemented
   2026-12-03, [status](status.md#notes-and-macros-sync-through-the-sotyware-account-2026-12-03);
   released in `v0.1.8` on 2026-12-03,
   [status](status.md#release-018-2026-12-03)). Still to do:
   - **the privacy notice:** the maintainer decided on 2026-12-03 to
     drop the 30-day waiting period for future changes; that change and
     the newly synced data are announced in [privacy.md](../user/privacy.md#announced-changes-in-effect-from-2027-01-02)
     with effect from 2027-01-02, and (also 2026-12-03, ADR-060) apply
     earlier to an account whose user turns them on. Both are named in
     `v0.1.8`'s release notes. To do: on 2027-01-02 fold the announced
     text into the notice's body;
   - **the service** has migration 3 (`/v1/items`) since 2026-12-03,
     installed by `v0.1.8`'s release run (ADR-061); watch the backup
     size as accounts turn it on;
   - run it between two real computers (Windows 11), including an old
     `v0.1.7` that must refuse the new vault, not delete anything.
   A sync shortly after a change: done 2026-12-03 (ADR-057). Settings
   (the overlay's settings and programs without its window placement, the
   autoclicker's settings and profiles, every feature switch, the theme,
   favorites): done 2026-12-03 (ADR-058); note sets, usage history,
   folder syncs (as suggestions) and backup runs: done 2026-12-03
   (ADR-059). Before 2027-01-02 all of it syncs only once turned on
   (ADR-060).

## macOS (after ADR-037)

1. Done: `macos.yml` passes on both architectures since `ec42d41`
   ([status](status.md#hosted-runs-at-ec42d41-macos-passes-2026-11-15)) and
   runs on every push to `main`; `release.yml` builds both unsigned macOS
   packages ([dry runs](status.md#release-dry-runs-2026-11-15)).
2. Obtain an Apple Developer ID certificate and an App Store Connect API
   key; set the secrets in the `macos-signing` environment ([macos.md](../development/macos.md#signing-and-notarization));
   run `macos.yml` again and check signing and notarization.
3. On an Apple Silicon and an Intel Mac: the manual check in
   [macos.md](../development/macos.md#signing-and-notarization), then an
   update from one signed release to the next.
4. A monochrome template image for the menu bar icon.

Fixes found during validation come before anything below.

## Cloud storage (after the proof of concept)

The proof of concept is in [cloud-storage.md](../architecture/cloud-storage.md);
the provider recommendation (Backblaze B2, EU Central) is in
[cloud-providers.md](../architecture/cloud-providers.md#recommendation). In
order:

1. **Run the opt-in integration tests with real accounts.** Backblaze B2:
   done 2026-11-11 on WSL2 and native Windows 11, no profile correction needed
   ([status.md](status.md#backblaze-b2-against-the-real-provider-2026-11-11)).
   Hetzner: not run, needs the user's account
   ([how](../development/testing.md#cloud-storage-integration-tests)).
2. Confirm VAT and currency charges on the first Backblaze invoice, and set the
   bucket's lifecycle rule (keep only the last version).
3. Credentials in the OS credential store: done 2026-11-11 (ADR-017,
   [status.md](status.md#os-credential-store-2026-11-11)). Linux without a
   Secret Service stays unsupported for accounts by design. Open: a run on a
   real Linux desktop session (GNOME, KDE/KWallet) with an unlock prompt
   answered by a person.
4. Account management in the dashboard: done 2026-11-11 (ADR-018, not a
   feature; `cloud-accounts.sqlite3` stays separate;
   [status.md](status.md#cloud-storage-dashboard-2026-11-11)). Open:
   - the Backblaze connection check: done once on WSL2 2026-11-11
     (`backblaze_b2_connection_check`,
     [status.md](status.md#cloud-storage-ui-end-to-end-and-backblaze-connection-check-2026-11-11));
     and the UI tests against Backblaze (`tests/desktop/cloud-ui.sh b2`
     19/19 and `windows-cloud-ui.ps1 -Mode b2` 23/23, once each,
     [how](../development/testing.md#cloud-storage-ui-end-to-end-test));
     still to run: repeats of those (one run each so far), the
     round trip again (it calls the check too), and Hetzner's for the first
     time;
   - a person's run on a real Linux desktop (GNOME Keyring or KWallet with an
     unlock prompt) and on Windows 10.
5. Read-only bucket browsing: done 2026-11-11 (ADR-019, `list_cloud_folder`,
   [status.md](status.md#cloud-storage-bucket-browsing-2026-11-11)). Open:
   - seen at Backblaze with content on 2026-11-11: a temporary dataset of
     1,040 objects (nested and marker-only folders, odd names, 1,010 entries
     in one folder) created, browsed through the Rust listing and through the
     UI on WSL2 and Windows 11, and deleted by version id
     ([status.md](status.md#cloud-storage-browsing-a-temporary-dataset-at-backblaze-2026-11-11));
     still open: Hetzner for the first time, and a person's look at a real
     bucket on a real Linux desktop;
   - keys restricted to a file name prefix cannot reach their prefix in the
     UI ([limitations.md](limitations.md#cloud-storage)): decide whether the
     browser should start at a configured folder (the UI test needed a
     second, read-only key without a prefix);
   - Backblaze answers a continuation token it never issued with its first
     page instead of an error (seen with a made-up token; an expired one was
     not tried): decide whether Load more should detect a page that starts
     over (today the page only drops the repeated rows).
6. Single-file downloads from the browser: done 2026-11-12 (ADR-020,
   `download_cloud_file`, `cancel_cloud_download`, `retry_cloud_download`;
   native save dialog opened by Rust, progress on a Tauri channel, cancel,
   retry, one at a time;
   [status.md](status.md#cloud-storage-single-file-downloads-2026-11-12)).
   Open:
   - a download from a real provider: done once at Backblaze on 2026-11-12
     (WSL2, Rust download path without the dialog, a temporary file;
     `GetObject` returned `Content-Length` and the stored `sotyware-sha256`;
     [status.md](status.md#one-download-from-backblaze-2026-11-12)), and once
     through the native Windows 11 dashboard and save dialog on 2026-11-12
     ([status.md](status.md#real-backblaze-download-through-the-windows-dashboard-2026-11-12));
     still open: the UI against a real provider on Linux, and Hetzner;
   - a person's run with the dialogs on a real Linux desktop (GNOME/KDE,
     possibly the XDG portal instead of GTK's own dialog) and Windows 10;
   - stale `.sotyware-partial` files left by a killed process: removed at
     the next start through the operation journal (ADR-030); a path that
     cannot be written as UTF-8 is not found
     ([limitations.md](limitations.md#cloud-storage)).
7. Uploads: the backend lifecycle (ADR-021) and the batch commands
   (ADR-022: up to 100 picked files, one after another, never overwriting,
   cancel, retry, multipart cleanup in memory) are done, in-process server
   only ([status.md](status.md#upload-batches-backend-and-commands-2026-11-12)).
   The upload UI in the bucket browser (Upload files… in the current
   folder, per-file rows with progress, Cancel, Try again, skip and "needs
   inspection" explanations; leaving the browser cancels) is done too,
   tested with mocked commands only
   ([status.md](status.md#cloud-storage-upload-ui-2026-11-12)).
   The release binary's upload workflow with the native GTK multi-file
   dialog passed against the in-process server on the Linux virtual display
   ([status.md](status.md#cloud-storage-uploads-through-the-release-binary-on-a-virtual-display-2026-11-12)).
   The same workflow passed on the native Windows 11 desktop with the
   Windows multi-file dialog, except one defect
   ([status.md](status.md#cloud-storage-uploads-on-the-native-windows-11-desktop-2026-11-12)),
   fixed on 2026-11-13 by a locally patched rfd (ADR-023; native Windows 11
   upload and save dialog with an unpaired-surrogate name passed,
   [status.md](status.md#windows-dialog-paths-with-unpaired-surrogates-2026-11-13)).
   Drop the patch once a fixed rfd reaches `tauri-plugin-dialog`.
   The opt-in Backblaze upload test passed through the Rust batch path
   once on WSL2 and once on native Windows 11
   ([WSL2](status.md#uploads-at-backblaze-2026-11-13),
   [Windows](status.md#uploads-at-backblaze-on-native-windows-11-2026-11-13)).
   Uploads through the Windows dashboard and native dialog at Backblaze
   passed once (2026-11-13,
   [status.md](status.md#dashboard-upload-at-backblaze-on-native-windows-11-rerun-passed-2026-11-13)).
   **Next:** the same at a real provider on a real Linux desktop and on
   Windows 10.
   Later: whether incomplete multipart uploads need a persistent registry
   or a documented lifecycle rule.
8. File management (ADR-026: folders, rename, copy, move, delete,
   restore, search, previews, share links, several-item downloads, folder
   uploads, drag and drop, favorites): implemented 2026-11-14; audited
   and driven on the Linux virtual display and native Windows 11 against
   local servers, in test profiles
   ([status.md](status.md#file-management-desktop-tests-and-audit-2026-11-14)).
   **Next:**
   - drive what is still not driven: the folder dialogs (GTK and Windows),
     a drop from a real file manager, the clipboard, Ctrl/Shift-click with
     the pointer on a real Linux desktop;
   - with the user's approval and a disposable test prefix, one run at
     Backblaze per operation (does it accept `x-amz-copy-source-if-match`,
     return `x-amz-delete-marker`, allow `GetBucketVersioning` and
     `ListObjectVersions` with the test keys); Hetzner later;
   - decide on multipart copy above 5 GiB and a ZIP download only if
     needed.
9. ~~restic orchestration~~: superseded by sotyware's own backup engine
   (ADR-031, implemented 2026-11-15 against local servers). **Next for
   backups:** with explicit approval and isolated test buckets, one run of
   the backup → verify → restore cycle between two real providers
   (Backblaze B2 → Hetzner or a second B2 account), including a key without
   delete rights at the destination and a bucket with Object Lock; desktop
   driver steps for the Backups page; desktop notifications for failed
   scheduled backups (would need `tauri-plugin-notification`).
10. Cost estimates: done 2026-11-15 (ADR-041; usage measured by listing,
    price lists in `src-tauri/pricing/`, 30-day estimates;
    [cloud-storage.md](../architecture/cloud-storage.md#storage-usage-and-cost-estimates)).
    Next: one measurement at Backblaze and at Hetzner compared with their
    consoles' figures, and a check of the price lists before each release.

Folder sync is implemented (ADR-043, [below](#folder-sync-after-adr-043)); a
virtual filesystem stays an idea (temporary share links exist, ADR-026;
public ACLs do not).

## Folder sync (after ADR-043)

- The Sync tab's desktop driver (the `sync` phase of `cloud-ui.sh` and
  `windows-cloud-ui.ps1`) exists and passed on the Linux virtual display
  and native Windows 11 against a local server: folder chosen in the
  native dialog, both directions, rename, sync trash, conflict, restart,
  turning off
  ([status](status.md#desktop-tests-for-folder-sync-sign-up-and-the-github-pages-2026-11-17)).
  Not driven yet: pause, moving the sync folder, changes made in Explorer
  or a file manager; then the release binary on native Windows 11 (file
  locking by Office, junctions, NTFS case rules, a disconnected USB
  drive).
- With the maintainer's approval, one sync against a test bucket at
  Backblaze (ETags of single and multipart objects in listings and `HEAD`,
  delete markers, listing costs), and later Hetzner.
- A large-bucket run (100,000 objects) for planning time and memory.
- Possible later features, each a decision of its own: online-only files
  on demand (Windows Cloud Files API), selective folders (the configuration
  has a prefix), per-sync bandwidth limits, exclusion patterns, several
  syncs per bucket.

## Autoclicker (after ADR-050)

- With the maintainer's go-ahead, run `tests/desktop/windows-autoclicker.ps1`
  once more: on 2026-11-19 it passed 101 of 102 checks, and its one failure
  (the shortcut field's refusal without a name for UI Automation) is fixed
  but was checked only through UI Automation on a private desktop
  ([status](status.md#the-autoclicker-page-on-windows-11-the-drivers-first-runs-2026-11-19)).
- A real Linux X11 desktop (GNOME on Xorg, KDE on X11).
- Possible later work, each a decision of its own: a macOS backend
  (CGEvent, event tap, Accessibility permission), a Wayland backend through
  the RemoteDesktop portal / libei, typing text as text, relative mouse
  movement for games, conditions and variables, scheduled starts, and
  starting sotyware at login or minimised (see [Ideas](#ideas-not-decided)).

## Gaming notes overlay (after ADR-052)

- A real game in borderless and exclusive fullscreen on Windows; a real
  Linux desktop with a compositor (GNOME on Xorg, KDE), and Wayland;
  monitors with different scalings.
- Notes for each program (ADR-055,
  [status](status.md#notes-for-each-program-2026-12-02)): Guild Wars 2
  itself (its window title, its launcher sharing `Gw2-64.exe`, a hidden
  window at exit).
- Possible later work, each a decision of its own: macOS (see-through
  windows through Tauri's private API, a shortcut backend, the window in
  front), images in notes, timers.

## Guild Wars 2 backups (after ADR-065)

- Run a Guild Wars 2 backup on the maintainer's Windows 11 into a
  Backblaze bucket, restore it into an empty folder and compare; play and
  close the game to see the backup start 30 s later (launcher included).
- A desktop driver for the form (test-profile build, a fake game folder).
- Possible later work, each a decision of its own: Blish HUD's and TacO's
  program folders, restoring into the game's folders with the game
  closed, other games or a general "back up a folder" job, the backup
  when the game closes on Linux (Wine, Proton).

## Calendar (after ADR-064)

- Create the Google client and set the repository variables
  ([google-calendar.md](../development/google-calendar.md)), then link a
  real Google Calendar on Windows 11 and run the card's actions against
  Google.
- Google's verification of the app for its two scopes (privacy notice,
  homepage, a video of the sign-in), so links no longer end after 7 days
  and more than 100 people can link.
- A desktop driver that links through a fake Google (the test-profile
  build records the sign-in address; the driver answers the redirect).
- Possible later work, each a decision of its own: a week view, more than
  one Google account, other calendars (CalDAV, Microsoft), reminders.

## Known follow-ups (not started, no design yet)

- WebKit's web process crashes as sotyware quits, in Mesa's and libEGL's
  destructors. On a real GNOME desktop ADR-062 (the webviews closed
  first) took it from 4 of 80 quits to 0 of 80
  ([status](status.md#webkits-web-process-no-longer-crashes-at-quit-on-gnome-2026-12-09));
  on GitHub's runner (Xvfb, Mesa 26.2.4) two web processes of about ten
  still crashed in one run, while ending in order
  ([status](status.md#hosted-runs-at-2119dcb-the-web-process-still-crashes-on-the-runner-2026-12-09)).
  Open: whether to report it upstream (Mesa, with the stack traces; the
  maintainer's decision; related reports exist at Fedora and WebKit), and
  whether anything else on sotyware's side helps on the runner.
- Possibly, a separate decision: making the headless check required by branch
  protection (needs `paths-ignore` reworked), or the real-desktop Windows test on
  a self-hosted runner in a logged-on session (security review first).
- libayatana-appindicator, which the binary never loads since `12a6185`:
  removed from the `.deb`'s Depends by `release.yml` since 2026-12-04
  (`scripts/deb-drop-appindicator.sh`; first in the next release). Still
  in the `.rpm`'s Requires and bundled in the AppImage
  ([limitations.md](limitations.md#linux-tray)); removing those means
  rebuilding the package after Tauri's bundler, for a later decision.
  Check the first release's `.deb` (`dpkg-deb -f … Depends`) and, once,
  that sotyware starts on a system without the library.
- Optionally report the libayatana-appindicator registration race upstream. It no
  longer affects sotyware
  ([limitations.md](limitations.md#historical-libayatana-appindicator-registration-race)).
- With every Tauri upgrade, check that the Linux-only `tray-icon` declaration
  still unifies with Tauri's copy and still selects `ksni`, and drop it once Tauri
  lets apps choose the backend
  ([ADR-011](../architecture/decisions.md#adr-011-linux-tray-uses-tray-icons-ksni-backend-not-libayatana-appindicator)).
- Make the D-Bus fallback warning visible (for example by installing a logging
  subscriber), if that is wanted.
- Built-in features: the manual checklist's step 9 (a person, Windows and
  Linux, now including restarts), and optionally feature checks in the Windows
  private-desktop test (`windows-isolated.ps1`) and a run on the NSIS-installed
  copy. The Windows build, headless suite and real-desktop Features and
  restart-persistence checks passed on 2026-11-11. The foundation and its saved
  choices are implemented ([features.md](../architecture/features.md)). The
  items they deliberately leave out are under Ideas.
- Feature preferences: check whether the NSIS/MSI uninstallers leave
  `%LOCALAPPDATA%\com.sotyware.desktop` (and so `preferences.sqlite3`) behind,
  together with the existing open question about the webview data
  ([limitations.md](limitations.md#feature-preferences)).

## Ideas (not decided)

These have been mentioned as possible future directions. There is no design, no
decision and no code for any of them. Do not implement them without an explicit
request and a recorded decision.

- Autostart on login.
- More local persistence beyond what AGENTS.md lists as stored today; a
  new table would be a new migration in `storage::MIGRATIONS`.
- Automatic recovery from a corrupt preferences database (for example renaming
  it aside and starting fresh). Rejected for now in
  [ADR-015](../architecture/decisions.md#adr-015-feature-preferences-are-stored-in-sqlite-behind-a-narrow-store-trait)
  in favour of manual recovery.
- A feature-management UI beyond the minimal Features section, events from
  Rust to the page for feature state, a way for a running feature to report a
  failure, and dependencies between features.
- Third-party plugins (possibly sandboxed WASM). The built-in feature registry
  ([ADR-014](../architecture/decisions.md#adr-014-built-in-features-are-rust-modules-in-a-fixed-registry))
  is not a plugin runtime.
- Synchronization beyond folder sync (ADR-043): online-only files,
  selective folders, bandwidth limits, exclusions (listed under
  [Folder sync](#folder-sync-after-adr-043)).
