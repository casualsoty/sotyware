<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount } from "svelte";
  import { listBackups, type Health, type JobStatus } from "./backup";
  import type { AccountInfo } from "./cloud";
  import CalendarCard from "./CalendarCard.svelte";
  import { CHECK_LABELS, checkTone } from "./cloudMessages";
  import type { AutomationStatus } from "./automation";
  import { indicatorOf } from "./automationModel.svelte";
  import type { CoinsStatus } from "./coins";
  import type { FeatureInfo } from "./features";
  import { stateLabel, type SyncOverview } from "./folderSync";
  import { formatCount } from "./format";
  import Icon, { type IconName } from "./Icon.svelte";
  import type { Section, Target } from "./navigation";
  import type { OverlayModel } from "./overlayModel.svelte";
  import type { UpdatesModel } from "./updatesModel.svelte";

  // The dashboard's first page: how sotyware runs (tray or dashboard-only),
  // today's calendar (ADR-064), one card for every other feature
  // (alphabetically, "Off" when it is switched off), then the sotyware
  // account and updates, each leading to its page.
  // It reads only; every action is on those pages, except showing or hiding
  // the overlay and the calendar's own (linking, editing events).

  type OperatingMode = "tray" | "dashboard-only";

  interface Props {
    mode: OperatingMode | null;
    modeError: string | null;
    accounts: AccountInfo[] | null;
    accountsError: string | null;
    updates: UpdatesModel;
    overlay: OverlayModel;
    /** The built-in features, once read; only their "Off" badges need them. */
    features: FeatureInfo[] | null;
    automation: AutomationStatus | null;
    folderSyncs: SyncOverview | null;
    coins: CoinsStatus | null;
    /** The sotyware account's sync state, when there is one to tell. */
    syncStatus: { tone: "success" | "warning"; text: string } | null;
    onopen: (target: Target) => void;
    onnavigate: (section: Section) => void;
    onopenaccount: (id: string) => void;
    onaddaccount: () => void;
    onopenupdates: () => void;
    onopenoverlay: () => void;
  }

  let {
    mode,
    modeError,
    accounts,
    accountsError,
    updates,
    overlay,
    features,
    automation,
    folderSyncs,
    coins,
    syncStatus,
    onopen,
    onnavigate,
    onopenaccount,
    onaddaccount,
    onopenupdates,
    onopenoverlay,
  }: Props = $props();

  const mac = typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent);
  const trayName = mac ? "menu bar" : "system tray";

  let error = $state<string | null>(null);
  let jobs = $state<JobStatus[] | null>(null);
  let backupsError = $state(false);

  const GOOD: readonly Health[] = ["healthy"];
  const attention = $derived(jobs === null ? 0 : jobs.filter((j) => !GOOD.includes(j.health) && j.health !== "never-run").length);
  const connected = $derived(accounts === null ? 0 : accounts.filter((a) => a.lastCheck?.status === "connected").length);
  const updateStatus = $derived(updates.status);
  const overlayStatus = $derived(overlay.status);
  const overlayKeys = $derived(overlayStatus?.hotkeys.find((h) => h.action === "toggle-visible" && h.registered)?.keys ?? null);

  const activity = $derived(indicatorOf(automation));
  const ACTIVITY = { recording: "Recording", running: "Running", paused: "Paused" } as const;
  const syncs = $derived(folderSyncs?.syncs ?? []);

  /** "Off" or "Failed" for a feature that does not run, else null. */
  function stopped(id: string): "Off" | "Failed" | null {
    const state = features?.find((f) => f.id === id)?.state;
    return state === "disabled" ? "Off" : state === "failed" ? "Failed" : null;
  }

  function accountName(id: string, bucket: string): string {
    return accounts?.find((a) => a.id === id)?.label ?? bucket;
  }

  async function showOverlay(visible: boolean): Promise<void> {
    error = null;
    try {
      await overlay.setVisible(visible);
    } catch (e) {
      error = `Could not ${visible ? "show" : "hide"} the notes overlay: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  // Hiding only affects the window; the Rust process and tray icon keep running.
  async function hideDashboard(): Promise<void> {
    error = null;
    try {
      await getCurrentWindow().hide();
    } catch (e) {
      error = `Could not hide the dashboard: ${String(e)}`;
    }
  }

  async function loadBackups(): Promise<void> {
    try {
      jobs = (await listBackups()).jobs;
    } catch {
      // The Backups page shows the reason; this summary only says it is unknown.
      backupsError = true;
    }
  }

  onMount(() => {
    void loadBackups();
  });
</script>

{#snippet head(id: string, title: string, icon: IconName, feature: string | null)}
  {@const off = feature === null ? null : stopped(feature)}
  <div class="card-head">
    <span class="card-icon" aria-hidden="true"><Icon name={icon} size={18} /></span>
    <h2 id="overview-{id}">{title}</h2>
    {#if off !== null}<p class="badge state" class:danger={off === "Failed"}>{off}</p>{/if}
  </div>
{/snippet}

{#snippet foot(label: string, go: () => void)}
  <div class="card-foot">
    <button type="button" class="ghost" onclick={go}>{label}<Icon name="chevron-right" size={14} /></button>
  </div>
{/snippet}

<div class="page">
  <header class="page-header">
    <div class="titles">
      <h1>Overview</h1>
      {#if mode === "tray"}
        <p class="lede">Welcome. sotyware keeps running in the background — reopen it any time from the {trayName}.</p>
      {:else if mode === "dashboard-only"}
        <p class="lede">Welcome.</p>
      {/if}
    </div>
    {#if mode === "tray"}
      <button type="button" onclick={hideDashboard}>Hide dashboard</button>
    {/if}
  </header>

  {#if mode === "dashboard-only"}
    <p class="callout warning" role="status">
      No compatible system tray is available, so sotyware cannot run in the background and the dashboard cannot be
      hidden. Keep this window open while you use sotyware. Closing it quits sotyware.
    </p>
  {/if}
  {#if modeError}
    <p class="error" role="alert">{modeError}</p>
  {/if}
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}

  <div class="cards">
    <!-- The calendar is a band across the top (a day, not a summary; it
         hides itself while its feature is off, and a card says so then);
         below it the features' cards alphabetically by title, the sotyware
         account and sotyware's own (version and updates) last. -->
    <CalendarCard />

    <section class="card summary" aria-labelledby="overview-autoclicker">
      {@render head("autoclicker", "Autoclicker", "pointer", "autoclicker")}
      {#if activity !== null}
        <p class="figure">{ACTIVITY[activity]}</p>
      {:else}
        <p class="muted small-text">Clicks for you, and records and replays your mouse and keyboard.</p>
      {/if}
      {@render foot("Open Autoclicker", () => onnavigate("autoclicker"))}
    </section>

    <section class="card summary" aria-labelledby="overview-backpack">
      {@render head("backpack", "Backpack", "backpack", null)}
      {#if coins !== null}
        <p class="figure">{formatCount(coins.balance)} Coins</p>
      {/if}
      <p class="muted small-text">
        {stopped("gold-coins") === null ? "Holds the Coins you collect on the dashboard." : "Holds your Coins. No new ones appear while Coins is off in Settings."}
      </p>
      {@render foot("Open Backpack", () => onnavigate("backpack"))}
    </section>

    <section class="card summary" aria-labelledby="overview-backups">
      {@render head("backups", "Backups", "backup", null)}
      {#if backupsError}
        <p class="muted small-text">The backup jobs could not be loaded. Open Backups for details.</p>
      {:else if jobs === null}
        <p class="muted small-text">Loading…</p>
      {:else if jobs.length === 0}
        <p class="muted small-text">No backup jobs yet. A job keeps a verified copy of a bucket in a second, independent place.</p>
      {:else}
        <p class="figure">
          {jobs.length} job{jobs.length === 1 ? "" : "s"}
          {#if attention > 0}
            <span class="badge warning">{attention} need{attention === 1 ? "s" : ""} attention</span>
          {:else}
            <span class="badge success">All verified or not run yet</span>
          {/if}
        </p>
      {/if}
      {@render foot("Open Backups", () => onnavigate("backups"))}
    </section>

    {#if stopped("calendar") !== null}
      <section class="card summary" aria-labelledby="overview-calendar">
        {@render head("calendar", "Calendar", "calendar", "calendar")}
        <p class="muted small-text">Shows a day of your Google Calendar here once it is turned on.</p>
        {@render foot("Open Features", () => onopen({ section: "settings", settingsTab: "features", anchor: "feature-calendar" }))}
      </section>
    {/if}

    <section class="card summary" aria-labelledby="overview-storage">
      {@render head("storage", "Cloud Storage", "cloud", null)}
      {#if accountsError !== null}
        <p class="muted small-text">The storage accounts could not be loaded. Open Cloud Storage for details.</p>
      {:else if accounts === null}
        <p class="muted small-text">Loading…</p>
      {:else if accounts.length === 0}
        <p class="muted small-text">No storage accounts yet. Connect a bucket at Backblaze B2, Hetzner, a NAS on your network or another S3-compatible service.</p>
        <div class="card-foot">
          <button type="button" class="primary" onclick={onaddaccount}>Connect a bucket</button>
        </div>
      {:else}
        <p class="figure">
          {accounts.length} account{accounts.length === 1 ? "" : "s"}
          <span class="muted">· {connected} connected</span>
        </p>
        <ul class="rows">
          {#each accounts.slice(0, 5) as a (a.id)}
            {@const tone = a.configError !== null ? "danger" : checkTone(a.lastCheck?.status ?? null)}
            <li>
              <span class="dot {tone}" aria-hidden="true"></span>
              <button type="button" class="link row-link" onclick={() => onopenaccount(a.id)}>{a.label}</button>
              <span class="muted row-meta">{a.lastCheck ? CHECK_LABELS[a.lastCheck.status] : "Not checked yet"}</span>
            </li>
          {/each}
        </ul>
        {@render foot("Manage accounts", () => onnavigate("cloud-storage"))}
      {/if}
    </section>

    <section class="card summary" aria-labelledby="overview-folder-sync">
      {@render head("folder-sync", "Folder Sync", "sync", "folder-sync")}
      {#if syncs.length === 0}
        <p class="muted small-text">Keeps a folder on this computer in step with a bucket. No folder is synced yet.</p>
      {:else}
        <ul class="rows">
          {#each syncs.slice(0, 5) as s (s.id)}
            {@const state = stateLabel(s)}
            <li>
              <span class="dot {state.tone}" aria-hidden="true"></span>
              <button type="button" class="link row-link" onclick={() => onopen({ section: "cloud-storage", account: s.account, bucketTab: "sync" })}
                >{accountName(s.account, s.bucket)}</button
              >
              <p class="muted row-meta">{state.label}</p>
            </li>
          {/each}
        </ul>
      {/if}
      {@render foot(syncs.length === 0 ? "Set up" : "Open Folder Sync", () => onopen({ section: "cloud-storage", bucketTab: "sync" }))}
    </section>

    <section class="card summary" aria-labelledby="overview-network">
      {@render head("network", "Network", "network", "network")}
      <p class="muted small-text">Speed, addresses, connections and data used on this computer.</p>
      {@render foot("Open Network", () => onnavigate("network"))}
    </section>

    <section class="card summary" aria-labelledby="overview-notes">
      {@render head("notes", "Notes", "note", null)}
      {#if overlayStatus !== null && overlayStatus.noteCount > 0}
        <p class="figure">{formatCount(overlayStatus.noteCount)} note{overlayStatus.noteCount === 1 ? "" : "s"}</p>
      {/if}
      <p class="muted small-text">Notes and checklists, also shown in the notes overlay.</p>
      {@render foot("Open Notes", () => onnavigate("notes"))}
    </section>

    <section class="card summary" aria-labelledby="overview-overlay">
      {@render head("overlay", "Notes Overlay", "game", "notes-overlay")}
      {#if overlayStatus === null}
        <p class="muted small-text">Loading…</p>
      {:else if !overlayStatus.running}
        <p class="muted small-text">Notes and checklists in a small window above your game. Off until you turn it on.</p>
      {:else}
        <p class="figure">
          {overlayStatus.visible ? "Shown" : "Hidden"}
          <span class="muted">· {overlayStatus.noteCount} note{overlayStatus.noteCount === 1 ? "" : "s"}</span>
          {#if overlayStatus.mode === "passive"}<span class="badge">Passive</span>{/if}
        </p>
        {#if overlayKeys !== null}<p class="muted small-text">{overlayKeys} shows and hides it.</p>{/if}
      {/if}
      <div class="card-foot foot-row">
        {#if overlayStatus?.running}
          <button type="button" class="small" onclick={() => void showOverlay(!overlayStatus.visible)}
            >{overlayStatus.visible ? "Hide overlay" : "Show overlay"}</button
          >
        {/if}
        <button type="button" class="ghost" onclick={onopenoverlay}
          >{overlayStatus?.running ? "Settings" : "Set up"}<Icon name="chevron-right" size={14} /></button
        >
      </div>
    </section>

    <section class="card summary" aria-labelledby="overview-performance">
      {@render head("performance", "Performance", "performance", null)}
      <p class="muted small-text">The processor time and memory sotyware itself uses, also while it is hidden.</p>
      {@render foot("Open Performance", () => onnavigate("performance"))}
    </section>

    <section class="card summary" aria-labelledby="overview-volume-mixer">
      {@render head("volume-mixer", "Volume Mixer", "volume", "volume-mixer")}
      <p class="muted small-text">Your computer's volume and each program's, in one place.</p>
      {@render foot("Open Volume Mixer", () => onnavigate("volume-mixer"))}
    </section>

    <section class="card summary" aria-labelledby="overview-account">
      {@render head("account", "Account", "account", null)}
      <p class="muted small-text">
        {syncStatus?.text ?? "Optional: keeps your settings, notes and storage accounts in step between computers, encrypted."}
      </p>
      {@render foot("Open Account", () => onnavigate("account"))}
    </section>

    <section class="card summary" aria-labelledby="overview-updates">
      {@render head("updates", "sotyware", "refresh", null)}
      {#if updateStatus === null}
        <p class="muted small-text">Loading…</p>
      {:else}
        <p class="figure">Version {updateStatus.current}</p>
        <p class="muted small-text">
          {#if !updateStatus.configured}
            Updates are not set up in this build.
          {:else if updateStatus.installed !== null}
            Version {updateStatus.installed} is installed; restart to use it.
          {:else if updateStatus.available}
            Version {updateStatus.available.version} is available.
          {:else if updateStatus.error}
            The last update check failed.
          {:else if updateStatus.lastCheckMs !== null}
            Up to date.
          {:else}
            Not checked for updates yet.
          {/if}
        </p>
      {/if}
      {@render foot("About and updates", onopenupdates)}
    </section>
  </div>
</div>

<style>
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15.5rem, 1fr));
    gap: var(--space-4);
    margin-top: var(--space-2);
  }

  .summary {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4);
    min-height: 9.5rem;
  }

  .card-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-1);
  }

  .card-head h2 {
    font-size: var(--text-md);
  }

  .state {
    margin: 0 0 0 auto;
  }

  .card-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    color: var(--accent-text);
    background: var(--accent-soft);
    border-radius: var(--radius-md);
  }

  .figure {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-medium);
  }

  .figure .muted {
    font-weight: var(--weight-regular);
  }

  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .rows li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    font-size: var(--text-sm);
  }

  .row-link {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }

  .row-meta {
    margin: 0 0 0 auto;
    white-space: nowrap;
    font-size: var(--text-xs);
  }

  .card-foot {
    margin-top: auto;
    padding-top: var(--space-2);
  }

  .card-foot .ghost {
    margin-left: calc(-1 * var(--space-3));
    color: var(--text-muted);
  }

  .foot-row {
    display: flex;
    align-items: center;
    gap: var(--space-4);
  }

  .foot-row .small + .ghost {
    margin-left: 0;
  }
</style>
