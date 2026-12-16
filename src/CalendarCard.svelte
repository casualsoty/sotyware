<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    addDays,
    calendarStatus,
    cancelCalendarLink,
    dayEvents,
    dayRange,
    deleteEvent,
    draftOf,
    formFor,
    linkCalendar,
    localDate,
    saveEvent,
    unlinkCalendar,
    type CalendarEvent,
    type CalendarInfo,
    type CalendarStatus,
    type EventForm,
  } from "./calendar";
  import { formatDate, formatTime } from "./format";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";

  // The Overview's calendar (ADR-064): today's events from the linked Google
  // Calendar, added, changed and deleted here. Linking opens Google's sign-in
  // in the browser; Rust receives its answer and keeps the link. Hidden while
  // the `calendar` feature is off.

  let status = $state<CalendarStatus | null>(null);
  let statusError = $state<string | null>(null);
  let calendars = $state<CalendarInfo[]>([]);
  let events = $state<CalendarEvent[] | null>(null);
  let failed = $state<string[]>([]);
  let loadError = $state<string | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let day = $state(localDate(new Date()));
  let confirmUnlink = $state(false);

  // The editor: an event (null for a new one) and its form.
  let editing = $state<{ event: CalendarEvent | null; form: EventForm; readonly: boolean } | null>(null);
  let saving = $state(false);
  let formError = $state<string | null>(null);

  const writable = $derived(calendars.filter((c) => c.writable));
  const colorOf = $derived(new Map(calendars.map((c) => [c.id, c.color])));
  const nameOf = $derived(new Map(calendars.map((c) => [c.id, c.name])));
  const today = $derived(localDate(new Date()) === day);

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  async function loadStatus(): Promise<void> {
    try {
      status = await calendarStatus();
      statusError = null;
    } catch (e) {
      statusError = message(e);
    }
  }

  let generation = 0;
  async function loadEvents(): Promise<void> {
    if (status === null || !status.enabled || status.email === null) {
      events = null;
      return;
    }
    const mine = ++generation;
    loading = true;
    try {
      const range = dayRange(dateOf(day));
      const got = await dayEvents(range.timeMin, range.timeMax);
      if (mine !== generation) {
        return;
      }
      calendars = got.calendars;
      events = got.events;
      failed = got.failed;
      loadError = null;
    } catch (e) {
      if (mine !== generation) {
        return;
      }
      loadError = message(e);
      // Google may have refused the link: the status says so.
      await loadStatus();
    } finally {
      if (mine === generation) {
        loading = false;
      }
    }
  }

  function dateOf(d: string): Date {
    const [y, m, dd] = d.split("-").map(Number);
    return new Date(y ?? 0, (m ?? 1) - 1, dd ?? 1);
  }

  async function refresh(): Promise<void> {
    await loadStatus();
    await loadEvents();
  }

  async function link(): Promise<void> {
    error = null;
    if (status !== null) {
      status = { ...status, linking: true };
    }
    try {
      status = await linkCalendar();
      await loadEvents();
    } catch (e) {
      error = `Google Calendar was not linked: ${message(e)}`;
      await loadStatus();
    }
  }

  async function cancelLink(): Promise<void> {
    try {
      await cancelCalendarLink();
    } catch (e) {
      error = `Could not cancel: ${message(e)}`;
    }
  }

  async function unlink(): Promise<void> {
    error = null;
    confirmUnlink = false;
    try {
      status = await unlinkCalendar();
      events = null;
      calendars = [];
    } catch (e) {
      error = `Could not unlink Google Calendar: ${message(e)}`;
    }
  }

  function moveDay(by: number): void {
    day = addDays(day, by);
    events = null;
    void loadEvents();
  }

  function goToday(): void {
    day = localDate(new Date());
    events = null;
    void loadEvents();
  }

  function openNew(): void {
    const primary = writable.find((c) => c.primary) ?? writable[0];
    if (primary === undefined) {
      return;
    }
    formError = null;
    editing = { event: null, form: formFor(null, primary.id, day), readonly: false };
  }

  function openEvent(e: CalendarEvent): void {
    formError = null;
    editing = { event: e, form: formFor(e, e.calendarId, day), readonly: !e.editable };
  }

  function closeEditor(): void {
    if (!saving) {
      editing = null;
    }
  }

  async function save(ev: SubmitEvent): Promise<void> {
    ev.preventDefault();
    if (editing === null || editing.readonly) {
      return;
    }
    const draft = draftOf(editing.form);
    if (typeof draft === "string") {
      formError = draft;
      return;
    }
    saving = true;
    formError = null;
    try {
      await saveEvent(editing.form.calendarId, editing.event, draft);
      saving = false;
      editing = null;
      await loadEvents();
    } catch (e) {
      formError = message(e);
    } finally {
      saving = false;
    }
  }

  async function remove(): Promise<void> {
    if (editing?.event == null) {
      return;
    }
    saving = true;
    formError = null;
    try {
      await deleteEvent(editing.event);
      saving = false;
      editing = null;
      await loadEvents();
    } catch (e) {
      formError = message(e);
    } finally {
      saving = false;
    }
  }

  function when(e: CalendarEvent): string {
    if (e.allDay) {
      const days = Math.round((dateOf(e.end).getTime() - dateOf(e.start).getTime()) / 86_400_000);
      return days > 1 ? `All day · ${days} days` : "All day";
    }
    const opts: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };
    const start = new Date(e.start);
    const end = new Date(e.end);
    const s = localDate(start) === day ? formatTime(start, opts) : formatDate(start, { month: "short", day: "numeric" });
    const t = localDate(end) === day ? formatTime(end, opts) : formatDate(end, { month: "short", day: "numeric" });
    return `${s} – ${t}`;
  }

  function onVisible(): void {
    if (document.visibilityState === "visible") {
      // The day may have turned while the dashboard was hidden.
      if (today) {
        day = localDate(new Date());
      }
      void refresh();
    }
  }

  onMount(() => {
    void refresh();
    document.addEventListener("visibilitychange", onVisible);
  });

  onDestroy(() => {
    document.removeEventListener("visibilitychange", onVisible);
  });

  const heading = $derived(
    today ? "Today" : formatDate(dateOf(day), { weekday: "long", month: "long", day: "numeric" }),
  );
  const dateLine = $derived(formatDate(dateOf(day), { weekday: "long", month: "long", day: "numeric", year: "numeric" }));
  const syncFrom = $derived(status === null ? "" : formatDate(new Date(status.syncsFromMs), { month: "long", day: "numeric", year: "numeric" }));
</script>

{#if statusError !== null || status?.enabled}
  <section class="card calendar" aria-labelledby="overview-calendar">
    <div class="card-head">
      <span class="card-icon" aria-hidden="true"><Icon name="calendar" size={18} /></span>
      <div class="titles">
        <h2 id="overview-calendar">{heading}</h2>
        {#if status?.email}<p class="muted small-text">{dateLine}</p>{/if}
      </div>
      {#if status?.email && !status.needsRelink}
        <div class="day-nav">
          <button type="button" class="ghost icon" aria-label="Previous day" onclick={() => moveDay(-1)}
            ><Icon name="arrow-left" size={16} /></button
          >
          {#if !today}<button type="button" class="small" onclick={goToday}>Today</button>{/if}
          <button type="button" class="ghost icon" aria-label="Next day" onclick={() => moveDay(1)}
            ><span class="flip"><Icon name="arrow-left" size={16} /></span></button
          >
          <button type="button" class="ghost icon" aria-label="Refresh" disabled={loading} onclick={() => void refresh()}
            ><Icon name="refresh" size={16} /></button
          >
          {#if writable.length > 0}
            <button type="button" class="small primary" onclick={openNew}><Icon name="plus" size={14} />Add event</button>
          {/if}
        </div>
      {/if}
    </div>

    {#if error !== null}
      <p class="error" role="alert">{error}</p>
    {/if}

    {#if statusError !== null}
      <p class="muted small-text">The calendar could not be loaded: {statusError}</p>
    {:else if status === null}
      <p class="muted small-text">Loading…</p>
    {:else if status.storageError !== null}
      <p class="callout warning">The link to Google Calendar could not be read from the system's credential store: {status.storageError}</p>
    {:else if status.linking}
      <p class="small-text" role="status">Finish signing in to Google in your browser. sotyware waits up to five minutes.</p>
      <div><button type="button" class="small" onclick={() => void cancelLink()}>Cancel</button></div>
    {:else if status.email === null}
      {#if !status.configured}
        <p class="muted small-text">Google Calendar cannot be linked in this build of sotyware (it has no Google client).</p>
      {:else}
        <p class="muted small-text">
          Link your Google Calendar to see today's events here and add, change or delete them. Google's sign-in opens in your
          browser; sotyware asks only for your calendars and their events.
        </p>
        <div><button type="button" class="primary" onclick={() => void link()}>Link Google Calendar</button></div>
      {/if}
    {:else if status.needsRelink}
      <p class="callout warning">
        Google no longer accepts the link to {status.email} (it was removed from your Google account, or it expired). Link it
        again to see your events.
      </p>
      <div><button type="button" class="primary" onclick={() => void link()}>Link again</button></div>
    {:else}
      {#if loadError !== null}
        <p class="error" role="alert">The events could not be read: {loadError}</p>
      {/if}
      {#if failed.length > 0}
        <p class="muted small-text">Not shown: the events of {failed.join(", ")} could not be read.</p>
      {/if}
      {#if events === null}
        {#if loadError === null}<p class="muted small-text">Loading…</p>{/if}
      {:else if events.length === 0}
        <p class="muted small-text">No events {today ? "today" : "this day"}.</p>
      {:else}
        <ul class="events" aria-label="Events">
          {#each events as e (`${e.calendarId}/${e.id}`)}
            <li>
              <button type="button" class="event" onclick={() => openEvent(e)}>
                <span class="swatch" style:background={colorOf.get(e.calendarId) ?? "var(--accent)"} aria-hidden="true"></span>
                <span class="when muted">{when(e)}</span>
                <span class="what">
                  <span class="summary">{e.summary === "" ? "(No title)" : e.summary}</span>
                  {#if e.location !== ""}<span class="muted where">{e.location}</span>{/if}
                </span>
                {#if !e.editable}<span class="muted lock" title="Read only"><Icon name="lock" size={12} /></span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="foot">
        <span class="muted small-text">
          Linked to {status.email}. Signed in to a sotyware account, the link is kept with it from {syncFrom}, or already if the account turned on
          Sync these too.
        </span>
        {#if confirmUnlink}
          <span class="small-text">Unlink on every computer?</span>
          <button type="button" class="small danger" onclick={() => void unlink()}>Unlink</button>
          <button type="button" class="small" onclick={() => (confirmUnlink = false)}>Keep</button>
        {:else}
          <button type="button" class="ghost small" onclick={() => (confirmUnlink = true)}>Unlink</button>
        {/if}
      </div>
    {/if}
  </section>
{/if}

{#if editing !== null}
  {@const ed = editing}
  <Modal
    title={ed.readonly ? (ed.event?.summary || "(No title)") : ed.event === null ? "Add event" : "Edit event"}
    onclose={closeEditor}
    locked={saving}
  >
    <form id="calendar-event-form" class="event-form" onsubmit={save}>
      <fieldset disabled={saving || ed.readonly}>
        <div class="field">
          <label for="cal-summary">Title</label>
          <input id="cal-summary" type="text" maxlength="1024" bind:value={ed.form.summary} required />
        </div>
        {#if ed.event === null && writable.length > 1}
          <div class="field">
            <label for="cal-calendar">Calendar</label>
            <select id="cal-calendar" bind:value={ed.form.calendarId}>
              {#each writable as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
            </select>
          </div>
        {:else if !ed.readonly && writable.length > 1}
          <p class="muted small-text">In {nameOf.get(ed.form.calendarId) ?? ed.form.calendarId}</p>
        {/if}
        <label class="check"><input type="checkbox" bind:checked={ed.form.allDay} /> All day</label>
        <div class="row">
          <div class="field">
            <label for="cal-start-date">{ed.form.allDay ? "First day" : "Starts"}</label>
            <input id="cal-start-date" type="date" bind:value={ed.form.startDate} required />
          </div>
          {#if !ed.form.allDay}
            <div class="field">
              <label for="cal-start-time">Time</label>
              <input id="cal-start-time" type="time" bind:value={ed.form.startTime} required />
            </div>
          {/if}
        </div>
        <div class="row">
          <div class="field">
            <label for="cal-end-date">{ed.form.allDay ? "Last day" : "Ends"}</label>
            <input id="cal-end-date" type="date" bind:value={ed.form.endDate} required />
          </div>
          {#if !ed.form.allDay}
            <div class="field">
              <label for="cal-end-time">Time</label>
              <input id="cal-end-time" type="time" bind:value={ed.form.endTime} required />
            </div>
          {/if}
        </div>
        <div class="field">
          <label for="cal-location">Location</label>
          <input id="cal-location" type="text" maxlength="1024" bind:value={ed.form.location} />
        </div>
        <div class="field">
          <label for="cal-description">Description</label>
          <textarea id="cal-description" rows="3" maxlength="8192" bind:value={ed.form.description}></textarea>
        </div>
      </fieldset>
      {#if ed.readonly}
        <p class="muted small-text">
          You cannot change this event here: it is an invitation from someone else, a special
          event (birthday, working location, from Gmail) or in a calendar you may only read.
        </p>
      {:else if ed.event?.recurring}
        <p class="muted small-text">This is one occurrence of a repeating event: a change applies to this occurrence only.</p>
      {/if}
      {#if formError !== null}<p class="error" role="alert">{formError}</p>{/if}
    </form>
    {#snippet footer()}
      {#if ed.readonly}
        <button type="button" onclick={closeEditor}>Close</button>
      {:else}
        {#if ed.event !== null}
          <button type="button" class="danger" disabled={saving} onclick={() => void remove()}>Delete</button>
          <span class="spacer"></span>
        {/if}
        <button type="button" disabled={saving} onclick={closeEditor}>Cancel</button>
        <button type="submit" form="calendar-event-form" class="primary" disabled={saving}>{saving ? "Saving…" : "Save"}</button>
      {/if}
    {/snippet}
  </Modal>
{/if}

<style>
  .calendar {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4);
  }

  .card-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-bottom: var(--space-1);
  }

  .card-head h2 {
    font-size: var(--text-md);
  }

  .titles p {
    margin: 0;
  }

  .card-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    color: var(--accent-text);
    background: var(--accent-soft);
    border-radius: var(--radius-md);
  }

  .day-nav {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin-left: auto;
  }

  .flip {
    display: inline-flex;
    transform: scaleX(-1);
  }

  .events {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }

  .event {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-2);
    text-align: left;
    background: none;
    border: none;
    border-radius: var(--radius-md);
    color: var(--text);
    font-size: var(--text-sm);
  }

  .event:hover {
    background: var(--surface-2);
  }

  .swatch {
    flex: none;
    align-self: center;
    width: 4px;
    height: 1.4em;
    border-radius: 2px;
  }

  .when {
    flex: none;
    width: 10.5rem;
    font-variant-numeric: tabular-nums;
  }

  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .summary,
  .where {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .where {
    font-size: var(--text-xs);
  }

  .lock {
    margin-left: auto;
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }

  .foot > .muted {
    margin-right: auto;
  }

  .event-form fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    border: none;
  }

  .row {
    display: flex;
    gap: var(--space-3);
  }

  .row > .field {
    flex: 1;
  }
</style>
