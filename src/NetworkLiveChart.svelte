<script lang="ts">
  import LiveChart from "./LiveChart.svelte";
  import { formatBits, niceMax, rateOf, type Sample } from "./network";

  // Download and upload speed over the last minutes (ADR-076).

  interface Props {
    samples: Sample[];
    /** The interfaces added up. */
    ids: string[];
    windowMs: number;
  }

  let { samples, ids, windowMs }: Props = $props();

  const readings = $derived(
    samples.map((s) => {
      const r = rateOf(s, ids);
      return { atMs: s.atMs, values: [r.rx * 8, r.tx * 8] };
    }),
  );
</script>

<LiveChart {readings} labels={["Download", "Upload"]} title="Speed" {windowMs} format={formatBits} scale={(v) => niceMax(Math.max(1000, v))} />
