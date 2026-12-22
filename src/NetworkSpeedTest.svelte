<script lang="ts">
  import { onDestroy } from "svelte";
  import { formatDateTime, formatDecimalSize } from "./format";
  import Icon from "./Icon.svelte";
  import { cancelSpeedTest, formatBits, runSpeedTest, type SpeedProgress, type SpeedTest } from "./network";

  // The speed test (ADR-076): run by Rust against Cloudflare, only on the
  // user's click. Leaving the page cancels it. Results stay on this
  // computer.

  interface Props {
    /** The tests kept, newest first. */
    tests: SpeedTest[];
    ondone: () => void;
  }

  let { tests, ondone }: Props = $props();

  let running = $state(false);
  let progress = $state<SpeedProgress | null>(null);
  /** The last speed of the phases done, while the test runs. */
  let reached = $state<{ download?: number; upload?: number }>({});
  let error = $state<string | null>(null);
  let result = $state<SpeedTest | null>(null);
  let cancelled = false;

  const last = $derived(result ?? tests[0] ?? null);
  const PHASES = { latency: "Measuring the response time…", download: "Measuring the download…", upload: "Measuring the upload…" };
  /** The whole test: the pings hardly count. */
  const done = $derived(progress === null || progress.phase === "latency" ? 0 : (progress.phase === "upload" ? 0.5 : 0) + progress.done / 2);

  async function start(): Promise<void> {
    running = true;
    cancelled = false;
    error = null;
    progress = null;
    reached = {};
    try {
      result = await runSpeedTest((p) => {
        progress = p;
        if (p.phase !== "latency") {
          reached[p.phase] = p.speed;
        }
      });
    } catch (e) {
      error = cancelled ? null : `The speed test failed: ${String(e)}`;
    } finally {
      running = false;
      // Failed or cancelled, it used data too.
      ondone();
    }
  }

  async function cancel(): Promise<void> {
    cancelled = true;
    try {
      await cancelSpeedTest();
    } catch (e) {
      error = `The speed test could not be cancelled: ${String(e)}`;
    }
  }

  onDestroy(() => {
    if (running) {
      void cancel();
    }
  });

  const ms = (v: number): string => `${v.toFixed(v < 10 ? 1 : 0)} ms`;
</script>

<section class="card" aria-labelledby="network-speed" data-network-speed>
  <div class="head">
    <h2 id="network-speed" class="section-title">Speed test</h2>
    {#if running}
      <button type="button" class="small" onclick={() => void cancel()}>Cancel</button>
    {:else}
      <button type="button" class="small" onclick={() => void start()}><Icon name="play" size={14} />Run speed test</button>
    {/if}
  </div>
  {#if error !== null}
    <p class="callout danger" role="alert">{error}</p>
  {/if}
  {#if running}
    <p class="muted small-text" role="status">{progress === null ? "Connecting…" : PHASES[progress.phase]}</p>
    <progress value={done} max="1" aria-label="Speed test progress"></progress>
  {/if}
  <dl class="results">
    <div>
      <dt>Download</dt>
      <dd>{running ? (reached.download === undefined ? "–" : formatBits(reached.download)) : last === null ? "–" : formatBits(last.download)}</dd>
    </div>
    <div>
      <dt>Upload</dt>
      <dd>{running ? (reached.upload === undefined ? "–" : formatBits(reached.upload)) : last === null ? "–" : formatBits(last.upload)}</dd>
    </div>
    <div>
      <dt>Latency</dt>
      <dd>{running || last === null ? "–" : ms(last.latencyMs)}</dd>
    </div>
    <div>
      <dt>Jitter</dt>
      <dd>{running || last === null ? "–" : ms(last.jitterMs)}</dd>
    </div>
  </dl>
  {#if !running && last !== null}
    <p class="muted small-text">
      Tested {formatDateTime(new Date(last.atMs), { dateStyle: "medium", timeStyle: "short" })}{last.interface === null ? "" : ` over ${last.interface}`}.
    </p>
  {/if}
  <p class="muted small-text">
    Runs only when you click, against Cloudflare's test server, which sees your IP address. It takes about 25 seconds and uses as much data as your
    connection carries in that time (up to 2 GB). Results stay on this computer.
  </p>
  {#if tests.length > 0}
    <details>
      <summary class="small-text">Earlier tests ({tests.length})</summary>
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th>Tested</th><th>Interface</th><th>Server</th><th class="num">Download</th><th class="num">Upload</th><th class="num">Latency</th><th
                class="num">Data used</th
              >
            </tr>
          </thead>
          <tbody>
            {#each tests as t (t.atMs)}
              <tr>
                <td>{formatDateTime(new Date(t.atMs), { dateStyle: "medium", timeStyle: "short" })}</td>
                <td>{t.interface ?? "–"}</td>
                <td>{t.server ?? "–"}</td>
                <td class="num">{formatBits(t.download)}</td>
                <td class="num">{formatBits(t.upload)}</td>
                <td class="num">{ms(t.latencyMs)}</td>
                <td class="num">{formatDecimalSize(t.bytes)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </details>
  {/if}
</section>

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--space-3);
  }

  progress {
    width: 100%;
  }

  .results {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
    gap: var(--space-3);
    margin: var(--space-3) 0;
  }

  dt {
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  dd {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: var(--weight-semibold);
    white-space: nowrap;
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
</style>
