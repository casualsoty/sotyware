<script lang="ts">
  import type { Indicator } from "./automationModel.svelte";
  import type { AccountInfo } from "./cloud";
  import { formatCount } from "./format";
  import Coin from "./Coin.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Logo from "./Logo.svelte";
  import { checkTone } from "./cloudMessages";
  import type { Section } from "./navigation";

  // The shell's left column: sotyware's name, the sections, the storage
  // accounts (each opens its bucket), and the sotyware account and Settings
  // at the bottom. Navigation only: every action is the page's.

  interface Props {
    section: Section;
    /** The account whose bucket is open, if any. */
    browsing: string | null;
    accounts: AccountInfo[] | null;
    /** Why the list could not be loaded (the Cloud Storage page says more). */
    accountsError?: string | null;
    onnavigate: (section: Section) => void;
    onopenaccount: (id: string) => void;
    onaddaccount: () => void;
    /** Narrow windows: the sidebar is an overlay that closes after a choice. */
    onclose?: () => void;
    /** False when the page's own title bar shows the name (Windows). */
    showBrand?: boolean;
    /** The sotyware account's sync state, when there is one to tell. */
    syncStatus?: { tone: "success" | "warning"; text: string } | null;
    /** Every folder sync together (ADR-043), when there is one. */
    folderSync?: { tone: "success" | "warning" | "danger" | "info"; text: string } | null;
    /** Synced accounts: the state of each one's folder sync. */
    syncedAccounts?: Record<string, { tone: string; label: string }>;
    /** What the autoclicker is doing, when it runs something (ADR-050). */
    automation?: Indicator;
    /** The Coins collected (ADR-063), once read; `linked` when it is the
     * sotyware account's. */
    coins?: { balance: number; linked: boolean } | null;
  }

  let {
    section,
    browsing,
    accounts,
    accountsError = null,
    onnavigate,
    onopenaccount,
    onaddaccount,
    onclose,
    showBrand = true,
    syncStatus = null,
    folderSync = null,
    syncedAccounts = {},
    automation = null,
    coins = null,
  }: Props = $props();

  /** Where the Coins are kept, for the Backpack's label. */
  const where = $derived(coins?.linked ? "kept with your sotyware account" : "kept on this computer");

  const AUTOMATION_LABELS = { recording: "recording", running: "running", paused: "paused" } as const;

  // The Overview first, then the other sections alphabetically; the keys
  // follow the order (`shellShortcut` in navigation.ts).
  const MAIN: { id: Section; title: string; icon: IconName; key: string }[] = [
    { id: "overview", title: "Overview", icon: "overview", key: "1" },
    { id: "autoclicker", title: "Autoclicker", icon: "pointer", key: "2" },
    { id: "backups", title: "Backups", icon: "backup", key: "3" },
    { id: "cloud-storage", title: "Cloud Storage", icon: "cloud", key: "4" },
    { id: "network", title: "Network", icon: "network", key: "5" },
    { id: "notes", title: "Notes", icon: "note", key: "6" },
    { id: "volume-mixer", title: "Volume Mixer", icon: "volume", key: "7" },
  ];

  const mac = typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent);
  const mod = mac ? "⌘" : "Ctrl+";

  function go(event: MouseEvent, next: Section): void {
    event.preventDefault();
    onnavigate(next);
    onclose?.();
  }

  function openAccount(event: MouseEvent, id: string): void {
    event.preventDefault();
    onopenaccount(id);
    onclose?.();
  }
</script>

<div class="sidebar-inner">
  {#if showBrand}
    <!-- The name and mark lead to the Overview, as in most apps. -->
    <a href="#overview" class="brand" aria-label="sotyware, Overview" title="Overview ({mod}1)" data-sidebar-home onclick={(e) => go(e, "overview")}>
      <Logo size={22} />
      <span class="name">sotyware</span><span class="visually-hidden">, Overview</span>
    </a>
  {/if}

  <!-- Links, not buttons: they switch sections and keep each page's
       buttons those of the section shown. -->
  <nav aria-label="Sections" class="nav">
    {#each MAIN as s (s.id)}
      <a
        href="#{s.id}"
        class="nav-item"
        aria-current={section === s.id && (s.id !== "cloud-storage" || browsing === null) ? "page" : undefined}
        title="{s.title} ({mod}{s.key})"
        onclick={(e) => go(e, s.id)}><Icon name={s.icon} /><span class="grow">{s.title}</span>{#if s.id === "autoclicker" && automation !== null}<span
            class="automation {automation}"
            data-sidebar-automation={automation}
            aria-hidden="true"
          ></span><span class="visually-hidden">, {AUTOMATION_LABELS[automation]}</span>{/if}</a
      >
    {/each}
  </nav>

  <div class="group">
    <div class="group-head">
      <span id="sidebar-accounts-heading">Storage accounts</span>
    </div>
    {#if accountsError !== null && (accounts === null || accounts.length === 0)}
      <p class="none">Could not load the accounts.</p>
    {:else if accounts === null}
      <p class="none">Loading…</p>
    {:else if accounts.length === 0}
      <p class="none">No accounts yet.</p>
    {:else}
      <nav aria-labelledby="sidebar-accounts-heading" class="accounts">
        {#each accounts as a (a.id)}
          {@const tone = a.configError !== null ? "danger" : checkTone(a.lastCheck?.status ?? null)}
          <a
            href="#cloud-storage/{a.id}"
            class="nav-item account"
            data-sidebar-account={a.id}
            aria-current={section === "cloud-storage" && browsing === a.id ? "page" : undefined}
            title={a.bucket === null ? a.label : `${a.label}: ${a.bucket}`}
            onclick={(e) => openAccount(e, a.id)}
            ><span class="dot {tone}" aria-hidden="true"></span><span class="label">{a.label}</span><span
              class="visually-hidden">, {a.providerName ?? a.provider}</span
            >{#if syncedAccounts[a.id]}{@const sync = syncedAccounts[a.id]}<span
                class="synced {sync?.tone}"
                title="Folder sync: {sync?.label}"
                aria-hidden="true"
                data-sidebar-sync={a.id}><Icon name="sync" size={12} /></span
              ><span class="visually-hidden">, folder sync: {sync?.label}</span>{/if}</a
          >
        {/each}
      </nav>
    {/if}
    {#if folderSync}
      <p class="folder-sync {folderSync.tone}" data-sidebar-folder-sync>
        <span class="fs-icon" aria-hidden="true"><Icon name="sync" size={13} /></span>{folderSync.text}
      </p>
    {/if}
    <button
      type="button"
      class="ghost add"
      onclick={() => {
        onaddaccount();
        onclose?.();
      }}><Icon name="plus" size={14} />Add storage account</button>
  </div>

  <div class="bottom">
    <!-- The Backpack (ADR-074) with the Coins collected (ADR-063) beside
         its name: the Coins are its first item. -->
    <a
      href="#backpack"
      class="nav-item"
      data-sidebar-backpack
      aria-current={section === "backpack" ? "page" : undefined}
      aria-label={coins ? `Backpack, ${formatCount(coins.balance)} Coins, ${where}` : "Backpack"}
      title={coins ? `Backpack: ${formatCount(coins.balance)} Coins, ${where}` : "Backpack"}
      onclick={(e) => go(e, "backpack")}
      ><Icon name="backpack" /><span class="grow">Backpack</span>{#if coins}<span class="coins" data-sidebar-coins={coins.balance}
          ><span class="coins-icon"><Coin size={16} /></span><span class="coins-amount">{formatCount(coins.balance)}</span></span
        >{/if}</a
    >
    <a
      href="#account"
      class="nav-item"
      aria-current={section === "account" ? "page" : undefined}
      title={syncStatus?.text}
      onclick={(e) => go(e, "account")}
      ><Icon name="account" /><span class="grow">Account</span>{#if syncStatus}<span
          class="dot {syncStatus.tone}"
          data-sync={syncStatus.tone}
          aria-hidden="true"
        ></span><span class="visually-hidden">, {syncStatus.text}</span>{/if}</a
    >
    <a
      href="#settings"
      class="nav-item"
      aria-current={section === "settings" ? "page" : undefined}
      title="Settings ({mod},)"
      onclick={(e) => go(e, "settings")}><Icon name="settings" />Settings</a
    >
  </div>
</div>

<style>
  .sidebar-inner {
    display: flex;
    flex-direction: column;
    height: 100%;
    padding: var(--space-3) var(--space-2) var(--space-3);
    gap: var(--space-1);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2) var(--space-4);
    color: inherit;
    text-decoration: none;
    border-radius: var(--radius-sm);
  }

  .brand:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .name {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    letter-spacing: -0.01em;
  }

  .nav,
  .accounts {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .nav-item {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 32px;
    padding: 0 var(--space-2);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--text-muted);
    text-decoration: none;
    border-radius: var(--radius-md);
    transition:
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }

  .nav-item:hover {
    color: var(--text);
    background: var(--surface-3);
  }

  .nav-item[aria-current="page"] {
    color: var(--text);
    background: var(--surface-3);
  }

  .group {
    margin-top: var(--space-5);
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-height: 0;
    flex: 1;
    overflow: auto;
  }

  .group-head {
    padding: 0 var(--space-2) var(--space-1);
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    color: var(--text-subtle);
  }

  .account {
    gap: var(--space-2);
    padding-left: var(--space-3);
  }

  .account .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-regular);
  }

  /* A synced account: the folder sync's state as the glyph's colour. */
  .synced {
    display: inline-flex;
    flex: none;
    margin-left: auto;
    color: var(--text-subtle);
  }

  .synced.success {
    color: var(--success);
  }

  .synced.info {
    color: var(--accent);
  }

  .synced.warning {
    color: var(--warning);
  }

  .synced.danger {
    color: var(--danger);
  }

  /* Every folder sync together (ADR-043). A paragraph: WebKitGTK leaves a
     flex item span's text out of the accessibility tree. */
  .folder-sync {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-1) 0 0;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .fs-icon {
    display: inline-flex;
    color: var(--text-subtle);
  }

  .folder-sync.success .fs-icon {
    color: var(--success);
  }

  .folder-sync.info .fs-icon {
    color: var(--accent);
  }

  .folder-sync.warning .fs-icon {
    color: var(--warning);
  }

  .folder-sync.danger .fs-icon {
    color: var(--danger);
  }

  .none {
    margin: 0;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-sm);
    color: var(--text-subtle);
  }

  .add {
    justify-content: flex-start;
    gap: var(--space-2);
    margin-top: var(--space-1);
    padding: 0 var(--space-3);
    font-weight: var(--weight-regular);
    color: var(--text-muted);
  }

  .add:hover:not(:disabled) {
    background: var(--surface-3);
    color: var(--text);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  /* The autoclicker runs something: green, red while recording, amber
     when paused (the text says which too). */
  .automation {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    background: var(--success);
  }

  .automation.recording {
    background: var(--danger-solid);
  }

  .automation.paused {
    background: var(--warning);
  }

  /* The Coins beside the Backpack's name; the link's aria-label carries
     the words. */
  .coins {
    flex: none;
    white-space: nowrap;
  }

  .coins-icon {
    display: inline-block;
    vertical-align: -3px;
    margin-right: var(--space-1);
  }

  .coins-amount {
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
    color: var(--text);
  }

  .bottom {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding-top: var(--space-2);
    border-top: 1px solid var(--border);
  }
</style>
