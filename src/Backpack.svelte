<script lang="ts">
  import { onMount, tick } from "svelte";
  import { backpackContents, COLUMNS, dropAction, moveInBackpack, slotCount, slotFrom, type BackpackContents, type Stack } from "./backpack";
  import CoinSprite from "./CoinSprite.svelte";
  import { formatCount } from "./format";
  import Icon from "./Icon.svelte";

  // The Backpack page (ADR-074): a grid of slots with what the user has
  // collected in sotyware; for now only Coins. Rust keeps the arrangement
  // (src-tauri/src/backpack.rs) and checks every move: the page only says
  // from which slot to which, and how many.
  //
  // A stack is dragged with the mouse (pointer events: Tauri takes HTML
  // drag and drop for dropped files) onto another slot: the whole stack
  // moves, merges with the same item or swaps with another. Alt held on
  // release asks how many to move. The keyboard does the same: Enter picks
  // a stack up, the arrow keys choose a slot, Enter puts it down (Alt+Enter
  // asks how many), Escape puts it back.
  //
  // Coins are the 3D coin (ADR-075), at rest in their slot: a stack picked
  // up rises (lift, then held while it is carried; dragged, without a
  // shadow) and one put down lands in its slot (drop), its shadow fading in.

  interface Props {
    /** The Coins shown in the sidebar: when they change, the slots are
     * read again. */
    balance: number | null;
  }

  let { balance }: Props = $props();

  let contents = $state<BackpackContents | null>(null);
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  /** Read out to screen readers: what the keyboard just did. */
  let announcement = $state("");
  /** The slot that has the keyboard (roving tab stop). */
  let focused = $state(0);
  /** The slot picked up with the keyboard, if any. */
  let held = $state<number | null>(null);
  /** The stack the mouse holds: from which slot, and where the pointer is. */
  let drag = $state<{ from: number; pointer: number; startX: number; startY: number; x: number; y: number; active: boolean; over: number | null } | null>(null);
  let tooltip = $state<{ slot: number; x: number; y: number; below: boolean } | null>(null);
  /** Asking how many to move (Alt held on release). */
  let prompt = $state<{ from: number; to: number; max: number; x: number; y: number } | null>(null);
  /** How many the question proposes, as typed (null while the field is empty). */
  let promptValue = $state<number | null>(null);
  let grid: HTMLElement | undefined = $state();
  let promptInput: HTMLInputElement | undefined = $state();
  /** Only the answer to the last request is shown. */
  let seq = 0;
  /** The slot a stack was last put down in, to play its landing once. */
  let landed = $state<{ slot: number; key: number } | null>(null);
  let landings = 0;

  /** How far the pointer moves before a press becomes a drag. */
  const DRAG_THRESHOLD = 4;
  /** Width of a coin in a slot (its frame and shadow are larger). */
  const COIN_SIZE = 36;

  const slots = $derived(contents?.slots ?? []);
  const empty = $derived(contents !== null && slots.every((s) => s === null));
  const where = $derived(contents?.linked ? "Kept with your sotyware account" : "Kept on this computer");

  async function refresh(): Promise<void> {
    const mine = ++seq;
    try {
      const next = await backpackContents();
      if (mine === seq) {
        contents = next;
        loadError = null;
      }
    } catch (e) {
      if (mine === seq) {
        loadError = `The backpack could not be read: ${e instanceof Error ? e.message : String(e)}`;
      }
    }
  }

  async function move(from: number, to: number, count: number | null): Promise<void> {
    actionError = null;
    const mine = ++seq;
    try {
      const next = await moveInBackpack(from, to, count);
      if (mine === seq) {
        contents = next;
        land(to);
      }
    } catch (e) {
      actionError = `That could not be moved: ${e instanceof Error ? e.message : String(e)}`;
      await refresh();
    }
  }

  function land(slot: number): void {
    landings += 1;
    landed = { slot, key: landings };
  }

  function landingDone(key: number): void {
    if (landed?.key === key) {
      landed = null;
    }
  }

  function label(stack: Stack): string {
    return `${formatCount(stack.count)} ${stack.name}`;
  }

  /** Drops the stack from slot `from` on slot `to`, as the user chose. */
  async function drop(from: number, to: number, alt: boolean): Promise<void> {
    const action = dropAction(slots, from, to, alt);
    switch (action.kind) {
      case "none":
        return;
      case "refused":
        actionError = action.reason;
        return;
      case "move": {
        const stack = slots[from];
        await move(from, to, null);
        if (stack) {
          announcement = `Moved ${label(stack)} to slot ${to + 1}.`;
        }
        return;
      }
      case "ask":
        await ask(from, to, action.max);
        return;
    }
  }

  async function ask(from: number, to: number, max: number): Promise<void> {
    const rect = slotElement(to)?.getBoundingClientRect();
    const x = rect ? rect.left + rect.width / 2 : window.innerWidth / 2;
    const y = rect ? rect.bottom + 6 : window.innerHeight / 2;
    promptValue = Math.max(1, Math.floor(max / 2));
    prompt = { from, to, max, x, y };
    tooltip = null;
    await tick();
    promptInput?.focus();
    promptInput?.select();
  }

  async function confirmPrompt(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (prompt === null) {
      return;
    }
    const { from, to, max } = prompt;
    const value = promptValue;
    if (value === null || !Number.isSafeInteger(value) || value < 1 || value > max) {
      return;
    }
    closePrompt();
    const stack = slots[from];
    await move(from, to, value);
    if (stack) {
      announcement = `Moved ${formatCount(value)} ${stack.name} to slot ${to + 1}.`;
    }
  }

  function closePrompt(): void {
    const to = prompt?.to;
    prompt = null;
    if (to !== undefined) {
      focusSlot(to);
    }
  }

  function slotElement(i: number): HTMLElement | null {
    return grid?.querySelector<HTMLElement>(`[data-slot="${i}"]`) ?? null;
  }

  function focusSlot(i: number): void {
    focused = i;
    void tick().then(() => slotElement(i)?.focus());
  }

  /** The slot under a point of the window, if any. */
  function slotAt(x: number, y: number): number | null {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-slot]");
    if (!el || !grid?.contains(el)) {
      return null;
    }
    const i = Number(el.dataset.slot);
    return Number.isInteger(i) ? i : null;
  }

  function onpointerdown(event: PointerEvent, i: number): void {
    if (event.button !== 0 || slots[i] == null || prompt !== null) {
      return;
    }
    event.preventDefault();
    (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId);
    focused = i;
    held = null;
    tooltip = null;
    drag = { from: i, pointer: event.pointerId, startX: event.clientX, startY: event.clientY, x: event.clientX, y: event.clientY, active: false, over: null };
  }

  function onpointermove(event: PointerEvent): void {
    if (drag === null || event.pointerId !== drag.pointer) {
      return;
    }
    const far = Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) > DRAG_THRESHOLD;
    drag = { ...drag, x: event.clientX, y: event.clientY, active: drag.active || far, over: slotAt(event.clientX, event.clientY) };
  }

  function onpointerup(event: PointerEvent): void {
    if (drag === null || event.pointerId !== drag.pointer) {
      return;
    }
    const { from, active } = drag;
    drag = null;
    if (!active) {
      return;
    }
    const to = slotAt(event.clientX, event.clientY);
    if (to !== null) {
      focused = to;
      void drop(from, to, event.altKey);
    }
  }

  function onpointercancel(): void {
    drag = null;
  }

  function onkeydown(event: KeyboardEvent, i: number): void {
    if (event.key === "Escape") {
      if (drag !== null) {
        drag = null;
        event.preventDefault();
      } else if (held !== null) {
        announcement = "Put back.";
        land(held);
        held = null;
        event.preventDefault();
      }
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      if (held === null) {
        const stack = slots[i];
        if (stack) {
          held = i;
          announcement = `Picked up ${label(stack)}. Choose a slot with the arrow keys and press Enter, or Alt+Enter to move part of it.`;
        }
      } else {
        const from = held;
        held = null;
        void drop(from, i, event.altKey);
      }
      return;
    }
    const next = slotFrom(i, event.key);
    if (next !== i) {
      event.preventDefault();
      focusSlot(next);
    }
  }

  function showTooltip(i: number): void {
    const el = slotElement(i);
    if (drag?.active || prompt !== null || slots[i] == null || !el) {
      tooltip = null;
      return;
    }
    const rect = el.getBoundingClientRect();
    // Below the slot, or above it near the bottom of the window.
    const below = rect.bottom + 140 < window.innerHeight;
    tooltip = { slot: i, x: rect.left + rect.width / 2, y: below ? rect.bottom + 8 : rect.top - 8, below };
  }

  function hideTooltip(i: number): void {
    if (tooltip?.slot === i) {
      tooltip = null;
    }
  }

  function slotName(i: number, stack: Stack | null): string {
    const what = stack === null ? "empty" : label(stack);
    return `Slot ${i + 1}, ${what}${held === i ? ", picked up" : ""}`;
  }

  $effect(() => {
    // Read again whenever the Coins change (a coin collected, a sync,
    // signing in or out).
    void balance;
    void refresh();
  });

  onMount(() => {
    const onwindowkey = (e: KeyboardEvent): void => {
      if (e.key === "Escape" && drag !== null) {
        drag = null;
      }
    };
    window.addEventListener("keydown", onwindowkey);
    return () => window.removeEventListener("keydown", onwindowkey);
  });
</script>

{#snippet picture(stack: Stack, size: number, motion: "rest" | "lift" | "carried" | "drop", key = 0)}
  {#if stack.item === "coins"}
    {#if motion === "drop"}
      {#key key}
        <CoinSprite {size} animation="drop" shadow="fade-in" onend={() => landingDone(key)} />
      {/key}
    {:else if motion === "lift" || motion === "carried"}
      <!-- Carried over the page, a coin casts no shadow on it. -->
      <CoinSprite {size} animation="lift" then="held" shadow={motion === "carried" ? "off" : "on"} />
    {:else}
      <CoinSprite {size} animation="hover" still />
    {/if}
  {:else}
    <span class="unknown" aria-hidden="true"><Icon name="info" size={Math.round(size * 0.7)} /></span>
  {/if}
{/snippet}

<div class="page backpack">
  <header class="page-header">
    <div class="titles">
      <h1>Backpack</h1>
      <p class="lede">What you have collected in sotyware. Drag a stack to another slot; hold Alt as you let go to move only part of it.</p>
    </div>
  </header>

  {#if loadError !== null}
    <p class="callout danger" role="alert">{loadError}</p>
  {/if}
  {#if contents?.storageError}
    <p class="callout warning" role="alert">Nothing can be moved now: {contents.storageError}</p>
  {/if}
  {#if actionError !== null}
    <p class="callout danger" role="alert">{actionError}</p>
  {/if}

  {#if contents === null}
    {#if loadError === null}
      <p class="muted" role="status">Loading…</p>
    {/if}
  {:else}
    <section class="card slots" aria-labelledby="backpack-slots">
      <h2 id="backpack-slots" class="section-title">Slots</h2>
      {#if empty}
        <p class="muted small-text empty-note">Nothing collected yet. Coins you collect on the dashboard appear here.</p>
      {/if}
      <ul class="grid" style:--columns={COLUMNS} bind:this={grid} class:dragging={drag?.active}>
        {#each slots as stack, i (i)}
          <li>
            <button
              type="button"
              class="slot"
              class:filled={stack !== null}
              class:held={held === i}
              class:source={drag?.active && drag.from === i}
              class:over={drag?.active && drag.over === i && drag.from !== i}
              data-slot={i}
              data-item={stack?.item}
              data-count={stack?.count}
              tabindex={focused === i ? 0 : -1}
              aria-label={slotName(i, stack)}
              aria-describedby={tooltip?.slot === i ? "backpack-tooltip" : undefined}
              onpointerdown={(e) => onpointerdown(e, i)}
              {onpointermove}
              {onpointerup}
              {onpointercancel}
              onkeydown={(e) => onkeydown(e, i)}
              onfocus={() => {
                focused = i;
                showTooltip(i);
              }}
              onblur={() => hideTooltip(i)}
              onpointerenter={() => showTooltip(i)}
              onpointerleave={() => hideTooltip(i)}
            >
              {#if stack !== null}
                {@render picture(
                  stack,
                  COIN_SIZE,
                  held === i ? "lift" : landed?.slot === i ? "drop" : "rest",
                  landed?.slot === i ? landed.key : 0,
                )}
                <span class="count" aria-hidden="true">{slotCount(stack.count)}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <p class="visually-hidden" role="status">{announcement}</p>
</div>

{#if tooltip !== null && slots[tooltip.slot]}
  {@const stack = slots[tooltip.slot]!}
  <div id="backpack-tooltip" class="tooltip" class:above={!tooltip.below} role="tooltip" style:left="{tooltip.x}px" style:top="{tooltip.y}px">
    <p class="tt-name">{stack.name}</p>
    <p class="tt-count">
      {formatCount(stack.count)} in this slot{#if stack.total > stack.count}, {formatCount(stack.total)} in the backpack{/if}
    </p>
    <p class="tt-description">{stack.description}</p>
    {#if stack.item === "coins"}
      <p class="tt-where">{where}</p>
    {/if}
  </div>
{/if}

{#if drag?.active && slots[drag.from]}
  {@const stack = slots[drag.from]!}
  <div class="ghost-stack" aria-hidden="true" style:left="{drag.x}px" style:top="{drag.y}px">
    {@render picture(stack, COIN_SIZE, "carried")}
    <span class="count">{slotCount(stack.count)}</span>
  </div>
{/if}

{#if prompt !== null}
  {@const stack = slots[prompt.from]}
  <!-- Not a modal: a small question next to the slot. Escape or a click
       outside cancels. -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="prompt-scrim" onclick={closePrompt}></div>
  <div
    class="prompt"
    role="dialog"
    tabindex="-1"
    aria-labelledby="backpack-prompt-title"
    style:left="{prompt.x}px"
    style:top="{prompt.y}px"
    onkeydown={(e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closePrompt();
      }
    }}
  >
    <form onsubmit={(e) => void confirmPrompt(e)}>
    <label id="backpack-prompt-title" for="backpack-prompt-count">How many {stack?.name ?? "items"} to move?</label>
    <div class="prompt-row">
      <input
        id="backpack-prompt-count"
        type="number"
        min="1"
        max={prompt.max}
        step="1"
        required
        bind:value={promptValue}
        bind:this={promptInput}
      />
      <span class="muted small-text">of {formatCount(prompt.max)}</span>
    </div>
    <div class="prompt-actions">
      <button type="button" class="small ghost" onclick={closePrompt}>Cancel</button>
      <button type="submit" class="small primary">Move</button>
    </div>
    </form>
  </div>
{/if}

<style>
  .section-title {
    margin-bottom: var(--space-3);
  }

  /* The card is as wide as its grid of slots, not the page, so its border
     sits evenly around them. */
  .slots {
    width: fit-content;
    max-width: 100%;
    /* Below the slots' smallest size the grid scrolls instead of cropping. */
    overflow-x: auto;
  }

  /* Wraps within the grid's width instead of widening the card. */
  .empty-note {
    width: 0;
    min-width: 100%;
  }

  .grid {
    --slot: 64px;
    /* Room for the longest count beside its insets. */
    --slot-min: 56px;
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(var(--slot-min), var(--slot)));
    gap: var(--space-2);
  }

  .grid li {
    display: contents;
  }

  .slot {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    aspect-ratio: 1;
    width: 100%;
    min-width: 0;
    height: auto;
    padding: 0;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 0;
    box-shadow: inset 0 1px 2px rgb(0 0 0 / 6%);
    touch-action: none;
    user-select: none;
    transition:
      background-color var(--dur-fast) var(--ease),
      border-color var(--dur-fast) var(--ease);
  }

  .slot.filled {
    cursor: grab;
  }

  .slot:hover:not(:disabled) {
    background: var(--surface-3);
  }

  .dragging,
  .dragging .slot {
    cursor: grabbing;
  }

  .slot.source > :global(*) {
    opacity: 0.35;
  }

  .slot.over,
  .slot.held {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .slot.held {
    border-style: dashed;
  }

  .slot:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  /* Kept clear of the slot's border (and of the ghost's); line-height 1
     puts the digits where the offsets say. The longest count ("999.9K")
     fits the narrowest slot, so it is never cut. */
  .count {
    position: absolute;
    right: 6px;
    bottom: 5px;
    white-space: nowrap;
    line-height: 1;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
    color: var(--text);
    text-shadow:
      0 0 2px var(--surface),
      0 0 2px var(--surface);
    pointer-events: none;
  }

  .unknown {
    display: inline-flex;
    color: var(--text-subtle);
  }

  .ghost-stack {
    position: fixed;
    z-index: var(--z-toast);
    width: 56px;
    height: 56px;
    display: flex;
    align-items: center;
    justify-content: center;
    transform: translate(-50%, -50%);
    background: var(--surface-raised);
    border: 1px solid var(--border-strong);
    border-radius: 0;
    box-shadow: var(--shadow-md);
    pointer-events: none;
  }

  .tooltip {
    position: fixed;
    z-index: var(--z-menu);
    width: max-content;
    max-width: 16rem;
    padding: var(--space-2) var(--space-3);
    transform: translateX(-50%);
    font-size: var(--text-sm);
    background: var(--surface-raised);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-md);
    pointer-events: none;
  }

  .tooltip.above {
    transform: translate(-50%, -100%);
  }

  .tooltip p {
    margin: 0;
  }

  .tt-name {
    font-weight: var(--weight-semibold);
  }

  .tt-count {
    font-variant-numeric: tabular-nums;
  }

  .tt-description,
  .tt-where {
    margin-top: var(--space-1) !important;
    color: var(--text-muted);
  }

  .tt-where {
    font-size: var(--text-xs);
  }

  .prompt-scrim {
    position: fixed;
    inset: 0;
    z-index: calc(var(--z-dialog) - 1);
  }

  .prompt {
    position: fixed;
    z-index: var(--z-dialog);
    width: 15rem;
    padding: var(--space-3);
    transform: translateX(-50%);
    font-size: var(--text-sm);
    background: var(--surface-raised);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
  }

  .prompt form {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .prompt label {
    font-weight: var(--weight-medium);
  }

  .prompt-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .prompt-row input {
    flex: 1;
    min-width: 0;
  }

  .prompt-actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-1);
  }
</style>
