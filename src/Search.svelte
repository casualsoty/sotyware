<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { Target } from "./navigation";
  import { search, type SearchEntry } from "./search";

  // The sidebar's search: a field, and while something is typed the results
  // in place of the sections (Sidebar.svelte hides them). The keyboard
  // stays in the field: arrows choose, Enter opens, Escape clears.

  interface Props {
    query: string;
    entries: SearchEntry[];
    onopen: (target: Target) => void;
    /** "⌘" or "Ctrl+", for the shortcut's hint. */
    mod: string;
  }

  let { query = $bindable(), entries, onopen, mod }: Props = $props();

  let input: HTMLInputElement | undefined = $state();
  let list: HTMLElement | undefined = $state();
  let chosen = $state(0);

  const searching = $derived(query.trim() !== "");
  const results = $derived(search(entries, query));
  const active = $derived(Math.min(chosen, results.length - 1));

  export function focus(): void {
    input?.focus();
    input?.select();
  }

  function open(entry: SearchEntry): void {
    query = "";
    chosen = 0;
    onopen(entry.target);
  }

  function choose(i: number): void {
    chosen = i;
    list?.children[i]?.scrollIntoView?.({ block: "nearest" });
  }

  function onkeydown(event: KeyboardEvent): void {
    // Keys that belong to an input method's composition are not ours.
    if (event.isComposing || !searching) {
      return;
    }
    const n = results.length;
    if (event.key === "Escape") {
      query = "";
      chosen = 0;
    } else if (event.key === "ArrowDown" && n > 0) {
      choose((active + 1) % n);
    } else if (event.key === "ArrowUp" && n > 0) {
      choose((active - 1 + n) % n);
    } else if (event.key === "Enter") {
      const entry = results[active];
      if (entry) {
        open(entry);
      }
    } else {
      return;
    }
    event.preventDefault();
    // Escape clears the field before it closes a narrow window's sidebar.
    event.stopPropagation();
  }
</script>

<div class="search" role="search">
  <span class="glass" aria-hidden="true"><Icon name="search" size={14} /></span>
  <input
    bind:this={input}
    bind:value={query}
    type="search"
    role="combobox"
    aria-label="Search sotyware"
    aria-autocomplete="list"
    aria-expanded={searching}
    aria-controls="search-results"
    aria-activedescendant={searching && results.length > 0 ? `search-result-${active}` : undefined}
    placeholder="Search"
    title="Search features, settings and storage accounts ({mod}K)"
    autocomplete="off"
    spellcheck="false"
    oninput={() => (chosen = 0)}
    {onkeydown}
  />
  {#if query === ""}<kbd aria-hidden="true">{mod}K</kbd>{/if}
</div>

{#if searching}
  <div class="results">
    <p class="visually-hidden" role="status">{results.length} result{results.length === 1 ? "" : "s"}</p>
    <ul id="search-results" role="listbox" aria-label="Search results" bind:this={list}>
      {#each results as r, i (r.id)}
        <!-- The keyboard is the field's (aria-activedescendant). -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="search-result-{i}"
          role="option"
          aria-selected={i === active}
          aria-label="{r.title}, {r.where}"
          data-search-result={r.id}
          onpointermove={() => (chosen = i)}
          onclick={() => open(r)}
        >
          <Icon name={r.icon} />
          <div class="text">
            <p class="title">{r.title}</p>
            <p class="where">{r.where}</p>
          </div>
        </li>
      {/each}
    </ul>
    {#if results.length === 0}
      <p class="nothing">Nothing found for “{query.trim()}”.</p>
    {/if}
  </div>
{/if}

<style>
  .search {
    position: relative;
    flex: none;
    margin-bottom: var(--space-2);
  }

  .glass {
    position: absolute;
    left: var(--space-2);
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    color: var(--text-subtle);
    pointer-events: none;
  }

  .search input {
    width: 100%;
    padding-left: var(--space-8);
    padding-right: var(--space-2);
  }

  .search kbd {
    position: absolute;
    right: var(--space-2);
    top: 50%;
    transform: translateY(-50%);
    pointer-events: none;
  }

  .results {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-1) var(--space-2);
    color: var(--text-muted);
    border-radius: var(--radius-md);
    cursor: pointer;
  }

  li[aria-selected="true"] {
    color: var(--text);
    background: var(--surface-3);
  }

  .text {
    min-width: 0;
  }

  .text p {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .title {
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
  }

  .where {
    font-size: var(--text-xs);
    color: var(--text-subtle);
  }

  .nothing {
    margin: 0;
    padding: var(--space-1) var(--space-2);
    font-size: var(--text-sm);
    color: var(--text-subtle);
    overflow-wrap: anywhere;
  }
</style>
