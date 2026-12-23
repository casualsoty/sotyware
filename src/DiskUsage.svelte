<script lang="ts">
  import { onMount } from "svelte";
  import { readAppSize, type AppSize } from "./diskUsage";
  import { formatDecimalSize } from "./format";

  // Settings › About & updates: the space sotyware takes on the disk
  // (ADR-079), measured by Rust when this opens.

  let size = $state<AppSize | null>(null);
  let error = $state<string | null>(null);

  const total = $derived(size === null ? 0 : (size.program ?? 0) + size.data + size.locations + size.webview);

  onMount(async () => {
    try {
      size = await readAppSize();
    } catch (e) {
      error = `The disk space could not be measured: ${e instanceof Error ? e.message : String(e)}`;
    }
  });
</script>

<section aria-labelledby="disk-heading" class="disk" data-disk-usage>
  <h2 id="disk-heading">Disk space</h2>
  {#if error !== null}
    <p class="error" role="alert">{error}</p>
  {:else if size === null}
    <p class="muted" role="status">Measuring…</p>
  {:else}
    <p>sotyware takes <strong>{formatDecimalSize(total)}</strong> on this computer.</p>
    <dl class="meta-list">
      <dt>Program</dt>
      <dd>{size.program === null ? "unknown" : formatDecimalSize(size.program)}</dd>
      <dt>Your data</dt>
      <dd>{formatDecimalSize(size.data)} <span class="muted">settings, notes, macros and history</span></dd>
      {#if size.locations > 0}
        <dt>Location data</dt>
        <dd>{formatDecimalSize(size.locations)} <span class="muted">downloaded on the Network page, where you can delete it</span></dd>
      {/if}
      <dt>Cache</dt>
      <dd>{formatDecimalSize(size.webview)} <span class="muted">kept by the browser engine that draws this window</span></dd>
    </dl>
    <p class="muted small-text">Your synced folders and downloaded files are not counted.</p>
  {/if}
</section>

<style>
  .disk {
    margin-top: var(--space-8);
  }

  h2 {
    margin-bottom: var(--space-2);
  }

  dl {
    margin: var(--space-3) 0;
  }
</style>
