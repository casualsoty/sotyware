<script lang="ts" module>
  // Kept while sotyware runs, so coming back to the page shows the note
  // and the view left.
  let lastShown: string | null = null;
  let lastPreview = false;

  /** Forgets the note and view left (tests start each from the first note). */
  export function forgetShown(): void {
    lastShown = null;
    lastPreview = false;
  }
</script>

<script lang="ts">
  import { onMount, tick } from "svelte";
  import { formatDateTime } from "./format";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";
  import NoteView from "./NoteView.svelte";
  import { Autosave, type Recovery, type SaveState } from "./noteAutosave";
  import { applyEdit as applyTo, editorKey, emojiEdit, formatEdit, FORMATS, type FormatKind } from "./noteEditing";
  import { EMOJI_ROWS, type Emoji } from "./noteEmoji";
  import { lineRange, searchNotes, taskProgress, toggleTask, type Edit } from "./noteMarkdown";
  import {
    BODY_MAX,
    createNote,
    deleteNote,
    duplicateNote,
    listNotes,
    moveNote,
    openNoteLink,
    OverlayError,
    saveNote,
    setNotePinned,
    TITLE_MAX,
    type Note,
    type NoteOrder,
  } from "./notesOverlay";
  import type { OverlayModel } from "./overlayModel.svelte";

  // The dashboard's Notes page: the gaming notes overlay's notes
  // (ADR-052, notes.sqlite3), read and edited here with the same
  // Markdown, formatting and autosave as in the overlay, whether or not
  // the overlay runs. Notes are Rust's; a change made in the overlay (or
  // by its shortcut) bumps `dashboardNotesSeq` in the status, and this
  // page then reads the notes again, keeping what it has not saved yet.
  // Which note the overlay shows stays the overlay's own choice.

  interface Props {
    overlay: OverlayModel;
    /** Opens Settings › Notes overlay. */
    onopensettings: () => void;
  }

  let { overlay, onopensettings }: Props = $props();

  let notes = $state<Note[]>([]);
  let activeId = $state<string | null>(null);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let preview = $state(lastPreview);
  let emojiOpen = $state(false);
  let query = $state("");
  let confirming = $state<Note | null>(null);
  let saveStates = $state<Record<string, SaveState>>({});

  let titleInput: HTMLInputElement | undefined = $state();
  let editor: HTMLTextAreaElement | undefined = $state();

  const active = $derived(notes.find((n) => n.id === activeId) ?? null);
  const activeIndex = $derived(notes.findIndex((n) => n.id === activeId));
  const hits = $derived(query.trim() === "" ? null : searchNotes(notes, query));
  const shown = $derived(hits === null ? notes.map((n) => ({ id: n.id, snippet: firstLine(n.body) })) : hits.map((h) => ({ id: h.id, snippet: h.snippet })));
  const progress = $derived(active === null ? { done: 0, total: 0 } : taskProgress(active.body));
  const saving = $derived(active === null ? "saved" : (saveStates[active.id] ?? "saved"));
  const storageError = $derived(overlay.status?.storageError ?? null);
  const overlayOff = $derived(overlay.status !== null && !overlay.status.running);

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function titleOf(n: Note): string {
    return n.title.trim() === "" ? "Untitled" : n.title.trim();
  }

  function firstLine(body: string): string {
    const line = body.split("\n").find((l) => l.trim() !== "") ?? "";
    return line.replace(/^\s*(?:#+|[-*+]\s+\[[ xX]\]|[-*+]|\d+[.)])\s*/, "").slice(0, 120);
  }

  // ---------------------------------------------------------- autosave

  const autosave = new Autosave({
    read: (id) => {
      const n = notes.find((x) => x.id === id);
      return n === undefined ? null : { title: n.title, body: n.body, revision: n.revision };
    },
    send: (id, title, body, revision) => saveNote(id, title, body, revision),
    saved: (id, revision) => {
      const n = notes.find((x) => x.id === id);
      if (n !== undefined) {
        n.revision = revision;
        n.updatedMs = Date.now();
      }
    },
    failed: (id, e) => recover(id, e),
    onstate: (id, s) => {
      saveStates[id] = s;
    },
  });

  /** After a failed save: Rust's revision after a conflict (what the user
   * typed here wins, also over a change made meanwhile in the overlay),
   * nothing for a note deleted meanwhile, a message otherwise. */
  async function recover(id: string, e: unknown): Promise<Recovery> {
    if (e instanceof OverlayError && e.kind === "not-found") {
      return "drop";
    }
    if (e instanceof OverlayError && e.kind === "conflict") {
      try {
        const list = await listNotes();
        const theirs = list.notes.find((n) => n.id === id);
        const mine = notes.find((n) => n.id === id);
        if (theirs === undefined || mine === undefined) {
          return "drop";
        }
        mine.revision = theirs.revision;
        return "retry";
      } catch (err) {
        error = `Not saved: ${message(err)}`;
        return "later";
      }
    }
    error = `Not saved: ${message(e)}`;
    return e instanceof OverlayError && e.kind === "invalid-input" ? "wait" : "later";
  }

  function flushAll(): void {
    void autosave.flushAll();
  }

  // ---------------------------------------------------- following Rust

  /** The status's `dashboardNotesSeq` when the notes were last read. */
  let seenSeq: number | null = null;
  let following: Promise<void> = Promise.resolve();

  $effect(() => {
    const seq = overlay.status?.dashboardNotesSeq;
    if (seq === undefined || !loaded) {
      return;
    }
    if (seenSeq === null) {
      seenSeq = seq;
    } else if (seq !== seenSeq) {
      seenSeq = seq;
      following = following.then(reload);
    }
  });

  /** Reads the notes again, keeping text not saved yet. */
  async function reload(): Promise<void> {
    try {
      const list = await listNotes();
      notes = list.notes.map((n) => {
        const mine = notes.find((x) => x.id === n.id);
        return mine !== undefined && autosave.pending(n.id) ? { ...n, title: mine.title, body: mine.body } : n;
      });
      if (!notes.some((n) => n.id === activeId)) {
        show(notes[0]?.id ?? null);
      }
    } catch (e) {
      error = message(e);
    }
  }

  // ------------------------------------------------------------- notes

  function show(id: string | null): void {
    if (activeId !== null && activeId !== id) {
      void autosave.flush(activeId);
    }
    if (activeId !== id) {
      emojiOpen = false;
    }
    activeId = id;
    lastShown = id;
  }

  async function newNote(): Promise<void> {
    query = "";
    try {
      const n = await createNote();
      notes = [...notes, n];
      show(n.id);
      setPreview(false);
      await tick();
      titleInput?.focus();
      titleInput?.select();
    } catch (e) {
      error = message(e);
    }
  }

  function applyOrder(order: NoteOrder[]): void {
    const index = new Map(order.map((o, i) => [o.id, i]));
    for (const n of notes) {
      const o = order.find((x) => x.id === n.id);
      if (o !== undefined) {
        n.pinned = o.pinned;
        n.position = o.position;
      }
    }
    notes = [...notes].sort((a, b) => (index.get(a.id) ?? 0) - (index.get(b.id) ?? 0));
  }

  async function pin(n: Note): Promise<void> {
    try {
      applyOrder(await setNotePinned(n.id, !n.pinned));
    } catch (e) {
      error = message(e);
    }
  }

  async function move(n: Note, index: number): Promise<void> {
    try {
      applyOrder(await moveNote(n.id, Math.max(0, index)));
    } catch (e) {
      error = message(e);
    }
  }

  async function duplicate(n: Note): Promise<void> {
    try {
      // The copy is made from the database: what was typed goes there first.
      await autosave.flush(n.id);
      const { note, order } = await duplicateNote(n.id);
      notes = [...notes, note];
      applyOrder(order);
      show(note.id);
    } catch (e) {
      error = message(e);
    }
  }

  async function remove(n: Note): Promise<void> {
    confirming = null;
    autosave.forget(n.id);
    const at = notes.findIndex((x) => x.id === n.id);
    try {
      await deleteNote(n.id);
      notes = notes.filter((x) => x.id !== n.id);
      show(notes[Math.min(at, notes.length - 1)]?.id ?? null);
    } catch (e) {
      error = message(e);
    }
  }

  function edited(): void {
    if (active !== null) {
      autosave.changed(active.id);
    }
  }

  function toggled(line: number): void {
    if (active === null) {
      return;
    }
    active.body = toggleTask(active.body, line);
    edited();
    // A tick is worth keeping at once.
    void autosave.flush(active.id);
  }

  async function followLink(href: string): Promise<void> {
    if (active === null) {
      return;
    }
    try {
      await autosave.flush(active.id);
      await openNoteLink(active.id, href);
    } catch (e) {
      error = message(e);
    }
  }

  // ------------------------------------------------------------ editor

  function setPreview(on: boolean): void {
    preview = on;
    lastPreview = on;
    emojiOpen = false;
  }

  /** From the preview: edit at the end of `line` (or of the note). */
  async function editAt(line: number | null): Promise<void> {
    setPreview(false);
    await tick();
    if (editor === undefined) {
      return;
    }
    editor.focus();
    const at = line === null ? editor.value.length : lineRange(editor.value, line).end;
    editor.setSelectionRange(at, at);
  }

  function applyEdit(edit: Edit): void {
    if (editor === undefined || active === null) {
      return;
    }
    active.body = applyTo(editor, edit);
    edited();
  }

  function format(kind: FormatKind): void {
    if (editor !== undefined) {
      applyEdit(formatEdit(editor, kind));
    }
  }

  function insertEmoji(emoji: Emoji): void {
    if (editor !== undefined) {
      applyEdit(emojiEdit(editor, emoji));
    }
  }

  function onEditorKey(e: KeyboardEvent): void {
    if (editor === undefined) {
      return;
    }
    const k = editorKey(e, editor);
    if (k === null) {
      return;
    }
    if (k.kind === "escape") {
      // Only the emoji menu closes; Escape is otherwise the browser's.
      if (emojiOpen) {
        e.preventDefault();
        emojiOpen = false;
      }
      return;
    }
    e.preventDefault();
    if (k.kind === "format") {
      format(k.format);
    } else {
      applyEdit(k.edit);
    }
  }

  function onTitleKey(e: KeyboardEvent): void {
    if (e.key === "Enter") {
      e.preventDefault();
      void editAt(null);
    }
  }

  onMount(() => {
    // Changes after this are read again; the list below has the ones before.
    seenSeq = overlay.status?.dashboardNotesSeq ?? null;
    void (async () => {
      try {
        const list = await listNotes();
        notes = list.notes;
        const first = notes.find((n) => n.id === lastShown) ?? notes[0] ?? null;
        activeId = first?.id ?? null;
      } catch (e) {
        error = message(e);
      }
      loaded = true;
    })();
    const hidden = (): void => {
      if (document.hidden) {
        flushAll();
      }
    };
    window.addEventListener("blur", flushAll);
    window.addEventListener("pagehide", flushAll);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.removeEventListener("blur", flushAll);
      window.removeEventListener("pagehide", flushAll);
      document.removeEventListener("visibilitychange", hidden);
      flushAll();
    };
  });
</script>

<div class="page wide notes-page">
  <header class="page-header">
    <div class="titles">
      <h1>Notes</h1>
      <p class="lede">
        Write notes in Markdown, with checklists and links. They are the gaming notes overlay's notes: what you change here shows
        in the overlay at once, and the other way round.
      </p>
    </div>
    <button type="button" class="primary" onclick={() => void newNote()}><Icon name="plus" size={15} />New note</button>
  </header>

  {#if error !== null}
    <div class="callout danger notes-alert" role="alert">
      <p>{error}</p>
      <button type="button" class="ghost icon small" aria-label="Dismiss" onclick={() => (error = null)}><Icon name="close" size={14} /></button>
    </div>
  {/if}
  {#if storageError !== null}
    <p class="callout danger" role="alert">The notes cannot be saved: {storageError}</p>
  {/if}
  {#if overlayOff}
    <p class="callout neutral overlay-off">
      <span>The overlay is off; the notes are kept and can be edited here either way.</span>
      <button type="button" class="small" onclick={onopensettings}>Overlay settings</button>
    </p>
  {/if}

  {#if !loaded}
    <p class="muted" role="status">Loading…</p>
  {:else if notes.length === 0}
    <div class="card empty">
      <span class="empty-icon" aria-hidden="true"><Icon name="note" size={24} /></span>
      <p>No notes yet.</p>
      <p class="muted">Checklists, routes, boss strategies: anything you want to keep at hand.</p>
      <button type="button" class="primary" onclick={() => void newNote()}><Icon name="plus" size={15} />New note</button>
    </div>
  {:else}
    <div class="layout">
      <nav class="list card" aria-label="Notes">
        <input type="search" class="search" bind:value={query} placeholder="Search notes" aria-label="Search notes" />
        <ul>
          {#each shown as item (item.id)}
            {@const n = notes.find((x) => x.id === item.id)}
            {#if n !== undefined}
              <li>
                <button
                  type="button"
                  class="item"
                  data-note={n.id}
                  aria-current={n.id === activeId ? "true" : undefined}
                  onclick={() => show(n.id)}
                >
                  <p class="item-title">
                    {#if n.pinned}<span class="pin" aria-hidden="true"><Icon name="pin" size={12} /></span><span class="visually-hidden"
                        >{"Pinned: "}</span
                      >{/if}{titleOf(n)}
                  </p>
                  {#if item.snippet !== ""}<p class="item-snippet">{item.snippet}</p>{/if}
                </button>
              </li>
            {/if}
          {:else}
            <li class="none">No note matches “{query.trim()}”.</li>
          {/each}
        </ul>
      </nav>

      {#if active !== null}
        {@const n = active}
        <section class="editor-card card" aria-label="Note">
          <div class="head">
            <input
              bind:this={titleInput}
              class="title"
              type="text"
              value={n.title}
              maxlength={TITLE_MAX}
              placeholder="Untitled"
              aria-label="Note title"
              oninput={(e) => {
                n.title = (e.currentTarget as HTMLInputElement).value;
                edited();
              }}
              onkeydown={onTitleKey}
            />
            <div class="actions">
              <button
                type="button"
                class="ghost icon small"
                aria-label={n.pinned ? "Unpin" : "Pin to the top"}
                aria-pressed={n.pinned}
                title={n.pinned ? "Unpin" : "Pin to the top"}
                onclick={() => void pin(n)}><Icon name="pin" size={15} /></button
              >
              <button type="button" class="ghost icon small" aria-label="Move up" title="Move up" disabled={activeIndex <= 0} onclick={() => void move(n, activeIndex - 1)}
                ><Icon name="arrow-up" size={15} /></button
              >
              <button
                type="button"
                class="ghost icon small"
                aria-label="Move down"
                title="Move down"
                disabled={activeIndex >= notes.length - 1}
                onclick={() => void move(n, activeIndex + 1)}><Icon name="arrow-down" size={15} /></button
              >
              <button type="button" class="ghost icon small" aria-label="Duplicate" title="Duplicate" onclick={() => void duplicate(n)}
                ><Icon name="copy" size={15} /></button
              >
              <button type="button" class="ghost icon small danger" aria-label="Delete…" title="Delete…" onclick={() => (confirming = n)}
                ><Icon name="trash" size={15} /></button
              >
            </div>
          </div>

          <div class="bar">
            <div class="segmented" role="group" aria-label="View">
              <button type="button" class="small" aria-pressed={!preview} onclick={() => setPreview(false)}><Icon name="edit" size={14} />Edit</button>
              <button type="button" class="small" aria-pressed={preview} onclick={() => setPreview(true)}><Icon name="eye" size={14} />Preview</button>
            </div>
            {#if !preview}
              <!-- Buttons keep the editor's focus and selection (mousedown). -->
              <div class="format" role="toolbar" aria-label="Formatting">
                {#each FORMATS as [kind, icon, label] (kind)}
                  <button type="button" class="ghost icon small" aria-label={label} title={label} onmousedown={(e) => e.preventDefault()} onclick={() => format(kind)}
                    ><Icon name={icon} size={15} /></button
                  >
                {/each}
                {#if EMOJI_ROWS.length > 0}
                  <button
                    type="button"
                    class="ghost icon small"
                    class:on={emojiOpen}
                    aria-label="Emojis"
                    aria-expanded={emojiOpen}
                    title="Emojis"
                    onmousedown={(e) => e.preventDefault()}
                    onclick={() => (emojiOpen = !emojiOpen)}><Icon name="emoji" size={15} /></button
                  >
                {/if}
              </div>
            {/if}
            <p class="state" role="status">
              {#if progress.total > 0}<span class="progress">{`${progress.done}/${progress.total} checked · `}</span>{/if}{saving === "failed"
                ? "Not saved"
                : saving === "saved"
                  ? `Saved · ${formatDateTime(new Date(n.updatedMs))}`
                  : "Saving…"}
            </p>
          </div>

          {#if !preview && emojiOpen}
            <div class="emojis" role="group" aria-label="Emojis">
              {#each EMOJI_ROWS as row (row[0]?.id)}
                <div class="emoji-row">
                  {#each row as emoji (emoji.id)}
                    <button
                      type="button"
                      class="ghost icon small"
                      aria-label={`Insert ${emoji.name}`}
                      title={`${emoji.name} (:${emoji.id}:)`}
                      onmousedown={(e) => e.preventDefault()}
                      onclick={() => insertEmoji(emoji)}><img src={emoji.src} alt="" draggable="false" /></button
                    >
                  {/each}
                </div>
              {/each}
            </div>
          {/if}

          <div class="body">
            {#if preview}
              <div class="view">
                <NoteView body={n.body} interactive={true} ontoggle={toggled} onedit={(line) => void editAt(line)} onlink={(href) => void followLink(href)} />
              </div>
            {:else}
              <textarea
                bind:this={editor}
                class="text"
                value={n.body}
                maxlength={BODY_MAX}
                aria-label="Note text (Markdown)"
                placeholder="Write here. - [ ] starts a checklist item, # a heading."
                spellcheck="true"
                oninput={(e) => {
                  n.body = (e.currentTarget as HTMLTextAreaElement).value;
                  edited();
                }}
                onkeydown={onEditorKey}
              ></textarea>
            {/if}
          </div>
        </section>
      {/if}
    </div>
  {/if}
</div>

{#if confirming !== null}
  {@const n = confirming}
  <Modal title="Delete this note?" onclose={() => (confirming = null)}>
    <p>“{titleOf(n)}” and its text are deleted, also from the overlay. This cannot be undone.</p>
    {#snippet footer()}
      <button type="button" onclick={() => (confirming = null)}>Cancel</button>
      <button type="button" class="primary danger" data-autofocus onclick={() => void remove(n)}>Delete</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .notes-page {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 32rem;
    padding-bottom: var(--space-6);
  }

  .notes-alert,
  .overlay-off {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-bottom: var(--space-4);
  }

  .notes-alert p,
  .overlay-off span {
    flex: 1;
    margin: 0;
  }

  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-10) var(--space-6);
    text-align: center;
  }

  .empty p {
    margin: 0;
  }

  .empty-icon {
    color: var(--text-subtle);
  }

  .layout {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(13rem, 18rem) minmax(0, 1fr);
    gap: var(--space-4);
  }

  .list {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: var(--space-2);
  }

  .search {
    width: 100%;
    margin-bottom: var(--space-2);
  }

  .list ul {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  .item {
    display: block;
    width: 100%;
    min-height: 0;
    padding: var(--space-2) var(--space-3);
    background: none;
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    color: var(--text);
    text-align: left;
  }

  .item:hover {
    background: var(--surface-2);
  }

  .item[aria-current="true"] {
    background: var(--accent-soft);
    border-color: var(--accent-soft-strong);
  }

  .item p {
    margin: 0;
    line-height: 1.45;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .item-title {
    font-weight: var(--weight-medium);
  }

  .item-snippet {
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .pin {
    margin-right: var(--space-1);
    color: var(--accent-text);
  }

  .none {
    padding: var(--space-3);
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .editor-card {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0;
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-3) var(--space-2) var(--space-4);
  }

  .title {
    flex: 1;
    min-width: 0;
    padding: var(--space-1) 0;
    background: none;
    border: none;
    border-bottom: 1px solid transparent;
    border-radius: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }

  .title:focus {
    outline: none;
    border-bottom-color: var(--accent);
  }

  .actions {
    display: flex;
    gap: 2px;
  }

  .actions .danger {
    color: var(--danger);
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-2) var(--space-4);
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
    background: var(--surface-2);
  }

  .segmented {
    display: inline-flex;
    gap: 2px;
  }

  .segmented button[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent-soft-strong);
    color: var(--accent-text);
  }

  .format {
    display: flex;
    flex-wrap: wrap;
    gap: 1px;
  }

  .format .on {
    background: var(--accent-soft);
  }

  .state {
    margin: 0 0 0 auto;
    color: var(--text-subtle);
    font-size: var(--text-xs);
    white-space: nowrap;
  }

  .emojis {
    display: flex;
    flex-direction: column;
    gap: 1px;
    max-height: 12rem;
    padding: var(--space-1) var(--space-4);
    overflow-y: auto;
    border-bottom: 1px solid var(--border);
  }

  .emoji-row {
    display: flex;
    flex-wrap: wrap;
    gap: 1px;
  }

  .emojis img {
    width: 20px;
    height: 20px;
    object-fit: contain;
  }

  .body {
    flex: 1;
    min-height: 16rem;
    overflow: auto;
  }

  .text {
    display: block;
    width: 100%;
    height: 100%;
    min-height: 16rem;
    padding: var(--space-3) var(--space-4);
    resize: none;
    background: var(--surface);
    border: none;
    border-radius: 0;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .text:focus-visible {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--focus);
  }

  /* NoteView is drawn for the overlay's dark panel; here it takes the
     dashboard's colours. */
  .view {
    --ov-muted: var(--text-muted);
    --ov-subtle: var(--text-subtle);
    --ov-accent: var(--accent-text);
    --ov-border: var(--border);
    --ov-code-bg: var(--surface-3);
    --ov-pre-bg: var(--surface-2);
    --ov-done-line: var(--text-subtle);

    padding: var(--space-2) var(--space-2);
    font-size: var(--text-md);
  }

  @media (max-width: 720px) {
    .layout {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(20rem, 1fr);
    }

    .list ul {
      max-height: 12rem;
    }
  }
</style>
