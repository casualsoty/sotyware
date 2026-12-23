<script lang="ts">
  import { onMount } from "svelte";
  import { listFeatures, type FeatureInfo } from "./features";
  import { formatAgo, formatCount, formatDecimalSize } from "./format";
  import LiveChart from "./LiveChart.svelte";
  import { niceMax } from "./network";
  import { cpuOf, formatLasted, formatShare, kindLabel, memoryOf, readPerformance, share, useBetween, type Reading, type Use } from "./performance";

  // The Performance page (ADR-083): what sotyware itself uses, read by Rust
  // (src-tauri/src/performance/) while this page is open and visible, and
  // only then. What it used while hidden comes from two readings Rust takes
  // when the dashboard goes and comes back, so watching costs nothing there.

  interface Props {
    /** Opens Settings › Features. */
    onopenfeatures: () => void;
  }

  let { onopenfeatures }: Props = $props();

  const READ_MS = 2000;
  const WINDOW_MS = 5 * 60_000;

  let reading = $state.raw<Reading | null>(null);
  let use = $state.raw<Use | null>(null);
  let samples = $state.raw<{ atMs: number; cpu: number; memory: number | null }[]>([]);
  let error = $state<string | null>(null);
  let features = $state.raw<FeatureInfo[] | null>(null);

  const memory = $derived(reading === null ? null : memoryOf(reading.processes));
  const running = $derived(features?.filter((f) => f.state === "running") ?? []);
  const cpuReadings = $derived(samples.map((s) => ({ atMs: s.atMs, values: [s.cpu] })));
  const memoryReadings = $derived(samples.flatMap((s) => (s.memory === null ? [] : [{ atMs: s.atMs, values: [s.memory] }])));

  async function load(): Promise<void> {
    try {
      const now = await readPerformance();
      // Not across a break (hidden, asleep): that average is no "now".
      if (reading !== null && now.uptimeMs > reading.uptimeMs && now.atMs - reading.atMs < 3 * READ_MS) {
        use = useBetween(reading, now);
        samples = [...samples.filter((s) => s.atMs >= now.atMs - WINDOW_MS), { atMs: now.atMs, cpu: use.total, memory: memoryOf(now.processes) }];
      }
      reading = now;
      error = null;
    } catch (e) {
      error = `sotyware's use could not be read: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  onMount(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    // One reading at a time, the next after the last; none while hidden.
    const next = async (): Promise<void> => {
      clearTimeout(timer);
      timer = undefined;
      await load();
      if (!stopped && !document.hidden) {
        clearTimeout(timer);
        timer = setTimeout(() => void next(), READ_MS);
      }
    };
    const visibility = (): void => {
      if (document.hidden) {
        clearTimeout(timer);
        timer = undefined;
      } else {
        void next();
      }
    };
    void next();
    void listFeatures().then(
      (l) => (features = l.features),
      () => {
        // Settings › Features shows the reason.
      },
    );
    document.addEventListener("visibilitychange", visibility);
    return () => {
      stopped = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", visibility);
    };
  });
</script>

{#snippet tile(title: string, value: string, detail: string, id: string)}
  <div class="card tile" data-tile={id}>
    <p class="tile-title">{title}</p>
    <p class="tile-value">{value}</p>
    <p class="muted small-text">{detail}</p>
  </div>
{/snippet}

<div class="page performance">
  <header class="page-header">
    <div class="titles">
      <h1>Performance</h1>
      <p class="lede">What sotyware itself uses on this computer. Measured only while this page is open; nothing is kept or synced.</p>
    </div>
  </header>

  {#if error !== null}
    <p class="callout danger" role="alert">{error}</p>
  {/if}

  {#if reading === null}
    {#if error === null}
      <p class="muted" role="status">Measuring…</p>
    {/if}
  {:else}
    {@const r = reading}
    {@const cores = r.computer.processors}
    {@const b = r.background}
    <div class="tiles">
      {@render tile(
        "Processor now",
        use === null ? "–" : formatShare(use.total),
        `of ${formatCount(cores)} ${cores === 1 ? "core" : "cores"}${use === null || use.computer === null ? "" : `; all programs together ${formatShare(use.computer)}`}`,
        "cpu",
      )}
      {@render tile(
        "Memory now",
        memory === null ? "–" : formatDecimalSize(memory),
        memory === null || r.computer.memory === null ? "" : `${formatShare((100 * memory) / r.computer.memory)} of ${formatDecimalSize(r.computer.memory)}`,
        "memory",
      )}
      {@render tile(
        "Processor in the background",
        b === null ? "–" : formatShare(share(b.cpuMs, b.lastedMs, cores)),
        b === null
          ? "Hide or minimize the window for a while, then come back to see it."
          : `while out of sight for ${formatLasted(b.lastedMs)}, until ${formatAgo(b.endedMs, r.atMs)}${b.memory === null ? "" : `; ${formatDecimalSize(b.memory)} of memory`}`,
        "background",
      )}
      {@render tile(
        "Running for",
        formatLasted(r.uptimeMs),
        `${formatShare(share(cpuOf(r.processes), r.uptimeMs, cores))} of the processor on average`,
        "uptime",
      )}
    </div>

    <div class="columns">
      <section class="card" aria-labelledby="performance-cpu">
        <h2 id="performance-cpu" class="section-title">Processor</h2>
        <LiveChart readings={cpuReadings} labels={["sotyware"]} title="Processor use" windowMs={WINDOW_MS} format={formatShare} scale={(v) => niceMax(Math.max(1, v))} height={180} />
      </section>
      <section class="card" aria-labelledby="performance-memory">
        <h2 id="performance-memory" class="section-title">Memory</h2>
        <LiveChart
          readings={memoryReadings}
          labels={["sotyware"]}
          title="Memory use"
          windowMs={WINDOW_MS}
          format={formatDecimalSize}
          scale={(v) => niceMax(Math.max(100_000_000, v))}
          height={180}
        />
      </section>
    </div>

    <section class="card" aria-labelledby="performance-processes">
      <h2 id="performance-processes" class="section-title">Processes</h2>
      <div class="scroll">
        <table>
          <thead>
            <tr><th>Part</th><th>Process</th><th class="num">Processor</th><th class="num">Processor time</th><th class="num">Memory</th><th class="num">Threads</th></tr>
          </thead>
          <tbody>
            {#each r.processes as p (p.pid)}
              {@const now = use?.byPid.get(p.pid)}
              <tr data-process={p.pid}>
                <td>{kindLabel(p.kind)}</td>
                <td class="muted">{p.name} ({p.pid})</td>
                <td class="num">{now === undefined ? "–" : formatShare(now)}</td>
                <td class="num">{p.cpuMs < 60_000 ? `${(p.cpuMs / 1000).toFixed(1)} s` : formatLasted(p.cpuMs)}</td>
                <td class="num">{p.memory === null ? "–" : formatDecimalSize(p.memory)}</td>
                <td class="num">{p.threads === null ? "–" : formatCount(p.threads)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      <p class="muted small-text">
        {r.engineCounted
          ? "All your features run in the sotyware process. The others belong to the browser engine that draws its windows."
          : "The browser engine that draws the window runs in processes of its own, which macOS does not let sotyware count."}
        Reading these numbers costs a little too, so sotyware uses less when this page is closed.
      </p>
    </section>

    <section class="card" aria-labelledby="performance-features">
      <h2 id="performance-features" class="section-title">Features turned on</h2>
      {#if features !== null && running.length === 0}
        <p class="muted small-text">None.</p>
      {:else}
        <ul>
          {#each running as f (f.id)}
            <li>{f.name}</li>
          {/each}
        </ul>
      {/if}
      <p class="muted small-text">They stay ready while the window is hidden. Turn off what you do not use to save a little more.</p>
      <button type="button" class="small" onclick={onopenfeatures}>Choose features</button>
    </section>
  {/if}
</div>

<style>
  .performance {
    max-width: 76rem;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .performance .page-header {
    margin-bottom: 0;
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(13rem, 1fr));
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
  }

  .columns > :global(*) {
    min-width: 0;
  }

  .scroll {
    overflow-x: auto;
    margin-bottom: var(--space-3);
  }

  /* Not sticky: a few rows, in a box that scrolls sideways. */
  th {
    position: static;
    background: var(--surface);
  }

  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  ul {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-6);
    margin: 0 0 var(--space-3);
    padding: 0;
    list-style: none;
  }

  li {
    font-size: var(--text-sm);
  }

  section > button {
    margin-top: var(--space-3);
  }
</style>
