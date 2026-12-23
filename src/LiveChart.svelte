<script lang="ts">
  import { formatTime } from "./format";

  // One or two values over the last minutes (Network, ADR-076; Performance,
  // ADR-083), drawn at the card's real width. The crosshair snaps to the
  // nearest reading; the arrow keys move it too.

  interface Props {
    /** Oldest first; `values` in the order of `labels`. */
    readings: { atMs: number; values: number[] }[];
    labels: [string] | [string, string];
    /** What the chart shows, for screen readers ("Speed"). */
    title: string;
    windowMs: number;
    format: (value: number) => string;
    /** The scale's end for the highest value shown. */
    scale: (highest: number) => number;
    height?: number;
  }

  let { readings, labels, title, windowMs, format, scale, height: H = 220 }: Props = $props();

  const TONES = ["one", "two"] as const;

  let width = $state(640);
  const PAD = { top: 14, right: 12, bottom: 24, left: 78 };
  const W = $derived(Math.max(280, width));
  /** Index into `points` of the reading pointed at, from the newest (0):
   * the readout stays at its place while the chart moves. */
  let back = $state<number | null>(null);

  const end = $derived(readings.at(-1)?.atMs ?? 0);
  const points = $derived(readings.filter((r) => r.atMs >= end - windowMs));
  const max = $derived(scale(Math.max(0, ...points.flatMap((p) => p.values))));
  const x = (ms: number): number => PAD.left + (1 - (end - ms) / windowMs) * (W - PAD.left - PAD.right);
  const y = (v: number): number => H - PAD.bottom - (v / max) * (H - PAD.top - PAD.bottom);
  const line = (i: number): string => points.map((p) => `${x(p.atMs).toFixed(1)},${y(p.values[i] ?? 0).toFixed(1)}`).join(" ");
  const area = $derived.by(() => {
    const [first, last] = [points[0], points.at(-1)];
    return first === undefined || last === undefined ? "" : `${x(first.atMs).toFixed(1)},${y(0)} ${line(0)} ${x(last.atMs).toFixed(1)},${y(0)}`;
  });
  const at = $derived(back === null ? undefined : points[Math.max(0, points.length - 1 - back)]);
  const last = $derived(points.at(-1));
  const minutes = $derived(windowMs / 60_000);
  const now = $derived(labels.map((l, i) => `${labels.length === 1 ? "" : `${l.toLowerCase()} `}${format(last?.values[i] ?? 0)}`).join(", "));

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

{#if labels.length > 1}
  <div class="legend">
    {#each labels as label, i (label)}
      <span><i class="key {TONES[i]}" aria-hidden="true"></i>{label}</span>
    {/each}
  </div>
{/if}
<div class="frame" bind:clientWidth={width}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <svg
    width={W}
    height={H}
    viewBox="0 0 {W} {H}"
    role="img"
    tabindex="0"
    aria-label="{title} over the last {minutes === 1 ? 'minute' : `${minutes} minutes`}. Now: {now}."
    onpointermove={point}
    onpointerleave={() => (back = null)}
    onkeydown={key}
    onblur={() => (back = null)}
  >
    {#each [0, 0.5, 1] as f (f)}
      <line class={f === 0 ? "axis" : "grid"} x1={PAD.left} x2={W - PAD.right} y1={y(max * f)} y2={y(max * f)} />
      <text class="tick end" x={PAD.left - 8} y={y(max * f) + 4}>{f === 0 ? "0" : format(max * f)}</text>
    {/each}
    <text class="tick" x={PAD.left} y={H - 6}>{minutes} min ago</text>
    <text class="tick end" x={W - PAD.right} y={H - 6}>now</text>
    <polygon class="wash" points={area} />
    {#each labels as label, i (label)}
      <polyline class="line {TONES[i]}" points={line(i)} />
    {/each}
    {#if at}
      <line class="cross" x1={x(at.atMs)} x2={x(at.atMs)} y1={PAD.top} y2={H - PAD.bottom} />
      {#each at.values as v, i (i)}
        <circle class="dot {TONES[i]}" cx={x(at.atMs)} cy={y(v)} r="4" />
      {/each}
    {/if}
  </svg>
  {#if at}
    <div class="tip" class:flip={x(at.atMs) > W / 2} style:left="{x(at.atMs)}px" role="status">
      <span class="when">{formatTime(new Date(at.atMs))}</span>
      {#each labels as label, i (label)}
        <span><i class="key {TONES[i]}" aria-hidden="true"></i><strong>{format(at.values[i] ?? 0)}</strong> {label}</span>
      {/each}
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

  .key.one {
    background: var(--chart-1);
  }

  .key.two {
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

  .line.one {
    stroke: var(--chart-1);
  }

  .line.two {
    stroke: var(--chart-2);
  }

  .dot {
    stroke: var(--surface);
    stroke-width: 2;
  }

  .dot.one {
    fill: var(--chart-1);
  }

  .dot.two {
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
