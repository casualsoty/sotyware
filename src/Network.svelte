<script lang="ts">
  import { onMount } from "svelte";
  import { formatCount, formatDecimalSize } from "./format";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import {
    bucketsFor,
    clearHistory,
    fillBuckets,
    findPublicAddresses,
    formatBits,
    ipv6Scope,
    netmask,
    RANGES,
    rateOf,
    readConnections,
    readHistory,
    readNetwork,
    readTraffic,
    sampleBetween,
    today,
    type Connections,
    type History,
    type NetworkInterface,
    type NetworkStatus,
    type PublicAddresses,
    type RangeId,
    type Rate,
    type Sample,
    type TrafficReading,
  } from "./network";
  import NetworkConnections from "./NetworkConnections.svelte";
  import NetworkLiveChart from "./NetworkLiveChart.svelte";
  import NetworkMap from "./NetworkMap.svelte";
  import NetworkSpeedTest from "./NetworkSpeedTest.svelte";
  import NetworkUsageChart from "./NetworkUsageChart.svelte";

  // The Network page (ADR-076): speed now, the map (ADR-077), addresses,
  // data used, speed tests, interfaces and connections, read by Rust
  // (src-tauri/src/network/). Everything stays on this computer. A speed is
  // the difference between two readings, so the page reads again while it
  // is open and visible, and only then; "Pause" stops that.

  interface Props {
    /** Opens Settings › Features. */
    onopenfeatures: () => void;
  }

  let { onopenfeatures }: Props = $props();

  const TRAFFIC_MS = 1000;
  const DETAILS_MS = 10_000;
  const HISTORY_MS = 60_000;
  /** The longest the live chart shows. */
  const KEEP_MS = 5 * 60_000;
  const ALL = "";

  let status = $state<NetworkStatus | null>(null);
  let loadError = $state<string | null>(null);
  let reading = $state.raw<TrafficReading | null>(null);
  let samples = $state.raw<Sample[]>([]);
  let connections = $state.raw<Connections | null>(null);
  let connectionsError = $state<string | null>(null);
  let history = $state.raw<History | null>(null);
  let historyError = $state<string | null>(null);
  let trafficError = $state<string | null>(null);

  let paused = $state(false);
  let scope = $state(ALL);
  let windowMs = $state(60_000);
  let range = $state<RangeId>("day");
  let showAll = $state(false);
  let clearing = $state(false);

  let addresses = $state<PublicAddresses | null>(null);
  let addressesError = $state<string | null>(null);
  let asking = $state(false);

  const interfaces = $derived(status?.interfaces ?? []);
  const counted = $derived(interfaces.filter((i) => i.counted));
  const primary = $derived(interfaces.find((i) => i.isDefault));
  /** The interface whose details are shown: the one chosen, else the one
   * the internet is reached through. */
  const chosen = $derived(interfaces.find((i) => i.id === scope));
  const detailed = $derived(chosen ?? primary);
  const ids = $derived(chosen === undefined ? counted.map((i) => i.id) : [chosen.id]);
  const now = $derived.by((): Rate | null => {
    const s = samples.at(-1);
    return s === undefined ? null : rateOf(s, ids);
  });
  const peak = $derived.by((): Rate => {
    const rates = samples.map((s) => rateOf(s, ids));
    return { rx: Math.max(0, ...rates.map((r) => r.rx)), tx: Math.max(0, ...rates.map((r) => r.tx)) };
  });
  const usedToday = $derived(history === null ? null : today(history.hours, new Date()));
  const buckets = $derived(history === null ? [] : fillBuckets(bucketsFor(range, new Date()), history.hours));
  const used = $derived(buckets.reduce((s, b) => ({ rx: s.rx + b.rx, tx: s.tx + b.tx }), { rx: 0, tx: 0 }));
  const active = $derived(connections?.unavailable === null ? connections.connections.filter((c) => c.remoteIp !== null) : null);
  /** How many programs the active connections belong to, as far as known. */
  const programs = $derived(new Set((active ?? []).flatMap((c) => c.program ?? [])).size);
  const listed = $derived(
    [...interfaces]
      .filter((i) => showAll || i.isDefault || i.counted)
      .sort((a, b) => Number(b.isDefault) - Number(a.isDefault) || Number(b.up) - Number(a.up) || Number(b.physical) - Number(a.physical)),
  );
  const hidden = $derived(interfaces.length - interfaces.filter((i) => i.isDefault || i.counted).length);

  async function loadStatus(): Promise<void> {
    try {
      status = await readNetwork();
      loadError = null;
    } catch (e) {
      loadError = `The network could not be read: ${String(e)}`;
    }
  }

  async function loadTraffic(): Promise<void> {
    try {
      const next = await readTraffic();
      if (reading !== null) {
        const s = sampleBetween(reading, next);
        if (s !== null) {
          samples = [...samples.filter((x) => x.atMs > next.atMs - KEEP_MS && x.atMs < next.atMs), s];
        }
      }
      reading = next;
      trafficError = null;
    } catch (e) {
      trafficError = `The speed could not be read: ${String(e)}`;
    }
  }

  async function loadConnections(): Promise<void> {
    try {
      connections = await readConnections();
      connectionsError = null;
    } catch (e) {
      connectionsError = `The connections could not be read: ${String(e)}`;
    }
  }

  async function loadHistory(): Promise<void> {
    const asked = range;
    try {
      const next = await readHistory(bucketsFor(asked, new Date())[0]!.startMs);
      // A slower answer for a period no longer chosen is not shown.
      if (asked === range) {
        history = next;
        historyError = next.storageError === null ? null : `The history is not kept: ${next.storageError}`;
      }
    } catch (e) {
      historyError = `The history could not be read: ${String(e)}`;
    }
  }

  async function loadDetails(): Promise<void> {
    await loadStatus();
    if (status?.enabled === true) {
      await loadConnections();
    }
  }

  async function askAddresses(): Promise<void> {
    asking = true;
    addressesError = null;
    try {
      addresses = await findPublicAddresses();
    } catch (e) {
      addressesError = `The public address could not be found: ${String(e)}`;
    } finally {
      asking = false;
    }
  }

  async function clear(): Promise<void> {
    clearing = false;
    try {
      await clearHistory();
    } catch (e) {
      historyError = `The history could not be deleted: ${String(e)}`;
      return;
    }
    await loadHistory();
  }

  /** Repeats `load`, each time after the last one ended, while the page is
   * visible and not paused. */
  function repeat(load: () => Promise<void>, every: number): () => void {
    let timer: ReturnType<typeof setTimeout>;
    let stopped = false;
    const next = (): void => {
      timer = setTimeout(async () => {
        if (!paused && document.visibilityState === "visible" && status?.enabled === true) {
          await load();
        }
        if (!stopped) {
          next();
        }
      }, every);
    };
    next();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }

  onMount(() => {
    void (async () => {
      await loadStatus();
      if (status?.enabled === true) {
        await Promise.all([loadTraffic(), loadHistory(), loadConnections()]);
      }
    })();
    const stops = [repeat(loadTraffic, TRAFFIC_MS), repeat(loadDetails, DETAILS_MS), repeat(loadHistory, HISTORY_MS)];
    return () => stops.forEach((stop) => stop());
  });

  function readingOf(i: NetworkInterface): TrafficReading["interfaces"][number] | undefined {
    return reading?.interfaces.find((r) => r.id === i.id);
  }

  function rateNow(i: NetworkInterface): Rate | null {
    return samples.at(-1)?.rates[i.id] ?? null;
  }

  const linkSpeed = (i: NetworkInterface): string | null => {
    if (i.receiveSpeed === null && i.transmitSpeed === null) {
      return null;
    }
    return i.receiveSpeed === i.transmitSpeed || i.transmitSpeed === null || i.receiveSpeed === null
      ? formatBits(i.receiveSpeed ?? i.transmitSpeed ?? 0)
      : `${formatBits(i.receiveSpeed)} down, ${formatBits(i.transmitSpeed)} up`;
  };
  const pair = (a: number | null | undefined, b: number | null | undefined): string =>
    a === null || a === undefined || b === null || b === undefined ? "–" : `${formatCount(a)} / ${formatCount(b)}`;
</script>

{#snippet tile(title: string, value: string, detail: string, id: string)}
  <div class="card tile" data-tile={id}>
    <p class="tile-title">{title}</p>
    <p class="tile-value">{value}</p>
    <p class="muted small-text">{detail}</p>
  </div>
{/snippet}

<div class="page network">
  <header class="page-header">
    <div class="titles">
      <h1>Network</h1>
      <p class="lede">Your connection's speed, addresses and data usage. Everything shown here stays on this computer and never syncs.</p>
    </div>
    {#if status?.enabled}
      <button type="button" aria-pressed={paused} onclick={() => (paused = !paused)}>{paused ? "Resume" : "Pause"}</button>
    {/if}
  </header>

  {#if loadError !== null}
    <p class="callout danger" role="alert">{loadError}</p>
  {/if}

  {#if status === null}
    {#if loadError === null}
      <p class="muted" role="status">Loading…</p>
    {/if}
  {:else if !status.enabled}
    <div class="callout neutral" role="status">
      <p>The Network page is turned off.</p>
      <button type="button" class="small" onclick={onopenfeatures}>Turn it on in Settings</button>
    </div>
  {:else}
    {#if primary === undefined}
      <p class="callout warning" role="status">This computer has no connection to the internet right now.</p>
    {/if}
    {#if trafficError !== null}
      <p class="callout danger" role="alert">{trafficError}</p>
    {/if}

    <div class="filters">
      <label
        >Interface
        <select value={scope} onchange={(e) => (scope = (e.currentTarget as HTMLSelectElement).value)}>
          <option value={ALL}>All network cards</option>
          {#each interfaces.filter((i) => i.up || i.id === scope) as i (i.id)}
            <option value={i.id}>{i.name} ({i.kind})</option>
          {/each}
        </select></label
      >
    </div>

    <div class="tiles">
      {@render tile("Download", now === null ? "–" : formatBits(now.rx * 8), `${formatDecimalSize(Math.round(now?.rx ?? 0))}/s, peak ${formatBits(peak.rx * 8)}`, "download")}
      {@render tile("Upload", now === null ? "–" : formatBits(now.tx * 8), `${formatDecimalSize(Math.round(now?.tx ?? 0))}/s, peak ${formatBits(peak.tx * 8)}`, "upload")}
      {@render tile(
        "Used today",
        usedToday === null ? "–" : formatDecimalSize(usedToday.rx + usedToday.tx),
        usedToday === null ? "" : `${formatDecimalSize(usedToday.rx)} down, ${formatDecimalSize(usedToday.tx)} up, all cards`,
        "today",
      )}
      {@render tile(
        "Active connections",
        active === null ? "–" : formatCount(active.length),
        programs === 0 ? "" : `by ${formatCount(programs)} ${programs === 1 ? "program" : "programs"}`,
        "connections",
      )}
    </div>

    <section class="card" aria-labelledby="network-live">
      <div class="head">
        <h2 id="network-live" class="section-title">Speed now{paused ? " (paused)" : ""}</h2>
        <select class="small" aria-label="Time shown" value={windowMs} onchange={(e) => (windowMs = Number((e.currentTarget as HTMLSelectElement).value))}>
          <option value={60_000}>1 minute</option>
          <option value={KEEP_MS}>5 minutes</option>
        </select>
      </div>
      <NetworkLiveChart {samples} {ids} {windowMs} />
    </section>

    <NetworkMap {status} publicIp={addresses?.ipv4?.ip ?? addresses?.ipv6?.ip ?? null} />

    <div class="columns">
      <section class="card" aria-labelledby="network-details" data-network-details>
        <h2 id="network-details" class="section-title">{detailed === undefined ? "Connection" : detailed.name}</h2>
        <dl class="meta-list">
          {#if status.hostName !== null}
            <dt>Computer</dt>
            <dd>{status.hostName}</dd>
          {/if}
          {#if detailed}
            {@const d = detailed}
            <dt>Type</dt>
            <dd>{d.kind}{d.description === null ? "" : `, ${d.description}`}</dd>
            <dt>Status</dt>
            <dd><span class="badge {d.up ? 'success' : ''}">{d.up ? "Connected" : "Not connected"}</span>{d.isDefault ? " Used for the internet" : ""}</dd>
            {#each d.ipv4 as a (a.ip)}
              <dt>IPv4 address</dt>
              <dd class="mono">{a.ip}/{a.prefix} <span class="muted">({netmask(a.prefix)})</span></dd>
            {/each}
            {#each d.ipv6 as a (a.ip)}
              <dt>IPv6 address</dt>
              <dd class="mono">{a.ip}/{a.prefix} <span class="muted">({ipv6Scope(a.ip)})</span></dd>
            {/each}
            {#if d.gateways.length > 0}
              <dt>Gateway</dt>
              <dd class="mono">{d.gateways.join(", ")}{#if d.gatewayMac !== null}{" "}<span class="muted">({d.gatewayMac})</span>{/if}</dd>
            {/if}
            {#if d.dns.length > 0}
              <dt>DNS servers</dt>
              <dd class="mono">{d.dns.join(", ")}</dd>
            {/if}
            {#if d.dhcp !== null}
              <dt>Address from</dt>
              <dd>{d.dhcp ? "the network (DHCP)" : "manual settings"}</dd>
            {/if}
            {#if d.mac !== null}
              <dt>MAC address</dt>
              <dd class="mono">{d.mac}</dd>
            {/if}
            {#if linkSpeed(d) !== null}
              <dt>Link speed</dt>
              <dd>{linkSpeed(d)}</dd>
            {/if}
            {#if d.mtu !== null}
              <dt>MTU</dt>
              <dd>{formatCount(d.mtu)} bytes</dd>
            {/if}
          {/if}
        </dl>
        <div class="public" data-network-public>
          <h3>Public address</h3>
          {#if addressesError !== null}
            <p class="callout danger small-text" role="alert">{addressesError}</p>
          {/if}
          {#if addresses !== null}
            <dl class="meta-list">
              {#each [["IPv4", addresses.ipv4], ["IPv6", addresses.ipv6]] as const as [family, a] (family)}
                <dt>{family}</dt>
                <dd class={a === null ? "muted" : "mono"}>{a === null ? "none" : a.ip}{#if a !== null && a.country !== null}{" "}<span class="muted">({a.country})</span>{/if}</dd>
              {/each}
            </dl>
          {/if}
          <button type="button" class="small" disabled={asking} onclick={() => void askAddresses()}
            >{asking ? "Asking…" : addresses === null ? "Show my public address" : "Check again"}</button
          >
          <p class="muted small-text">Asks Cloudflare, which sees this address, each time you click. The answer is not saved.</p>
        </div>
      </section>

      <NetworkSpeedTest tests={history?.speedTests ?? []} ondone={() => void loadHistory()} />
    </div>

    <section class="card" aria-labelledby="network-usage" data-network-usage>
      <div class="head">
        <h2 id="network-usage" class="section-title">Data used</h2>
        <select
          class="small"
          aria-label="Period"
          value={range}
          onchange={(e) => {
            range = (e.currentTarget as HTMLSelectElement).value as RangeId;
            void loadHistory();
          }}
        >
          {#each RANGES as r (r.id)}
            <option value={r.id}>{r.label}</option>
          {/each}
        </select>
      </div>
      {#if historyError !== null}
        <p class="callout danger" role="alert">{historyError}</p>
      {/if}
      {#if history !== null && history.storageError === null}
        <p class="total">
          <strong>{formatDecimalSize(used.rx + used.tx)}</strong>
          <span class="muted">{formatDecimalSize(used.rx)} downloaded, {formatDecimalSize(used.tx)} uploaded</span>
        </p>
        <NetworkUsageChart {buckets} />
        {#if history.interfaces.length > 0}
          <table class="shares">
            <thead><tr><th>Interface</th><th class="num">Downloaded</th><th class="num">Uploaded</th></tr></thead>
            <tbody>
              {#each history.interfaces as s (s.name)}
                <tr><td>{s.name}</td><td class="num">{formatDecimalSize(s.rx)}</td><td class="num">{formatDecimalSize(s.tx)}</td></tr>
              {/each}
            </tbody>
          </table>
        {/if}
        <details>
          <summary class="small-text">Data used as a table</summary>
          <table>
            <thead><tr><th>Time</th><th class="num">Downloaded</th><th class="num">Uploaded</th></tr></thead>
            <tbody>
              {#each [...buckets].reverse() as b (b.startMs)}
                <tr><td>{b.title}</td><td class="num">{formatDecimalSize(b.rx)}</td><td class="num">{formatDecimalSize(b.tx)}</td></tr>
              {/each}
            </tbody>
          </table>
        </details>
        <div class="foot">
          <p class="muted small-text">Counted by sotyware while it runs, for this computer's network cards, and kept for 400 days. Traffic on your local network counts too.</p>
          <button type="button" class="small" onclick={() => (clearing = true)}><Icon name="trash" size={14} />Delete history</button>
        </div>
      {/if}
    </section>

    <section class="card" aria-labelledby="network-interfaces" data-network-interfaces>
      <div class="head">
        <h2 id="network-interfaces" class="section-title">Interfaces</h2>
        {#if hidden > 0}
          <label class="check small-text"><input type="checkbox" bind:checked={showAll} />Show virtual ones ({hidden})</label>
        {/if}
      </div>
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th>Name</th><th>Address</th><th class="num">Download</th><th class="num">Upload</th><th class="num">Received</th><th class="num">Sent</th><th
                class="num">Packets in / out</th
              ><th class="num">Errors in / out</th><th class="num">Dropped in / out</th>
            </tr>
          </thead>
          <tbody>
            {#each listed as i (i.id)}
              {@const r = readingOf(i)}
              {@const s = rateNow(i)}
              <tr data-interface={i.id}>
                <td><span class="dot {i.up ? 'success' : ''}" aria-hidden="true"></span>{i.name}<span class="visually-hidden">, {i.up ? "connected" : "not connected"}</span></td>
                <td class="mono">{i.ipv4[0]?.ip ?? i.ipv6[0]?.ip ?? "–"}</td>
                <td class="num">{s === null ? "–" : formatBits(s.rx * 8)}</td>
                <td class="num">{s === null ? "–" : formatBits(s.tx * 8)}</td>
                <td class="num">{r === undefined ? "–" : formatDecimalSize(r.rxBytes)}</td>
                <td class="num">{r === undefined ? "–" : formatDecimalSize(r.txBytes)}</td>
                <td class="num">{pair(r?.rxPackets, r?.txPackets)}</td>
                <td class="num">{pair(r?.rxErrors, r?.txErrors)}</td>
                <td class="num">{pair(r?.rxDropped, r?.txDropped)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      <p class="muted small-text">Received, sent, packets, errors and drops are the system's own counts, usually since it started.</p>
    </section>

    <NetworkConnections data={connections} error={connectionsError} />
  {/if}
</div>

{#if clearing}
  <Modal title="Delete the network history?" onclose={() => (clearing = false)}>
    <p>The data used and the speed tests kept on this computer are deleted. This cannot be undone.</p>
    {#snippet footer()}
      <button type="button" onclick={() => (clearing = false)}>Keep it</button>
      <button type="button" class="danger" onclick={() => void clear()}>Delete history</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .network {
    max-width: 76rem;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .network .page-header {
    margin-bottom: 0;
  }

  .filters label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
    gap: var(--space-4);
  }

  .tile {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .tile-title {
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .tile-value {
    font-size: var(--text-2xl);
    font-weight: var(--weight-semibold);
    white-space: nowrap;
  }

  .columns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(24rem, 100%), 1fr));
    gap: var(--space-4);
    align-items: start;
  }

  .columns > :global(*) {
    min-width: 0;
  }

  .head,
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--space-3);
  }

  .foot {
    align-items: center;
    margin-top: var(--space-3);
  }

  .foot button {
    flex: none;
  }

  .public {
    margin-top: var(--space-4);
    padding-top: var(--space-3);
    border-top: 1px solid var(--border);
  }

  .public h3 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-sm);
  }

  .public dl {
    margin-bottom: var(--space-2);
  }

  .scroll + p,
  .public button + p {
    margin-top: var(--space-2);
  }

  .total strong {
    font-size: var(--text-xl);
    margin-right: var(--space-2);
  }

  .shares {
    margin: var(--space-3) 0;
  }

  .scroll {
    overflow-x: auto;
  }

  td,
  th {
    white-space: nowrap;
  }

  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  td .dot {
    display: inline-block;
    margin-right: var(--space-2);
  }
</style>
