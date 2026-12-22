<script lang="ts">
  import { formatTime } from "./format";
  import { formatBits, niceMax, rateOf, type Sample } from "./network";

  // Download and upload speed over the last minutes (ADR-076), drawn at the
  // card's real width. The crosshair snaps to the nearest second; the arrow
  // keys move it too.

  interface Props {
    samples: Sample[];
    /** The interfaces added up. */
    ids: string[];
    windowMs: number;
  }

  let { samples, ids, windowMs }: Props = $props();

  let width = $state(640);
  const H = 220;
  const PAD = { top: 14, right: 12, bottom: 24, left: 78 };
  const W = $derived(Math.max(280, width));
  /** Index into `points` of the second pointed at, from the newest (0):
   * the readout stays at its place while the chart moves. */
  let back = $state<number | null>(null);

  const end = $derived(samples.at(-1)?.atMs ?? 0);
  const points = $derived(
    samples
      .filter((s) => s.atMs >= end - windowMs)
      .map((s) => {
        const r = rateOf(s, ids);
        return { atMs: s.atMs, down: r.rx * 8, up: r.tx * 8 };
      }),
  );
  const max = $derived(niceMax(Math.max(1000, ...points.map((p) => Math.max(p.down, p.up)))));
  const x = (ms: number): number => PAD.left + (1 - (end - ms) / windowMs) * (W - PAD.left - PAD.right);
  const y = (v: number): number => H - PAD.bottom - (v / max) * (H - PAD.top - PAD.bottom);
  const line = (key: "down" | "up"): string => points.map((p) => `${x(p.atMs).toFixed(1)},${y(p[key]).toFixed(1)}`).join(" ");
  const area = $derived.by(() => {
    const [first, last] = [points[0], points.at(-1)];
    return first === undefined || last === undefined
      ? ""
      : `${x(first.atMs).toFixed(1)},${y(0)} ${line("down")} ${x(last.atMs).toFixed(1)},${y(0)}`;
  });
  const at = $derived(back === null ? undefined : points[Math.max(0, points.length - 1 - back)]);
  const last = $derived(points.at(-1));
  const minutes = $derived(windowMs / 60_000);

  function point(e: PointerEvent): void {
    const left = (e.currentTarget as Element).getBoundingClientRect().left;
    let best = 0;
    let distance = Infinity;
    points.forEach((p, i) => {
      const d = Math.abs(x(p.atMs) - (e.clientX - left));
      if (d < distance) {
        [best, distance] = [i, d];
      }
    });
    back = points.length === 0 ? null : points.length - 1 - best;
  }

  function key(e: KeyboardEvent): void {
    const step = { ArrowLeft: 1, ArrowRight: -1 }[e.key];
    if (step !== undefined) {
      e.preventDefault();
      back = Math.min(points.length - 1, Math.max(0, (back ?? 0) + step));
    } else if (e.key === "Escape") {
      back = null;
    }
  }
</script>

<div class="legend">
  <span><i class="key down" aria-hidden="true"></i>Download</span>
  <span><i class="key up" aria-hidden="true"></i>Upload</span>
</div>
<div class="frame" bind:clientWidth={width}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <svg
    width={W}
    height={H}
    viewBox="0 0 {W} {H}"
    role="img"
    tabindex="0"
    aria-label="Speed over the last {minutes === 1 ? 'minute' : `${minutes} minutes`}. Now: download {formatBits(last?.down ?? 0)}, upload {formatBits(
      last?.up ?? 0,
    )}."
    onpointermove={point}
    onpointerleave={() => (back = null)}
    onkeydown={key}
    onblur={() => (back = null)}
  >
    {#each [0, 0.5, 1] as f (f)}
      <line class={f === 0 ? "axis" : "grid"} x1={PAD.left} x2={W - PAD.right} y1={y(max * f)} y2={y(max * f)} />
      <text class="tick end" x={PAD.left - 8} y={y(max * f) + 4}>{f === 0 ? "0" : formatBits(max * f)}</text>
    {/each}
    <text class="tick" x={PAD.left} y={H - 6}>{minutes} min ago</text>
    <text class="tick end" x={W - PAD.right} y={H - 6}>now</text>
    <polygon class="wash" points={area} />
    <polyline class="line down" points={line("down")} />
    <polyline class="line up" points={line("up")} />
    {#if at}
      <line class="cross" x1={x(at.atMs)} x2={x(at.atMs)} y1={PAD.top} y2={H - PAD.bottom} />
      <circle class="dot down" cx={x(at.atMs)} cy={y(at.down)} r="4" />
      <circle class="dot up" cx={x(at.atMs)} cy={y(at.up)} r="4" />
    {/if}
  </svg>
  {#if at}
    <div class="tip" class:flip={x(at.atMs) > W / 2} style:left="{x(at.atMs)}px" role="status">
      <span class="when">{formatTime(new Date(at.atMs))}</span>
      <span><i class="key down" aria-hidden="true"></i><strong>{formatBits(at.down)}</strong> Download</span>
      <span><i class="key up" aria-hidden="true"></i><strong>{formatBits(at.up)}</strong> Upload</span>
    </div>
  {/if}
</div>

<style>
  .legend {
    display: flex;
    gap: var(--space-4);
    font-size: var(--text-xs);
    color: var(--text-muted);
    margin-bottom: var(--space-2);
  }

  .key {
    display: inline-block;
    width: 14px;
    height: 2px;
    margin-right: var(--space-2);
    vertical-align: middle;
    border-radius: 1px;
  }

  .key.down {
    background: var(--chart-1);
  }

  .key.up {
    background: var(--chart-2);
  }

  .frame {
    position: relative;
    width: 100%;
  }

  svg {
    display: block;
    max-width: 100%;
    border-radius: var(--radius-sm);
  }

  svg:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }

  .grid,
  .axis {
    stroke: var(--border);
    stroke-width: 1;
  }

  .cross {
    stroke: var(--border-strong);
    stroke-width: 1;
  }

  .wash {
    fill: var(--chart-1);
    opacity: 0.1;
  }

  .line {
    fill: none;
    stroke-width: 2;
    stroke-linejoin: round;
    stroke-linecap: round;
  }

  .line.down {
    stroke: var(--chart-1);
  }

  .line.up {
    stroke: var(--chart-2);
  }

  .dot {
    stroke: var(--surface);
    stroke-width: 2;
  }

  .dot.down {
    fill: var(--chart-1);
  }

  .dot.up {
    fill: var(--chart-2);
  }

  .tick {
    font-size: 11px;
    fill: var(--text-subtle);
  }

  .tick.end {
    text-anchor: end;
  }

  .tip {
    position: absolute;
    top: 14px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-left: 10px;
    padding: var(--space-2) var(--space-3);
    background: var(--surface-raised);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    font-size: var(--text-xs);
    color: var(--text-muted);
    white-space: nowrap;
    pointer-events: none;
  }

  .tip.flip {
    transform: translateX(calc(-100% - 20px));
  }

  .tip strong {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
</style>
