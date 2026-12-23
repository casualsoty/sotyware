<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { formatDate, formatDecimalSize } from "./format";
  import {
    cancelLocationDownload,
    deleteLocationData,
    downloadLocationData,
    formatMs,
    locateAddresses,
    openLocationSource,
    readLocationStatus,
    type LocationStatus,
    type Place,
    type Route,
  } from "./network";
  import {
    addressesOf,
    cityLabels,
    clampView,
    copies,
    fitView,
    loadWorldMap,
    placeRoute,
    SIZE,
    spotLabels,
    toPixels,
    units,
    unroll,
    zoomAt,
    type Rectangle,
    type View,
    type WorldMap,
    type XY,
  } from "./worldMap";

  // The traced route on a world map (ADR-078). The places come from a
  // database the user downloads once; looking them up asks nobody. The
  // background comes with sotyware, so nothing is loaded while zooming.

  interface Props {
    /** The route traced over the current connection. */
    route: Route | null;
  }

  let { route }: Props = $props();

  let status = $state<LocationStatus | null>(null);
  let world = $state.raw<WorldMap | null>(null);
  let located = $state.raw<{ route: Route; places: Map<string, Place> } | null>(null);
  let error = $state<string | null>(null);
  let cancelling = $state(false);
  let width = $state(0);
  let height = $state(0);
  /** `null`: everything is shown. */
  let moved = $state.raw<View | null>(null);
  let drag: { id: number; from: XY; view: View } | null = null;
  let dragging = $state(false);

  const month = $derived(status?.installed?.month ?? null);
  const box = $derived({ width: width || 800, height: height || 400 });
  const placed = $derived(
    world !== null && located !== null && located.route === route ? placeRoute(located.route, located.places, world.airports) : { spots: [], missing: [] },
  );
  const view = $derived(clampView(moved ?? fitView(placed.spots, box), box));
  const at = $derived(unroll(placed.spots).map((p) => toPixels(view, box, p)));
  /** Under the zoom buttons. */
  const corner = $derived<Rectangle>([box.width - 125, 0, box.width, 42]);
  const labels = $derived(spotLabels(placed.spots, at, box, [corner]));
  const cities = $derived.by(() => {
    const taken = [corner, ...labels.flatMap((l) => (l === null ? [] : [l.box])), ...at.map(([x, y]): Rectangle => [x - 8, y - 8, x + 8, y + 8])];
    return world === null ? [] : cityLabels(world.cities, view, box, taken);
  });

  async function load(): Promise<void> {
    try {
      status = await readLocationStatus();
      if (status.installed !== null && world === null) {
        world = await loadWorldMap();
      }
    } catch (e) {
      error = `The location data could not be read: ${String(e)}`;
    }
  }

  // Places are looked up once for each route, and again with newer data.
  $effect(() => {
    const [r, m] = [route, month];
    if (r === null || m === null) {
      return;
    }
    untrack(() => void locate(r));
  });

  async function locate(r: Route): Promise<void> {
    const addresses = addressesOf(r);
    try {
      const found = await locateAddresses(addresses);
      located = { route: r, places: new Map(addresses.flatMap((a, i) => (found[i] ? [[a, found[i]] as const] : []))) };
      moved = null;
      error = null;
    } catch (e) {
      error = `The steps could not be located: ${String(e)}`;
    }
  }

  async function download(): Promise<void> {
    error = null;
    cancelling = false;
    const done = downloadLocationData();
    // The status tells the progress; `poll` goes on asking for it.
    status = { installed: status?.installed ?? null, downloading: { received: 0, total: null } };
    try {
      await done;
    } catch (e) {
      error = cancelling ? null : `The location data could not be downloaded: ${String(e)}`;
    }
    await load();
  }

  async function cancel(): Promise<void> {
    cancelling = true;
    try {
      await cancelLocationDownload();
    } catch (e) {
      error = `The download could not be cancelled: ${String(e)}`;
    }
  }

  async function remove(): Promise<void> {
    try {
      await deleteLocationData();
      located = null;
      error = null;
    } catch (e) {
      error = String(e);
    }
    await load();
  }

  async function openSource(): Promise<void> {
    try {
      await openLocationSource();
    } catch (e) {
      error = String(e);
    }
  }

  onMount(() => {
    let timer: ReturnType<typeof setTimeout>;
    let stopped = false;
    // Goes on when the page was left and opened again during a download.
    const poll = async (): Promise<void> => {
      if (status === null || status.downloading !== null) {
        await load();
      }
      if (!stopped) {
        timer = setTimeout(() => void poll(), 500);
      }
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  });

  const zoom = (factor: number, point: XY = [box.width / 2, box.height / 2]): void => {
    moved = zoomAt(view, box, factor, point);
  };
  const pan = (dx: number, dy: number): void => {
    moved = clampView({ ...view, x: view.x - dx / view.scale, y: view.y - dy / view.scale }, box);
  };

  /** Only a map that was clicked, or Ctrl, takes the wheel: otherwise the
   * page could not be scrolled past it. */
  function wheel(e: WheelEvent): void {
    const el = e.currentTarget as HTMLElement;
    if (!e.ctrlKey && document.activeElement !== el) {
      return;
    }
    e.preventDefault();
    const r = el.getBoundingClientRect();
    const lines = e.deltaMode === 0 ? e.deltaY / 100 : e.deltaY / 3;
    zoom(1.35 ** -Math.max(-3, Math.min(3, lines)), [e.clientX - r.left, e.clientY - r.top]);
  }

  function down(e: PointerEvent): void {
    if (e.button === 0) {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      drag = { id: e.pointerId, from: [e.clientX, e.clientY], view };
      dragging = true;
    }
  }

  function move(e: PointerEvent): void {
    if (drag?.id === e.pointerId) {
      const { view: v, from } = drag;
      moved = clampView({ ...v, x: v.x - (e.clientX - from[0]) / v.scale, y: v.y - (e.clientY - from[1]) / v.scale }, box);
    }
  }

  function up(): void {
    drag = null;
    dragging = false;
  }

  function key(e: KeyboardEvent): void {
    const actions: Record<string, () => void> = {
      ArrowLeft: () => pan(60, 0),
      ArrowRight: () => pan(-60, 0),
      ArrowUp: () => pan(0, 60),
      ArrowDown: () => pan(0, -60),
      "+": () => zoom(1.5),
      "=": () => zoom(1.5),
      "-": () => zoom(1 / 1.5),
      "0": () => (moved = null),
    };
    const action = actions[e.key];
    if (action !== undefined && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      action();
    }
  }

  const monthName = (m: string): string => formatDate(new Date(`${m}-15T12:00:00`), { month: "long", year: "numeric" });
</script>

<div class="world" data-world-map>
  <h3>On the world map</h3>
  {#if error !== null}
    <p class="callout danger small-text" role="alert">{error}</p>
  {/if}
  {#if status?.downloading}
    {@const d = status.downloading}
    <p class="muted small-text" role="status">
      {cancelling ? "Cancelling…" : `Downloading the location data: ${formatDecimalSize(d.received)}${d.total === null ? "" : ` of ${formatDecimalSize(d.total)}`}`}
    </p>
    <progress value={d.total === null ? undefined : d.received} max={d.total ?? undefined} aria-label="Download progress"></progress>
    <button type="button" class="small" disabled={cancelling} onclick={() => void cancel()}>Cancel</button>
  {:else if status !== null && status.installed === null}
    <p class="muted small-text">
      Shows roughly in which cities the steps are. This needs location data from DB-IP (db-ip.com): a download of about 60 MB, 125 MB once
      unpacked. DB-IP sees your IP address when you download it. Your route is never sent to anyone to be located.
    </p>
    <button type="button" class="small" onclick={() => void download()}>Download location data</button>
  {/if}

  {#if status?.installed && world !== null}
    <div class="frame">
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <div
        class="map"
        class:dragging
        role="application"
        tabindex="0"
        aria-label="World map of the route. Arrow keys move it, plus and minus zoom, 0 shows the whole route."
        bind:clientWidth={width}
        bind:clientHeight={height}
        onwheel={wheel}
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={up}
        onkeydown={key}
      >
        <svg width={box.width} height={box.height} aria-hidden="true">
          {#each copies(view, box) as c (c)}
            {@const [x, y] = toPixels(view, box, [c * SIZE, 0])}
            <path class="land" d={world.land} transform="translate({x} {y}) scale({view.scale})" />
          {/each}
          {#each cities as c (`${c.text} ${c.at}`)}
            <circle class="city" cx={c.at[0]} cy={c.at[1]} r="1.5" />
            <text class="city" x={c.at[0] + 5} y={c.at[1] + 4}>{c.text}</text>
          {/each}
          {#each placed.spots as s, i (i)}
            <circle class="around" cx={at[i]?.[0]} cy={at[i]?.[1]} r={units(s.radiusKm, s.latitude) * view.scale} />
          {/each}
          <polyline class="way" points={at.filter((_, i) => placed.spots[i]?.kind !== "address").map((p) => p.join(",")).join(" ")} />
          {#each placed.spots as s, i (i)}
            {@const [x, y] = at[i] ?? [0, 0]}
            <g class={s.kind} data-spot={s.title}>
              <circle class="dot" cx={x} cy={y} r="6" />
              {#if labels[i]}
                {@const l = labels[i]}
                <text class="title" x={l.x} y={l.y - 2} text-anchor={l.anchor}>{s.title}</text>
                <text class="place" x={l.x} y={l.y + 11} text-anchor={l.anchor}>{s.place}</text>
              {/if}
            </g>
          {/each}
        </svg>
      </div>
      <div class="controls">
        <button type="button" class="small" aria-label="Zoom in" onclick={() => zoom(1.7)}>+</button>
        <button type="button" class="small" aria-label="Zoom out" onclick={() => zoom(1 / 1.7)}>−</button>
        <button type="button" class="small" disabled={moved === null} onclick={() => (moved = null)}>Reset</button>
      </div>
    </div>
    {#if route === null}
      <p class="muted small-text">Trace the route to see it here.</p>
    {:else}
      <ol class="visually-hidden" aria-label="Places on the route">
        {#each placed.spots as s, i (i)}
          <li>{s.title}: {s.place}{s.ms === null ? "" : `, ${formatMs(s.ms)}`}</li>
        {/each}
      </ol>
      <p class="muted small-text">
        The places are estimates, right to a city at best and sometimes wrong: the circles show roughly how far off they may be, and the lines are
        not where the cables run.
      </p>
      {#if placed.spots.some((s) => s.kind === "address")}
        <p class="muted small-text" data-address-note>
          <strong>Your public address</strong> is shown where your internet provider registered it. That can be far from where you are, above all with
          satellite or mobile internet; sotyware does not know where you are.
        </p>
      {/if}
      {#if placed.missing.length > 0}
        <ul class="muted small-text" data-missing>
          {#each placed.missing as m (m)}<li>{m}</li>{/each}
        </ul>
      {/if}
    {/if}
    <p class="muted small-text">Drag to move. Click the map, then use the mouse wheel to zoom (or hold Ctrl).</p>
    <div class="foot">
      <p class="muted small-text">
        <button type="button" class="link" onclick={() => void openSource()}>IP Geolocation by DB-IP</button>, {monthName(status.installed.month)}{status
          .installed.outdated
          ? ". Newer data may be out."
          : ""}
      </p>
      {#if status.downloading === null}
        <span class="actions">
          {#if status.installed.outdated}
            <button type="button" class="small" onclick={() => void download()}>Update location data</button>
          {/if}
          <button type="button" class="small" onclick={() => void remove()}>Delete location data ({formatDecimalSize(status.installed.bytes)})</button>
        </span>
      {/if}
    </div>
  {/if}
</div>

<style>
  .world {
    margin-top: var(--space-4);
    padding-top: var(--space-3);
    border-top: 1px solid var(--border);
  }

  h3 {
    margin: 0 0 var(--space-2);
    font-size: var(--text-sm);
  }

  progress {
    display: block;
    width: 100%;
    margin: var(--space-2) 0;
  }

  .world > button {
    margin-top: var(--space-2);
  }

  .frame {
    position: relative;
    margin: var(--space-2) 0;
  }

  .map {
    height: 26rem;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg);
    cursor: grab;
    touch-action: none;
    user-select: none;
    -webkit-user-select: none;
  }

  .map.dragging {
    cursor: grabbing;
  }

  svg {
    display: block;
  }

  .land {
    fill: var(--surface-2);
    stroke: var(--border-strong);
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }

  text {
    font-size: 11px;
    fill: var(--text-muted);
  }

  circle.city {
    fill: var(--text-subtle);
  }

  .around {
    fill: var(--accent-soft);
    stroke: var(--info-border);
  }

  .way {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
    stroke-linejoin: round;
  }

  .dot {
    fill: var(--accent);
    stroke: var(--surface);
    stroke-width: 2;
  }

  .address .dot {
    fill: var(--text-muted);
  }

  .site .dot {
    fill: var(--chart-2);
  }

  .title,
  .place {
    fill: var(--text);
    stroke: var(--bg);
    stroke-width: 3;
    paint-order: stroke;
  }

  .title {
    font-size: 12px;
    font-weight: var(--weight-semibold);
  }

  .controls {
    position: absolute;
    top: var(--space-2);
    right: var(--space-2);
    display: flex;
    gap: var(--space-1);
  }

  ul {
    margin: var(--space-2) 0;
    padding-left: var(--space-4);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .actions {
    display: flex;
    gap: var(--space-2);
  }
</style>
