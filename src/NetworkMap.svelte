<script lang="ts">
  import { formatTime } from "./format";
  import Icon from "./Icon.svelte";
  import { formatMs, traceRoute, type NetworkStatus, type Route } from "./network";
  import { connectionKey, networkMap } from "./networkMap";
  import NetworkWorldMap from "./NetworkWorldMap.svelte";

  // The way from this computer to the internet, step by step (ADR-077).
  // Drawn from what the system knows; the steps after the router only a
  // trace finds, which Rust runs on the user's click.

  interface Props {
    status: NetworkStatus;
    /** Once the user asked for it. */
    publicIp: string | null;
  }

  let { status, publicIp }: Props = $props();

  let tracing = $state(false);
  let error = $state<string | null>(null);
  let traced = $state.raw<{ route: Route; key: string; at: Date } | null>(null);

  const key = $derived(connectionKey(status));
  const online = $derived(status.interfaces.some((i) => i.isDefault));
  /** A route traced over another connection is not this one's. */
  const current = $derived(traced !== null && traced.key === key ? traced : null);
  const nodes = $derived(networkMap(status, current?.route ?? null, publicIp));

  async function trace(): Promise<void> {
    tracing = true;
    error = null;
    const asked = key;
    try {
      traced = { route: await traceRoute(), key: asked, at: new Date() };
    } catch (e) {
      error = `The route could not be traced: ${String(e)}`;
    } finally {
      tracing = false;
    }
  }
</script>

<section class="card" aria-labelledby="network-map" data-network-map>
  <div class="head">
    <h2 id="network-map" class="section-title">Network map</h2>
    <button type="button" class="small" disabled={tracing || !online} onclick={() => void trace()}
      ><Icon name="target" size={14} />{tracing ? "Tracing…" : current === null ? "Trace the route" : "Trace again"}</button
    >
  </div>
  {#if error !== null}
    <p class="callout danger" role="alert">{error}</p>
  {/if}
  <ol aria-label="The way from this computer to the internet">
    {#each nodes as n, i (i)}
      <li class={n.state} class:cut={nodes[i + 1]?.state === "off"}>
        <span class="mark"><Icon name={n.icon} size={20} /></span>
        <strong>{n.title}</strong>
        {#if n.detail !== null}<span class="mono">{n.detail}</span>{/if}
        {#if n.note !== null}<span class="muted">{n.note}</span>{/if}
        {#if n.ms !== null}<span class="badge">{formatMs(n.ms)}</span>{/if}
      </li>
    {/each}
  </ol>
  <p class="muted small-text" role="status">
    {#if tracing}
      Asking each step on the way. This takes a few seconds.
    {:else if current !== null}
      Traced at {formatTime(current.at, { hour: "numeric", minute: "2-digit" })}. The times are to each step and back; some steps never answer, or answer slowly,
      without slowing your connection.
    {/if}
  </p>
  <p class="muted small-text">
    Tracing finds the steps after your router. It runs only when you click and sends small test messages (pings) towards Cloudflare (1.1.1.1), which
    sees your IP address, as do the steps on the way. The route is not saved.
  </p>
  <NetworkWorldMap route={current?.route ?? null} />
</section>

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--space-3);
  }

  ol {
    --mark: 2.75rem;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
    row-gap: var(--space-5);
    margin: var(--space-3) 0;
    padding: 0;
    list-style: none;
  }

  li {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    padding: 0 var(--space-1);
    text-align: center;
    font-size: var(--text-xs);
  }

  /* The line to the step before and to the one after, each up to the
     mark; at the end of a row it goes on at the start of the next. */
  li::before,
  li::after {
    content: "";
    position: absolute;
    top: calc(var(--mark) / 2 - 1px);
    width: calc(50% - var(--mark) / 2);
    border-top: 2px solid var(--accent);
  }

  li::before {
    left: 0;
  }

  li::after {
    right: 0;
  }

  li:first-child::before,
  li:last-child::after {
    display: none;
  }

  li.silent::before,
  li.silent::after {
    border-top: 2px dashed var(--border-strong);
  }

  li.off::before,
  li.cut::after {
    border-top: 2px dashed var(--danger);
  }

  .mark {
    display: grid;
    place-items: center;
    width: var(--mark);
    height: var(--mark);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .silent .mark {
    border-style: dashed;
    background: none;
    color: var(--text-muted);
  }

  .off .mark {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger);
  }

  strong {
    font-size: var(--text-sm);
  }

  strong,
  .mono {
    max-width: 100%;
    overflow-wrap: anywhere;
  }
</style>
