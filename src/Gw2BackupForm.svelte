<script lang="ts">
  import { onMount } from "svelte";
  import { findGw2Folders, saveGw2BackupJob, type Gw2Folders, type Gw2JobInput, type JobConfig } from "./backup";
  import type { AccountInfo } from "./cloud";
  import CloudFolderPicker from "./CloudFolderPicker.svelte";
  import { describeOperationError } from "./cloudMessages";

  // The Guild Wars 2 backup's form (ADR-065): the game's add-ons and their
  // settings, kept in a bucket like any backup. Rust finds the game's
  // folders and opens the dialog for another game folder; the page only
  // shows the paths.

  interface Props {
    /** The job edited, or `null` for a new one. */
    job: JobConfig | null;
    accounts: AccountInfo[];
    onsaved: (job: JobConfig) => void;
    oncancel: () => void;
  }

  let { job, accounts, onsaved, oncancel }: Props = $props();

  function initial(): Gw2JobInput {
    const p = job?.folders?.preset;
    return {
      id: job?.id ?? null,
      name: job?.name ?? "Guild Wars 2",
      // A new backup asks: no bucket is chosen for the user.
      destinationAccount: job?.destination.account ?? "",
      destinationPrefix: job?.destination.prefix ?? "guild-wars-2/",
      keybinds: p?.keybinds ?? true,
      graphics: p?.graphics ?? true,
      screenshots: p?.screenshots ?? true,
      afterGameCloses: p?.afterGameCloses ?? true,
      retention: job ? { ...job.retention } : { keepLast: 10, keepDaily: 14, keepWeekly: 8 },
      suspiciousPercent: job?.suspiciousPercent ?? 30,
      chooseInstall: false,
    };
  }

  let form = $state<Gw2JobInput>(initial());
  let folders = $state<Gw2Folders | null>(null);
  let foldersError = $state<string | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let browsing = $state(false);

  const destination = $derived(accounts.find((a) => a.id === form.destinationAccount) ?? null);

  /** The folder as the backup keeps it: empty, or ending in "/". */
  function folderOf(text: string): string {
    const t = text.trim().replace(/^\/+/, "");
    return t === "" || t.endsWith("/") ? t : `${t}/`;
  }

  // The game folder the job keeps, else the one Rust found.
  const install = $derived(job?.folders?.roots.find((r) => r.name === "install")?.path ?? folders?.install ?? null);
  const afterCloseNote = $derived(folders?.afterCloseUnavailable ?? null);

  onMount(() => {
    void (async (): Promise<void> => {
      try {
        folders = await findGw2Folders();
      } catch (e) {
        foldersError = `Could not look for the game's folders: ${describeOperationError(e)}`;
      }
    })();
  });

  async function save(chooseInstall: boolean): Promise<void> {
    if (form.destinationAccount === "") {
      error = "Choose the bucket to store your Guild Wars 2 data in.";
      return;
    }
    saving = true;
    error = null;
    try {
      const saved = await saveGw2BackupJob({ ...form, destinationPrefix: folderOf(form.destinationPrefix), chooseInstall });
      if (saved !== null) {
        onsaved(saved);
      }
    } catch (e) {
      error = describeOperationError(e);
    } finally {
      saving = false;
    }
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    void save(install === null);
  }

  function foundText(f: Gw2Folders | null): string {
    if (job) {
      return "kept by this backup";
    }
    if (f?.installFound === "registry") {
      return "found in the Windows registry";
    }
    if (f?.installFound === "usual-place") {
      return "found in its usual place";
    }
    return "";
  }
</script>

<form class="gw2-form card" onsubmit={submit} aria-label={form.id ? "Edit Guild Wars 2 backup" : "New Guild Wars 2 backup"}>
  <h3>{form.id ? "Edit Guild Wars 2 backup" : "New Guild Wars 2 backup"}</h3>
  <p class="hint">
    Keeps your add-ons, the add-on loader and their settings in a bucket. The game itself, logs, caches, add-on update
    leftovers, arcdps combat logs and your saved login are never included.
  </p>
  {#if foldersError}
    <p class="error" role="alert">{foldersError}</p>
  {/if}
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  <fieldset disabled={saving}>
    <dl class="folders">
      <dt>Game folder</dt>
      <dd data-folder="install">
        {#if install}
          <span class="path">{install}</span> <span class="muted">{foundText(folders)}</span>
        {:else if folders}
          <span class="warning">Not found. Saving asks you to choose the folder with Gw2-64.exe.</span>
        {:else}
          <span class="muted">Looking…</span>
        {/if}
      </dd>
      <dt>Documents</dt>
      <dd data-folder="documents">
        {#if folders?.documents}
          <span class="path">{folders.documents.path}</span>{#if !folders.documents.exists}<span class="muted"> (not there yet)</span>{/if}
        {:else}
          <span class="muted">—</span>
        {/if}
      </dd>
      <dt>Game settings</dt>
      <dd data-folder="appdata">
        {#if folders?.appdata}
          <span class="path">{folders.appdata.path}</span>{#if !folders.appdata.exists}<span class="muted"> (not there yet)</span>{/if}
        {:else}
          <span class="muted">—</span>
        {/if}
      </dd>
    </dl>

    <label for="gw2-name">Name</label>
    <input id="gw2-name" type="text" bind:value={form.name} required />

    <fieldset class="checks">
      <legend>Also keep</legend>
      <label class="check"><input type="checkbox" bind:checked={form.keybinds} /> Keybind profiles (InputBinds)</label>
      <label class="check"><input type="checkbox" bind:checked={form.graphics} /> Graphics settings</label>
      <label class="check"><input type="checkbox" bind:checked={form.screenshots} /> Screenshots</label>
    </fieldset>

    <label class="check after">
      <input type="checkbox" bind:checked={form.afterGameCloses} disabled={afterCloseNote !== null} />
      Back up 30 seconds after the game closes
    </label>
    {#if afterCloseNote}
      <p class="hint">{afterCloseNote}</p>
    {:else}
      <p class="hint">While scheduled backups are on in Settings › Features. You can always click “Back up now”.</p>
    {/if}

    <label for="gw2-dest">Bucket to store your Guild Wars 2 data in</label>
    <select id="gw2-dest" required value={form.destinationAccount} onchange={(e) => (form.destinationAccount = e.currentTarget.value)}>
      <option value="" disabled>Choose a bucket…</option>
      {#each accounts as a (a.id)}<option value={a.id}>{a.bucket} ({a.label})</option>{/each}
    </select>
    <label for="gw2-dest-prefix">Folder in that bucket</label>
    <div class="folder-row">
      <input id="gw2-dest-prefix" type="text" bind:value={form.destinationPrefix} spellcheck="false" placeholder="empty for the bucket's top" />
      <button type="button" disabled={destination === null} onclick={() => (browsing = true)}>Browse…</button>
    </div>
    <p class="hint" data-destination>
      {#if destination}
        Stored in <span class="path">{destination.bucket}/{folderOf(form.destinationPrefix)}</span>: the backup's snapshots and the
        files' content, next to nothing else of yours.
      {:else}
        Choose the bucket first. A storage account in Cloud Storage gives one bucket each.
      {/if}
    </p>

    <fieldset class="retention">
      <legend>Keep snapshots (0 everywhere keeps all)</legend>
      <label for="gw2-last">Last</label>
      <input id="gw2-last" type="number" min="0" max="10000" bind:value={form.retention.keepLast} />
      <label for="gw2-daily">Daily</label>
      <input id="gw2-daily" type="number" min="0" max="10000" bind:value={form.retention.keepDaily} />
      <label for="gw2-weekly">Weekly</label>
      <input id="gw2-weekly" type="number" min="0" max="10000" bind:value={form.retention.keepWeekly} />
    </fieldset>
    <label for="gw2-threshold">Warn and keep older snapshots when more than this share of files changed or disappeared (%)</label>
    <input id="gw2-threshold" type="number" min="1" max="100" bind:value={form.suspiciousPercent} />

    <div class="actions">
      <button type="submit" class="primary" disabled={folders === null && foldersError === null}
        >{saving ? "Saving…" : install === null ? "Choose the game folder and save…" : "Save"}</button
      >
      {#if install !== null}
        <button type="button" onclick={() => void save(true)}>Save with another game folder…</button>
      {/if}
      <button type="button" onclick={oncancel}>Cancel</button>
    </div>
  </fieldset>
</form>

{#if browsing && destination}
  <CloudFolderPicker
    account={destination}
    bucket={destination.bucket ?? ""}
    title="Store the Guild Wars 2 backup in…"
    confirm="Use this folder"
    start=""
    startCrumbs={[]}
    moving={[]}
    onchoose={(prefix) => {
      form.destinationPrefix = prefix;
      browsing = false;
    }}
    onclose={() => (browsing = false)}
  />
{/if}

<style>
  .gw2-form {
    margin: var(--space-4) 0;
  }

  .gw2-form h3 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-lg);
  }

  .hint {
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .folders {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: var(--space-1) var(--space-4);
    font-size: var(--text-sm);
  }

  .folders dt {
    color: var(--text-muted);
  }

  .folders dd {
    margin: 0;
  }

  .path {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    word-break: break-all;
  }

  .muted {
    color: var(--text-muted);
  }

  .warning {
    color: var(--warning);
  }

  .gw2-form > fieldset > label:not(.check) {
    display: block;
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    margin-top: var(--space-3);
    margin-bottom: var(--space-1);
  }

  .folder-row {
    display: flex;
    gap: var(--space-2);
  }

  .folder-row input {
    flex: 1;
  }

  .gw2-form input[type="text"],
  .gw2-form input[type="number"],
  .gw2-form select {
    display: block;
    width: 100%;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    margin-top: var(--space-1);
  }

  .check.after {
    margin-top: var(--space-3);
  }

  .checks legend,
  .retention legend {
    margin-top: var(--space-3);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
  }

  .retention {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0 var(--space-3);
  }

  .retention label {
    font-size: var(--text-sm);
    margin-top: var(--space-2);
  }

  .actions {
    margin-top: var(--space-4);
  }
</style>
