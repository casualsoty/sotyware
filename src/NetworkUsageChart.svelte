<script lang="ts">
  import { formatDecimalSize } from "./format";
  import type { Bucket } from "./network";

  // Data used per hour, day or month (ADR-076): downloaded and uploaded
  // stacked, one bar each. A bar shows its numbers on hover and focus; the
  // page's table has them all.

  interface Props {
    buckets: Bucket[];
  }

  let { buckets }: Props = $props();

  let width = $state(640);
  const H = 200;
  const PAD = { top: 14, right: 4, bottom: 24, left: 66 };
  const W = $derived(Math.max(280, width));
  let shown = $state<number | null>(null);

  /** The axis ends at 1, 2, 3 or 5 of a decimal unit, as sizes are written. */
  const max = $derived.by(() => {
    const top = Math.max(1000, ...buckets.map((b) => b.rx + b.tx));
    const power = 10 ** Math.floor(Math.log10(top));
    return ([1, 2, 3, 5, 10].find((s) => top <= s * power) ?? 10) * power;
  });
  const slot = $derived((W - PAD.left - PAD.right) / Math.max(1, buckets.length));
  const bar = $derived(Math.min(24, slot * 0.7));
  const h = (v: number): number => (v / max) * (H - PAD.top - PAD.bottom);
  /** Labels that fit, counted back from the newest. */
  const every = $derived(Math.max(1, Math.ceil(52 / slot)));
  const at = $derived(shown === null ? undefined : buckets[shown]);
  const center = (i: number): number => PAD.left + slot * (i + 0.5);

  /** A bar with its top corners rounded, standing on `bottom`. */
  function column(cx: number, bottom: number, height: number, rounded: boolean): string {
    const r = rounded ? Math.min(4, height, bar / 2) : 0;
    const [l, right, top] = [cx - bar / 2, cx + bar / 2, bottom - height];
    return `M${l},${bottom}V${top + r}Q${l},${top} ${l + r},${top}H${right - r}Q${right},${top} ${right},${top + r}V${bottom}Z`;
  }
</script>

<div class="legend">
  <span><i class="key down" aria-hidden="true"></i>Downloaded</span>
  <span><i class="key up" aria-hidden="true"></i>Uploaded</span>
</div>
<div class="frame" bind:clientWidth={width}>
  <svg width={W} height={H} viewBox="0 0 {W} {H}" role="group" aria-label="Data used over time">
    {#each [0, 0.5, 1] as f (f)}
      <line class="grid" x1={PAD.left} x2={W - PAD.right} y1={H - PAD.bottom - h(max * f)} y2={H - PAD.bottom - h(max * f)} />
      <text class="tick end" x={PAD.left - 8} y={H - PAD.bottom - h(max * f) + 4}>{f === 0 ? "0" : formatDecimalSize(max * f)}</text>
    {/each}
    {#each buckets as b, i (b.startMs)}
      {@const base = H - PAD.bottom}
      {@const down = h(b.rx)}
      {@const up = h(b.tx)}
      {@const gap = down > 3 && up > 1 ? 2 : 0}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <g
        class="bar"
        class:on={shown === i}
        role="img"
        tabindex={b.rx + b.tx > 0 ? 0 : -1}
        aria-label="{b.title}: {formatDecimalSize(b.rx)} downloaded, {formatDecimalSize(b.tx)} uploaded"
        onpointerenter={() => (shown = i)}
        onpointerleave={() => (shown = null)}
        onfocus={() => (shown = i)}
        onblur={() => (shown = null)}
      >
        <rect class="hit" x={PAD.left + slot * i} y={PAD.top} width={slot} height={base - PAD.top} />
        {#if down > 0}<path class="down" d={column(center(i), base, Math.max(1, down - gap), up < 1)} />{/if}
        {#if up > 0}<path class="up" d={column(center(i), base - down, up, true)} />{/if}
      </g>
      {#if (buckets.length - 1 - i) % every === 0}
        <text class="tick mid" x={center(i)} y={H - 6}>{b.label}</text>
      {/if}
    {/each}
  </svg>
  {#if at && shown !== null}
    <div class="tip" class:flip={center(shown) > W / 2} style:left="{center(shown)}px">
      <span class="when">{at.title}</span>
      <span><i class="key down" aria-hidden="true"></i><strong>{formatDecimalSize(at.rx)}</strong> Downloaded</span>
      <span><i class="key up" aria-hidden="true"></i><strong>{formatDecimalSize(at.tx)}</strong> Uploaded</span>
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
    width: 10px;
    height: 10px;
    margin-right: var(--space-2);
    vertical-align: -1px;
    border-radius: 2px;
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
  }

  .grid {
    stroke: var(--border);
    stroke-width: 1;
  }

  .hit {
    fill: transparent;
  }

  .bar {
    outline: none;
  }

  .bar.on .hit {
    fill: var(--surface-2);
  }

  .bar:focus-visible .hit {
    stroke: var(--focus);
    stroke-width: 2;
  }

  path.down {
    fill: var(--chart-1);
  }

  path.up {
    fill: var(--chart-2);
  }

  .tick {
    font-size: 11px;
    fill: var(--text-subtle);
  }

  .tick.end {
    text-anchor: end;
  }

  .tick.mid {
    text-anchor: middle;
  }

  .tip {
    position: absolute;
    top: 4px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-left: 18px;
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
    transform: translateX(calc(-100% - 36px));
  }

  .tip strong {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
</style>
