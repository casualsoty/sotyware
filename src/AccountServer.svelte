<script lang="ts">
  import { onMount } from "svelte";
  import * as acc from "./account";
  import type { AccountStatus, ServerInfo } from "./account";
  import { describeError } from "./cloudMessages";

  // Which account server this computer uses (ADR-080): sotyware's own
  // service, or the user's, on a NAS at home. Its administrator updates it
  // from here.
  let { status, onChanged }: { status: AccountStatus; onChanged: () => Promise<void> } = $props();

  let info = $state<ServerInfo | null>(null);
  let editing = $state(false);
  let address = $state("");
  let fingerprint = $state("");
  let busy = $state<"connect" | "update" | null>(null);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  async function run(what: "connect" | "update", f: () => Promise<void>): Promise<void> {
    if (busy !== null) {
      return;
    }
    busy = what;
    error = null;
    notice = null;
    try {
      await f();
    } catch (e) {
      error = describeError(e);
    } finally {
      busy = null;
    }
  }

  /** The server's version; unreachable (away from home) is no error here:
   * the sync status says it. */
  async function loadInfo(): Promise<void> {
    if (!status.signedIn || !status.ownServer) {
      info = null;
      return;
    }
    try {
      info = await acc.serverInfo();
    } catch {
      info = null;
    }
  }

  const doConnect = (): Promise<void> =>
    run("connect", async () => {
      await acc.useServer(address, fingerprint);
      editing = false;
      address = "";
      fingerprint = "";
      notice = "This computer now uses your server.";
      await onChanged();
      await loadInfo();
    });

  const doUseDefault = (): Promise<void> =>
    run("connect", async () => {
      await acc.useServer(null, null);
      notice = "This computer uses sotyware's service again.";
      await onChanged();
      await loadInfo();
    });

  const doUpdate = (): Promise<void> =>
    run("update", async () => {
      const version = await acc.updateServer();
      notice = `The server now runs version ${version}.`;
      await loadInfo();
    });

  onMount(() => {
    void loadInfo();
  });
</script>

<div class="card server" data-account-server={status.ownServer ? "own" : "default"}>
  <h2>Server</h2>
  {#if status.ownServer}
    <p>
      This computer uses your own server{#if status.service}: <strong>{status.service}</strong>{/if}. It answers only
      where this address can be reached, normally on your home network. Elsewhere everything keeps working on this
      computer and syncs once you are back.
    </p>
    {#if info}
      <p>
        Version {info.version}.
        {#if info.canUpdate && info.available === null && info.checkError === null}It is up to date.{/if}
      </p>
      {#if info.checkError}<p class="callout warning">Could not look for a newer version: {info.checkError}</p>{/if}
      {#if info.canUpdate && info.available !== null}
        <p>
          Version {info.available} is available. The server restarts and may not answer for a minute. It backs up its data
          first and goes back to {info.version} if the new version does not start.
        </p>
        <button type="button" class="primary" disabled={busy !== null} onclick={() => void doUpdate()}
          >{busy === "update" ? "Updating the server…" : "Update server"}</button
        >
      {/if}
    {/if}
  {:else}
    <p>
      This computer uses {status.service === null ? "no server" : "sotyware's service"}. You can run the server yourself
      instead, for example on a NAS at home.
    </p>
  {/if}

  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}

  {#if editing}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void doConnect();
      }}
    >
      <fieldset disabled={busy !== null}>
        <label for="as-address">Address of your server</label>
        <input id="as-address" type="text" bind:value={address} required autocomplete="off" spellcheck="false" placeholder="192.168.1.20" />
        <label for="as-fingerprint">Fingerprint</label>
        <input id="as-fingerprint" type="text" bind:value={fingerprint} autocomplete="off" spellcheck="false" aria-describedby="as-hint" />
        <p class="hint" id="as-hint">
          Copy it from the server's log on the NAS. It makes sure this computer talks to your server and no other. Leave
          it empty only for a server with a public certificate.
        </p>
        <button type="submit" class="primary">{busy === "connect" ? "Connecting…" : "Connect"}</button>
        <button type="button" onclick={() => (editing = false)}>Cancel</button>
      </fieldset>
    </form>
  {:else}
    <button type="button" disabled={busy !== null} onclick={() => (editing = true)}
      >{status.ownServer ? "Change server…" : "Use my own server…"}</button
    >
    {#if status.ownServer}
      <button type="button" disabled={busy !== null} onclick={() => void doUseDefault()}>Use sotyware's service</button>
    {/if}
  {/if}
</div>

<style>
  .server {
    margin-top: var(--space-6);
  }

  label {
    display: block;
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    margin-top: var(--space-3);
    margin-bottom: var(--space-1);
  }

  input {
    display: block;
    width: 100%;
    max-width: 40rem;
  }

  button {
    margin-top: var(--space-3);
  }

  .hint {
    font-size: var(--text-xs);
    color: var(--text-muted);
  }
</style>
