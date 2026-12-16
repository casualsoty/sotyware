<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import {
    clampLevel,
    LevelSender,
    MAX_LEVEL,
    readMixer,
    setMixerLevel,
    setMixerMuted,
    WHEEL_STEP,
    wheelSteps,
    type Channel,
    type MixerStatus,
  } from "./volumeMixer";

  // The Volume Mixer page (ADR-066): the default output device's volume and
  // one volume per program playing sound, read from and set through Rust
  // (src-tauri/src/mixer/). Each slider follows the mouse wheel: one notch
  // up or down changes it by WHEEL_STEP percent. Rust is asked when the page
  // opens, when the window gets focus and on Refresh; nothing is polled, so
  // a change made elsewhere shows at the next of these.

  interface Props {
    /** Opens Settings › Features. */
    onopenfeatures: () => void;
  }

  let { onopenfeatures }: Props = $props();

  let status = $state<MixerStatus | null>(null);
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let loading = $state(false);

  /** One sender per channel, so levels reach Rust in order (volumeMixer.ts). */
  const senders = new Map<string, LevelSender>();

  async function refresh(): Promise<void> {
    if (loading) {
      return;
    }
    loading = true;
    try {
      const next = await readMixer();
      // A level still on its way stays as the user set it.
      const keep = (c: Channel): Channel => {
        const s = senders.get(c.id);
        const shown = channels().find((x) => x.id === c.id);
        return s?.busy === true && shown !== undefined ? { ...c, level: shown.level } : c;
      };
      status = { ...next, output: next.output === null ? null : keep(next.output), apps: next.apps.map(keep) };
      loadError = null;
    } catch (e) {
      loadError = `The volumes could not be read: ${String(e)}`;
    } finally {
      loading = false;
    }
  }

  function channels(): Channel[] {
    if (status === null) {
      return [];
    }
    return status.output === null ? status.apps : [status.output, ...status.apps];
  }

  /** Puts a channel as Rust returned it (or as the user set it) in place. */
  function apply(ch: Channel): void {
    if (status === null) {
      return;
    }
    if (status.output?.id === ch.id) {
      status.output = ch;
    } else {
      status.apps = status.apps.map((a) => (a.id === ch.id ? ch : a));
    }
  }

  function senderFor(id: string): LevelSender {
    let s = senders.get(id);
    if (s === undefined) {
      const sender = new LevelSender(
        async (level) => {
          const ch = await setMixerLevel(id, level);
          // Only the answer to the last level asked for is shown.
          if (!sender.waiting) {
            apply(ch);
          }
        },
        (e) => {
          actionError = `The volume could not be changed: ${String(e)}`;
          void refresh();
        },
      );
      senders.set(id, sender);
      s = sender;
    }
    return s;
  }

  function setLevel(ch: Channel, level: number): void {
    const next = clampLevel(level);
    if (next === ch.level) {
      return;
    }
    actionError = null;
    apply({ ...ch, level: next });
    void senderFor(ch.id).set(next);
  }

  async function toggleMute(ch: Channel): Promise<void> {
    actionError = null;
    apply({ ...ch, muted: !ch.muted });
    try {
      apply(await setMixerMuted(ch.id, !ch.muted));
    } catch (e) {
      actionError = `${ch.muted ? "Unmuting" : "Muting"} failed: ${String(e)}`;
      await refresh();
    }
  }

  /** The mouse wheel over a slider moves it instead of the page. A
   * listener of its own, not `onwheel`, so it can be non-passive and keep
   * the page from scrolling. */
  function wheel(id: string) {
    return (node: HTMLElement): (() => void) => {
      let carry = 0;
      const listener = (e: WheelEvent): void => {
        const ch = channels().find((c) => c.id === id);
        if (ch === undefined || e.deltaY === 0) {
          return;
        }
        e.preventDefault();
        const r = wheelSteps(e, carry);
        carry = r.carry;
        if (r.steps !== 0) {
          setLevel(ch, ch.level + r.steps * WHEEL_STEP);
        }
      };
      node.addEventListener("wheel", listener, { passive: false });
      return () => node.removeEventListener("wheel", listener);
    };
  }

  onMount(() => {
    void refresh();
    const onfocus = (): void => void refresh();
    const onvisible = (): void => {
      if (document.visibilityState === "visible") {
        void refresh();
      }
    };
    window.addEventListener("focus", onfocus);
    document.addEventListener("visibilitychange", onvisible);
    return () => {
      window.removeEventListener("focus", onfocus);
      document.removeEventListener("visibilitychange", onvisible);
    };
  });
</script>

{#snippet row(ch: Channel, output: boolean)}
  <li class="channel" class:output class:muted={ch.muted} data-channel={ch.id}>
    <span class="channel-icon" aria-hidden="true"><Icon name={output ? "monitor" : "play"} size={18} /></span>
    <div class="info">
      <span class="name" id="mixer-name-{ch.id}">{ch.name}</span>
      <span class="detail muted small-text">
        {#if output}
          Output device
        {:else if ch.active}
          Playing
        {:else}
          Not playing now
        {/if}
      </span>
    </div>
    <button
      type="button"
      class="ghost icon mute"
      aria-pressed={ch.muted}
      aria-label="{ch.muted ? 'Unmute' : 'Mute'} {ch.name}"
      title={ch.muted ? "Unmute" : "Mute"}
      onclick={() => void toggleMute(ch)}><Icon name={ch.muted ? "volume-off" : "volume"} size={18} /></button
    >
    <div class="slider" {@attach wheel(ch.id)}>
      <input
        type="range"
        min="0"
        max={MAX_LEVEL}
        step="1"
        value={ch.level}
        aria-labelledby="mixer-name-{ch.id}"
        aria-valuetext="{ch.level}%{ch.muted ? ', muted' : ''}"
        oninput={(e) => setLevel(ch, Number((e.currentTarget as HTMLInputElement).value))}
      />
      <span class="value">{ch.level}%</span>
    </div>
  </li>
{/snippet}

<div class="page mixer">
  <header class="page-header">
    <div class="titles">
      <h1>Volume Mixer</h1>
      <p class="lede">Your computer's volume and each program's. Scroll the mouse wheel over a slider to turn it up or down.</p>
    </div>
    {#if status?.enabled}
      <button type="button" onclick={() => void refresh()} disabled={loading}><Icon name="refresh" />Refresh</button>
    {/if}
  </header>

  {#if loadError !== null}
    <p class="callout danger" role="alert">{loadError}</p>
  {/if}
  {#if actionError !== null}
    <p class="callout danger" role="alert">{actionError}</p>
  {/if}

  {#if status === null}
    {#if loadError === null}
      <p class="muted" role="status">Loading…</p>
    {/if}
  {:else if !status.enabled}
    <div class="callout neutral" role="status">
      <p>The volume mixer is turned off.</p>
      <button type="button" class="small" onclick={onopenfeatures}>Turn it on in Settings</button>
    </div>
  {:else if status.unavailable !== null}
    <p class="callout warning" role="status">The volume mixer is not available here: {status.unavailable}.</p>
  {:else}
    {#if status.output !== null}
      <section class="card" aria-labelledby="mixer-output">
        <h2 id="mixer-output" class="section-title">Output</h2>
        <ul class="channels">{@render row(status.output, true)}</ul>
      </section>
    {/if}
    <section class="card" aria-labelledby="mixer-apps">
      <h2 id="mixer-apps" class="section-title">Programs</h2>
      {#if status.apps.length === 0}
        <p class="muted small-text">No program is playing sound or ready to.</p>
      {:else}
        <ul class="channels">
          {#each status.apps as ch (ch.id)}
            {@render row(ch, false)}
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</div>

<style>
  .mixer .card + .card {
    margin-top: var(--space-5);
  }

  .section-title {
    margin-bottom: var(--space-3);
  }

  .channels {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .channel {
    display: grid;
    grid-template-columns: auto minmax(8rem, 1fr) auto minmax(10rem, 2fr);
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
  }

  .channel + .channel {
    border-top: 1px solid var(--border);
  }

  .channel-icon {
    display: inline-flex;
    color: var(--text-muted);
  }

  .info {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    font-weight: var(--weight-medium);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .channel.muted .name,
  .channel.muted .value {
    color: var(--text-subtle);
  }

  .mute[aria-pressed="true"] {
    color: var(--danger);
  }

  /* The slider and its number take the wheel together: a larger target
     than the thin track. */
  .slider {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
  }

  .slider input {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
  }

  .channel.muted .slider input {
    accent-color: var(--text-subtle);
  }

  .value {
    min-width: 3em;
    text-align: right;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  @media (max-width: 640px) {
    .channel {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }

    .slider {
      grid-column: 1 / -1;
    }
  }
</style>
