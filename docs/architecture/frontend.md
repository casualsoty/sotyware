# Frontend: shell, pages and design system

Status: implemented 2026-11-15
([ADR-035](decisions.md#adr-035-the-dashboard-is-a-desktop-shell-with-a-sidebar-on-one-token-based-design-system)).
The dashboard is one Svelte 5 page (plain Vite, no router, ADR-001) in the
window `main`. It reaches Rust only through the commands listed in
[overview.md](overview.md#components-and-boundaries); this page describes
what it shows and how it is built. The gaming notes overlay has a page of
its own in its own window ([below](#the-notes-overlays-page)).

## Shell

`src/App.svelte` lays out two columns:

| Part | File | What it holds |
| --- | --- | --- |
| Title bar (Windows only) | `src/TitleBar.svelte` | The page's own title bar across the top ([below](#title-bar-windows)). |
| Sidebar | `src/Sidebar.svelte` | sotyware's name and mark (`src/Logo.svelte`; in the title bar instead on Windows), a link to the Overview there as in the title bar; the search ([below](#search)); the sections **Overview**, then every feature alphabetically: **Autoclicker**, **Backups**, **Calendar**, **Cloud Storage**, **Folder Sync**, **Network** (ADR-076), **Notes**, **Notes Overlay**, **Volume Mixer** (ADR-066) (links, `aria-current="page"` on the one shown; Ctrl+1 to Ctrl+7 for those with a page of their own, in that order; Calendar leads to its card on the Overview, Folder Sync to the Sync tab of the synced account's bucket, or the only account's, else to Cloud Storage, Notes Overlay to its Settings tab; sections and storage accounts scroll together in a low window; Autoclicker carries a dot while it runs something: green running, red recording, amber paused, with the words for screen readers, from the shell's one `AutomationModel` subscription, ADR-050); **Storage accounts**: one link per account, with a status dot, that opens its bucket, and a sync glyph coloured by its folder sync's state when it has one; below them one line summing every folder sync up (ADR-043; the shell's `FolderSyncModel` keeps one `watch_folder_syncs` subscription for the sidebar and the Sync tab); **Add storage account**; at the bottom **Backpack** (ADR-074) with the Coins collected beside its name (a coin and the amount; its label and tooltip say "Coins" and whether they are kept with the sotyware account or on this computer; ADR-063), **Account** (with a dot and tooltip for the sotyware account's sync state when there is an account, ADR-042) and **Settings**. Navigation only: every action belongs to a page. |
| Main area | `src/App.svelte` | One update notification when a version is available or installed (never on Settings › About & updates, which shows the same thing), then the page. |
| Coin | `src/CoinLayer.svelte` | The coin (ADR-063, ADR-071, [features.md](features.md#coins)): one button "Collect a coin, 10 Coins" at a random spot of the window, in a layer that lets every other click through, above the page and under dialogs; a "+10" rises where it was collected. The shell's one `CoinsModel` reads the Coins on startup, focus, page changes, after a sync and after a feature switch. |

Navigation is local state in `App.svelte` (`section`, `browsing`,
`settingsTab`; types in `src/navigation.ts`). On every change the new page's
`<h1>` receives focus (without a ring), so keyboard and screen-reader users
start where the page starts. The shell loads the account list once for the
sidebar; the Cloud Storage page reports every later change of the list back
(`onaccountschange`), and the sidebar opens a bucket or the add form through
the page's `browsing` (bindable) and `requestAdd` props.

**Narrow windows** (below 760 px): the sidebar becomes an overlay opened by
a button in a top bar (in the title bar on Windows), closed by Escape, a
click outside or a choice. The window's minimum size is 640×480
(`tauri.conf.json`); where it opens and how big is decided in Rust
([lifecycle.md](lifecycle.md#placement-and-chrome)).

### Search

Since 2026-12-22. The field at the top of the sidebar (`src/Search.svelte`,
Ctrl+K or ⌘K; in a narrow window that opens the sidebar) finds pages,
features, settings, storage accounts and each feature's switch by title
and keywords; every word typed must match, titles come before keywords,
case and accents do not count. While something is typed the results take
the place of the sidebar's links: arrows choose, Enter or a click opens,
Escape clears. The field is a combobox whose results are a listbox.

What is found is data in `src/search.ts` (`PLACES`, plus the storage
accounts and `list_features`), so **a new page or setting needs a line
there**. A result is a `Target` (`src/navigation.ts`): a page, with a tab
or an element id (`anchor`) where it has one; `open` in `App.svelte` goes
there, scrolls to the element and focuses it, waiting with a
`MutationObserver` for pages that draw after Rust answered, until the user
does something else. `src/search.test.ts` fails on an anchor no page has.
Not searched: the contents of notes, macros, backups and buckets.

### Title bar (Windows)

Since 2026-11-15 ([ADR-040](decisions.md#adr-040-on-windows-the-dashboard-draws-its-own-title-bar-the-window-opens-at-half-the-primary-work-area-and-remembers-its-place)).
On Windows the window has no native decorations, and `App.svelte` draws
`TitleBar.svelte` as the shell's first row (40 px, `--titlebar-h`) when
`getCurrentWindow().isDecorated()` answers `false` (a guess from the user
agent covers the first paint); anything else keeps the native title bar,
as on macOS and Linux. The bar continues the sidebar's colour and edge over
the sidebar column and the page's colour over the main column, so there is
no line between title bar and page. It holds the mark and the name (moved
from the sidebar; a button that opens the Overview, so not part of the drag
region), the page's name and the navigation toggle in narrow
windows, a refused window action as an inline alert, and the window
controls in a group named "Window": Minimize, Maximize/Restore (the icon
follows `isMaximized()`, read again after each resize) and Close, 46 px
wide caption buttons with Windows' own glyphs (Segoe Fluent Icons / MDL2
Assets), a light hover fill and the system's red for Close
(`--titlebar-*` tokens, light and dark). They are out of the tab order like
native caption buttons; the keyboard has Alt+Space, Win+Arrow and Alt+F4.
Everything that is not a control is Tauri's drag region
(`data-tauri-drag-region="deep"`): dragging uses the system's move loop
(Aero Snap included) and a double click maximizes or restores. While
another window is active the bar's text is dimmed. It stays above dialog
backdrops, as a native title bar does, so the window can be moved,
minimized or closed while a dialog is open. Close sends the same close
request as Alt+F4; in tray mode its tooltip says sotyware keeps running in
the tray.

## Pages

| Page | File | Notes |
| --- | --- | --- |
| Overview | `src/Overview.svelte` | Tray mode: the hint where sotyware keeps running ("system tray", "menu bar" on a Mac) and **Hide dashboard**; dashboard-only mode: the no-tray note. The calendar (`src/CalendarCard.svelte`, ADR-064, [calendar.md](calendar.md)) across the top while the feature `calendar` runs: link Google Calendar, one day's events (previous/next day, **Today**), **Add event**, an event opened to edit or delete it (read only when the user may not change it), **Unlink**. One card for every feature, alphabetically by title, marked **Off** or **Failed** when its feature does not run (`list_features`, read by the shell at startup and when the Overview opens): the autoclicker (what it runs), the Backpack with the Coins, backup jobs and how many need attention (`list_backups`), the notes overlay (off, or shown/hidden with its notes and shortcut; **Show/Hide overlay** and **Settings**, ADR-052), the calendar while it is off (else it is the band above), storage accounts and their last check, folder syncs and their state, the network, the notes and the volume mixer; then the sotyware account's sync and sotyware's version and update state. Reads only, but for showing and hiding the overlay and the calendar's own actions. |
| Cloud Storage | `src/CloudStorage.svelte`, `CloudAccountForm.svelte`, `CloudRecovery.svelte` | Account cards in a grid (status badge, bucket, region, endpoint, **Open bucket**, **Check connection**, Edit, Remove with confirmation), the add/edit form, interrupted work. Every account's connection is checked once at startup by the shell (`startupChecks.svelte.ts`, ADR-046). |
| Bucket browser | `src/CloudBrowser.svelte` and its panels | Full width. Back link, title and bucket/folder line, then four tabs (ADR-041, ADR-043): **Files** (everything below; kept mounted while another tab shows, so transfers go on), **Usage & costs** (`CloudUsage.svelte`; with a sync, also what it keeps on this computer), **Snapshots & backups** (`CloudSnapshots.svelte`) and **Sync** (`CloudSync.svelte`: the bucket kept in step with a folder on this computer, [folder-sync.md](folder-sync.md#status-and-the-sync-tab)), mounted when first opened ([cloud-storage.md](cloud-storage.md#storage-usage-and-cost-estimates)); the file manager's shortcuts act only on the Files tab. Files: breadcrumb, toolbar (Up one folder, Refresh, **Upload files…**, Upload folder…, New folder…, paste, Deleted items), search row, favourites and recent items, sort and filter bar, a sticky selection bar, the file table, a context menu (also from the ⋯ button and the keyboard), transfer panels (`CloudUpload`, `CloudOperation`, `CloudBulkDownload`, the download panel), a toast for the last action, dialogs (`Modal`): new folder, rename, destination picker (`CloudFolderPicker`), review of plans, properties and preview as a side sheet (`CloudProperties`). |
| Backups | `src/Backup.svelte` | Job cards with a health badge, the job form, task progress and results, snapshots and restore. |
| Autoclicker | `src/Autoclicker.svelte` and its tabs `AutoclickerOverview.svelte`, `AutoclickerClicker.svelte`, `AutoclickerRecorder.svelte`, `AutoclickerMacros.svelte` (with `AutoclickerEditor.svelte`), `AutoclickerProfiles.svelte`, `AutoclickerSettings.svelte`; `HotkeyInput.svelte`, `PlaybackForm.svelte` | ADR-050, [automation.md](automation.md). A wider column (72rem). Header with the profile switcher; banners when the feature is off (with **Turn on**) or the system has no input automation; a sticky bar with the running session, Pause/Resume and Stop on every tab; tabs **Overview** (status with metrics and controls, the profile, the shortcuts and whether each is registered, the program in front), **Clicker** (simple or advanced, saved to the profile as it changes), **Recorder** (record, live list, save or discard, options), **Macros** (library and the editor: details, shortcut, program, playback, timeline with a preview that sends nothing, paged action table with inline editing and bulk changes), **Profiles**, **Settings** (shortcuts by key capture, safety). Its own JavaScript chunk, loaded right after startup. |
| Notes | `src/Notes.svelte` | ADR-052, [notes-overlay.md](notes-overlay.md#notes). The gaming notes overlay's notes, edited on the dashboard whether or not the overlay runs: a list down the left (pinned first, a search field, each note's title and first line), the note on the right with its title, Pin, Move up/down, Duplicate, Delete… (asks first), **Edit** (the Markdown in a textarea with the overlay's formatting bar, keys and emoji menu, `noteEditing.ts`) or **Preview** (`NoteView.svelte` in the dashboard's colours: ticks and links work), and the save state; autosaved like the overlay (`noteAutosave.ts`). Reads the notes again when the status's `dashboardNotesSeq` moves (a change in the overlay), through the shell's `OverlayModel`. A note line when the overlay is off, with **Overlay settings**. |
| Account | `src/Account.svelte` | The optional sotyware account (ADR-032). |
| Settings | `src/Settings.svelte` | Tabs down the left (across the top when narrow): **General** (Appearance: System, Light, Dark; how closing the window behaves; keyboard shortcuts), **Features** (`Features.svelte`), **Notes overlay** (`NotesOverlaySettings.svelte`, ADR-052: on/off, show/hide, interactive/passive, look, size and place, note options, shortcuts by key capture with their registration, fullscreen games, reset; every change saved at once, one after another), **About & updates** (`Updates.svelte`, `DiskUsage.svelte`: the disk space taken, ADR-079, `Feedback.svelte`). The shell's one `OverlayModel` (`overlayModel.svelte.ts`) watches the overlay for this tab and the Overview, and opens this tab when the overlay asks for its settings. |

## The notes overlay's page

ADR-052, [notes-overlay.md](notes-overlay.md). `overlay.html` is a second
entry of the Vite build (`vite.config.ts`, `build.rolldownOptions.input`)
loaded by the overlay's window: `src/overlayMain.ts` mounts
`src/NotesOverlay.svelte` with the same tokens and base styles, always in
the dark palette (`data-theme="dark"`), on a transparent page; its own
chunk is about 37 KB beside the runtime it shares with the dashboard. A
rounded panel whose background takes the chosen opacity (the text stays
opaque, with a text shadow below 75 %) holds: a 36 px title bar (drag to
move, double-click to collapse; the note's name and checklist progress, or
the next unchecked item when collapsed; passive, opacity, collapse,
settings and hide buttons with tooltips; in passive mode a "Click-through"
badge instead), an alert line, a tab strip (pinned tabs first and sticky,
drag to reorder, arrows, Alt+Shift+arrows to move) with search and new
note, the note (its title field, Edit, a ⋯ menu: pin, duplicate, move,
delete with a confirmation) rendered by `NoteView.svelte` or edited in a
plain-text editor with a formatting bar and the save state, and a resize
grip. Passive, it shows the note only and keeps no focus. Pure logic is in
`noteMarkdown.ts` (the Markdown subset and the editor's keys) and
`noteAutosave.ts` (the autosave), commands in `notesOverlay.ts`.

## Design system

Two global stylesheets, imported once by `src/main.ts`:

- `src/styles/tokens.css`: every value as a custom property on `:root`.
  Type scale (`--text-xs` 12 px … `--text-2xl` 24 px, system font stack),
  a 4 px spacing scale (`--space-1` … `--space-12`), radii (6/8/12/16 px),
  sizes (`--control-h` 32 px, `--sidebar-w` 256 px, `--content-w` 56rem),
  layers, durations (zero with `prefers-reduced-motion`) and the colour
  roles: `--bg`, `--bg-sidebar`, `--surface`, `--surface-raised`,
  `--surface-2`/`-3`, `--border`/`-strong`, `--text`/`-muted`/`-subtle`,
  `--accent` (the blue of the icon tile) with `-hover`, `-text`, `-soft`,
  `--focus`, and `--danger`, `--success`, `--warning`, `--info`, each with
  `-soft` and `-border`. A dark palette redefines the colour roles only.
  Plain custom properties and `rgb()`: no `color-mix()` or CSS nesting, so
  older WebKitGTK and macOS WebKit render it.
- `src/styles/base.css`: element defaults (body, headings, buttons,
  inputs, selects with one chevron on every engine, checkboxes,
  `progress`, tables with sticky headers, scrollbars, focus rings) and the
  shared vocabulary:

| Class | Meaning |
| --- | --- |
| `button.primary`, `.danger`, `.primary.danger`, `.ghost`, `.small`, `.icon`, `.link` | the main action; a destructive one; its confirmation; a toolbar button; compact; icon-only (needs `aria-label`); a text action |
| `.callout` (+ `.neutral`, `.success`, `.warning`, `.danger`); `.notice`, `div/p.problem`, `div/p.error` | a message in the page's flow; the older names map to the same shapes |
| `.empty`, `.empty-state` | an empty list or folder |
| `.badge` (+ meanings), `.dot` (+ meanings) | a short status ("Connected", "Healthy") |
| `.card`, `.section-title`, `.meta-list`, `.actions`, `.toolbar`, `.spacer` | layout pieces |
| `.page`, `.page.wide`, `.page-header` (`.titles`, `.lede`) | the page column and its header |
| `.field`, `.check`, `.hint`, `.muted`, `.subtle`, `.text-danger`, `.spinner`, `kbd`, `.visually-hidden` | forms and small text |

Rules: a component's `<style>` holds layout that only it has and uses
tokens for every value; no colour literal outside `tokens.css` (the theme
swatches and the brand mark are pictures of fixed colours); meanings, not
colour names (`.danger`, never `.red`); status is never told by colour
alone (every badge has text). A `th` in `base.css` is a file table's
column header: sticky, on the page background, on one line. A component
whose `th` are row headers (`scope="row"`, as in the Estimated cost table
of `CloudUsage.svelte`) resets `position`, `background` and `white-space`,
or a long header keeps the table wider than its card.

**Accessibility tree (WebKitGTK).** Found 2026-11-15 by the Linux desktop
driver and confirmed by dumping AT-SPI: WebKitGTK leaves the text of a
plain `<span>` that is a **flex item** (a child of a `display: flex` box)
out of the accessibility tree, so a screen reader never reads it; and a
block box (`display: flex`/`block`) inside a **table cell** becomes a
second accessible object that repeats the cell's text. Therefore: put a
message's text directly in its `<p>` (the toast, the update notification,
"Last checked …", "N selected"), use a `<p>` rather than a `<span>` for text
that must be read inside a flex row (the Usage & costs tiles, whose figures
`cloud-ui.sh usage` found missing on 2026-11-16), and keep cell content
inline (the row icon is `inline-block`). The Autoclicker page's hints,
units, the Overview's shortcut labels and the editor's counts are
paragraphs too since 2026-11-18 (the Linux desktop test found the Clicker
tab's speed hint missing; "(optional)" inside a label and a table header's
hint stay `<span>`s). `src/CloudFileManager.test.ts`, `src/CloudUsage.test.ts`
and `src/Autoclicker.test.ts` pin the shapes;
after changing a layout, compare a page's `innerText` with an AT-SPI dump
(the method is in [status.md](../status/status.md#desktop-redesign-macos-and-github-releases-updates-2026-11-15)).

**Accessibility tree (WebView2).** Found 2026-11-19 by the Windows
desktop driver, then shown in Edge 157 (the engine of the WebView2 runtime)
with a page of variants read through UI Automation: inside a **table
cell**, an alert (`<span role="alert">` or `<p role="alert">`) is a Text
element with an **empty name**, its text hidden, while outside a table the
same alert is named by its text; a plain `aria-live` element in a cell is
no element of its own, its text only part of the cell's name. Narrator
announces a live region by its name, so an alert that can appear inside a
table cell carries its text as `aria-label` too: the shortcut field's
refusal (`HotkeyInput.svelte`, in the Settings tab's table and the
editor's), which the driver found without a name. WebView2 also names a
list item from its whole text without spaces between its parts ("0.1.0 ·
DisabledClicks, records …" in Settings › Features).

**Icons** are `src/Icon.svelte`: 24×24 line drawings in the current text
colour, drawn for sotyware, always `aria-hidden` next to a control that has
its own name. The brand mark in the sidebar and About is the application
icon's 32 px drawing (`src-tauri/icons/source/sotyware-32.svg`).

**Theme** (`src/theme.ts`): `system` (default), `light` or `dark`, saved
under `sotyware.theme.v1` in the webview's `localStorage` and, since
2026-12-03, by Rust too (`set_appearance_theme`, in `preferences.sqlite3`)
so the sotyware account syncs it (ADR-058). After the first paint and
after each sync the page asks Rust (`appearance_theme`) and takes its
value; a choice made before Rust kept one is handed over once. Applied before
the first paint as `data-theme` on `<html>`, and passed to the window's
`setTheme` so the title bar matches. Storage that is unavailable or throws
only means the system theme; Settings says when a choice could not be
saved. The webview, not sotyware, writes it to disk: on Linux WebKitGTK
commits it 0.5 s later, or just after sotyware quits, so a sotyware
started again within that moment can miss it
([limitations](../status/limitations.md#dashboard-adr-035)); on Windows
WebView2 commits it 5 s later, or as soon as sotyware ends (after a tray
Quit as after a kill), and a sotyware started again at once still read it
(seen after a kill;
[status](../status/status.md#the-theme-check-on-windows-webview2-after-a-quick-quit-2026-11-18)).

## Numbers and dates

Since 2026-11-24 the page writes every number and date in **en-US**, the
language of its text, whatever the webview's language: `LOCALE` in
`src/format.ts`, chosen by the maintainer over following the webview's
language ([status](../status/status.md#numbers-and-dates-in-en-us-2026-11-24)).
The webview's language is not the user's number format anyway: WebView2
follows the Windows display language, not the regional format, and
WebKitGTK the environment's locale (under `C.UTF-8` en-US-POSIX: "1234",
"$ 1.39"). Left to it, counts, amounts and dates mixed with what never
followed it (the sizes, the autoclicker's counts, the details Rust writes):
"5.00 GB in 1 234 files" in French, "1,39 $US" beside "at USD 6.95 per TB".

- **Counts:** `formatCount` ("1,234", rounded to a whole number).
- **Sizes:** `formatSize` ("3.0 MiB") and `formatDecimalSize` ("1.23 GB"),
  with a decimal point by construction (`toFixed`).
- **Amounts:** `formatMoney` in `src/cloudUsage.ts` ("$1.39", "€6.49").
- **Dates and times:** `formatDateTime`, `formatDate` and `formatTime`,
  with a page's own options where it gives them ("3/4/2026, 2:05:06 PM",
  "Mar 4, 2026, 02:05 PM" in the bucket browser, "March 4, 2026" for a
  release).
- **The rule:** every locale-sensitive formatting call in `src/` names
  `LOCALE` (`toLocaleString` and its date and time forms, the `Intl`
  formatters). `src/format.test.ts` fails on one that does not, and checks
  the helpers as a webview in other languages would run them
  ([testing.md](../development/testing.md#frontend-tests)).
- **Not covered:** sorting follows the webview's language (`fileList.ts`'s
  collator, the macro library's `localeCompare`); Rust's own text writes
  amounts as `USD 6.95` and its counts without grouping, as the page does
  with numbers it puts straight into a sentence ("1000 items shown")
  ([limitations](../status/limitations.md#dashboard-adr-035)).

## Interaction

- **Keyboard:** Ctrl+1/2/3/4/5/6/7 (⌘ on a Mac) Overview, Autoclicker, Backups, Cloud Storage, Network, Notes, Volume Mixer (the sidebar's order);
  Ctrl/⌘+, Settings; Ctrl/⌘+K search (in the notes editor it makes a link). In a bucket: arrows and Shift+arrows, Enter, Ctrl/⌘+A,
  Ctrl/⌘+C/X/V (sotyware's own clipboard of items), Delete or ⌘⌫, F2,
  Ctrl/⌘+R or F5, Ctrl/⌘+F (search), Escape. The context menu takes focus
  and is walked with the arrows, Home, End; Escape or Tab closes it. Settings
  tabs follow the arrow keys. Shortcuts never act while a dialog is open or
  while typing in a field.
- **Dialogs** (`src/Modal.svelte`): focus moves to the first control (not
  the header's Close), Tab stays inside, Escape and the backdrop close
  unless the dialog is locked while something runs, focus returns where it
  was. `side` makes a details sheet along the right edge.
- **Controls that save as they change** (Settings › Notes overlay,
  Settings › Features, the Autoclicker's Settings tab, the Sync tab's
  interval) stay enabled while their change is saved: a disabled control
  ignores the keys it gets, and WebKitGTK can take the keyboard focus from
  it, so arrow keys on a select, or Space on a checkbox, changed nothing
  while and after its change was saved (until 2026-11-25). The saves wait
  in a queue, each computed from what the one before saved, and the
  overlay settings' reset waits there too; the controls show what is saved
  with the waiting changes applied, since Svelte sets a control's value
  whenever the value it is given changes: a control changed again
  meanwhile does not jump back when an earlier change is saved, and a
  refused change goes back to what is saved, with Rust's reason above.
  What the disabling protected stays: the features' switches are sent one
  at a time, in the order asked, each feature showing Starting… or
  Stopping… until its switch is answered, and one the list showed starting
  or stopping (switched elsewhere) is read again before a switch of it is
  sent, nothing being sent while it still is
  ([features.md](features.md#frontend)); the Sync tab's buttons wait for
  the interval's saves, and the select for the tab's other actions.
- **Motion:** short fades and slides (≤ 180 ms), none with reduced motion.
- **Drag and drop, native dialogs:** unchanged: files dropped on the window
  and every file or folder dialog are handled in Rust (ADR-020, ADR-022,
  ADR-026); the page only shows names and counts.

## Names the tests rely on

The headless tests (`src/*.test.ts`) and the desktop drivers
(`tests/desktop/`) find controls by role and accessible name. Kept as they
were: the section links (Overview, Cloud Storage, Backups, Account, now
also Settings, and Autoclicker since ADR-050: its link reads
"Autoclicker, running" (or recording, paused) while something runs), Hide dashboard, Add account, Open bucket, Check connection,
Edit, Remove, Remove account, Up one folder, Refresh, Upload files…,
Upload folder…, New folder…, Deleted items, Download, Copy to…, Move to…,
the context menu's items, `#cloud-storage-heading`, `section.browser`,
`li[data-account]`, `.bucket`, `.path`, `.count`, `.loading`, the table's
first three columns (Name, Size, Last modified). Changed on purpose:

| Before | Now |
| --- | --- |
| "← Back to accounts" | "Back to accounts" (an icon instead of the arrow) |
| folder names "📁 name" | "name" (an SVG icon, not part of the name) |
| features on the Overview | Settings › Features (since 2026-12-22 the Overview has a card per feature again, its switch stays in Settings) |
| page titles `h2` (`h3` in the browser) | `h1` |
| the sidebar adds "Add storage account" and one link per account | |
| the Overview's "Storage" and "Notes overlay" cards | "Cloud Storage" and "Notes Overlay", as in the sidebar (ids `overview-storage`, `overview-overlay` kept) |
| | the search field "Search sotyware" |
| | Settings › Notes overlay and the overlay's page (ADR-052): "Turn on", "Show overlay", "Hide overlay", "Make interactive", "Make passive", "New note", "New note (Ctrl+N)", "Edit the note", "More actions for this note", "Collapse to the title bar", "Expand", "Hide the overlay (notes are kept)", "Passive: let clicks through to the game", the "Note title" and "Note text (Markdown)" fields, the selects "Opens at" and the rest by their labels, checkboxes named by their item's text, "Click-through" in the passive badge |

## Adding a page

Add the section to `Section` and `SECTION_TITLES` (`src/navigation.ts`), a
link in `Sidebar.svelte`, a card in `Overview.svelte`, a line in `PLACES`
(`src/search.ts`), a branch in `App.svelte`, and give the page a
`.page` column with a `.page-header` whose `<h1>` names it. Use the
vocabulary above before writing styles, and add tests that mount the page
with the IPC mocks.
