<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { devicePixelRatio } from "svelte/reactivity/window";
  import { FPS, SHEETS, cutBox, fallOffset, frameAt, frameBox, framePosition, lastFrame, sheetSize, startStep, stepAt, type CoinAnimation, type Cut } from "./coinSprite";

  // The 3D coin (ADR-075), played from its sprite sheets: a box `size` pixels
  // wide where the coin sits at rest, with the frame (shadow, falls, tosses)
  // drawn around it and never taking the pointer. Decoration: whatever shows
  // it carries the words.
  //
  // A one-shot holds its last frame, then plays `then` (a loop) if given.
  // Reversing the same animation (hover, then leave) carries on from the
  // frame shown. The shadow is its own layer: shown, hidden (a coin carried
  // over the page) or faded in (a coin landing after being carried). With
  // `fallFromTop`, spawn's coin comes down from above the window while its
  // shadow grows on the spot. With reduced motion nothing moves: each
  // animation shows its last frame at once.
  //
  // A loop only plays while the window has the focus, and rests on its first
  // frame after LOOPS rounds (ADR-083): a coin can wait for hours, and
  // drawing it 60 times a second costs more than all the rest of sotyware.
  // It goes on when the window gets the focus again. One-shots are short and
  // always end.

  interface Props {
    /** Width of the coin itself, in CSS pixels. */
    size?: number;
    animation?: CoinAnimation;
    reverse?: boolean;
    /** Played, looping, once a one-shot `animation` ends. */
    then?: CoinAnimation | null;
    /** Show the animation's first frame and play nothing. For a coin at rest,
     * `hover`: its sheet is a tenth of `idle`'s, and all of it is decoded. */
    still?: boolean;
    /** Called once the one-shot `animation` has ended. */
    onend?: () => void;
    /** The shadow under the coin: shown, hidden, or faded in when this appears. */
    shadow?: "on" | "off" | "fade-in";
    /** `spawn` only: the coin falls from above the top of the window. */
    fallFromTop?: boolean;
  }

  let { size = 40, animation = "idle", reverse = false, then = null, still = false, onend, shadow = "on", fallFromTop = false }: Props = $props();

  /** Rounds of a loop before it rests: 30 s of `idle`. */
  const LOOPS = 10;

  /** What is on screen: which sheet, which frame. */
  let shownName = $state<CoinAnimation>(untrack(() => animation));
  let shown = $state(0);
  /** The direction of what is on screen (not shown, so not reactive). */
  let shownReverse = false;
  let raf: number | null = null;
  /** How far above its place the coin is drawn while it falls in, in px. */
  let fall = $state(0);
  let root: HTMLElement | undefined = $state();

  const box = $derived(frameBox(size, devicePixelRatio.current ?? 1));

  /** From how far above its frame the coin starts so it comes from above the window. */
  function fallDistance(): number {
    if (!root) {
      return 0;
    }
    return Math.max(0, root.getBoundingClientRect().top + box.top + box.frame * 0.6);
  }

  function reducedMotion(): boolean {
    return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  }

  function stop(): void {
    if (raf !== null) {
      cancelAnimationFrame(raf);
      raf = null;
    }
    resume = null;
  }

  /** Goes on with a loop that rests. */
  let resume: (() => void) | null = null;

  function onfocus(): void {
    const go = resume;
    resume = null;
    go?.();
  }

  function play(name: CoinAnimation, rev: boolean, from: number, next: CoinAnimation | null, ended: (() => void) | undefined): void {
    stop();
    shownName = name;
    shownReverse = rev;
    const falls = name === "spawn" && fallFromTop && !rev;
    const distance = falls ? fallDistance() : 0;
    fall = falls ? fallOffset(from, distance) : 0;
    let started: number | null = null;
    const step = (now: number): void => {
      started ??= now;
      const elapsed = now - started;
      const at = frameAt(name, rev, stepAt(from, elapsed));
      shown = at.shown;
      fall = falls ? fallOffset(from + (elapsed / 1000) * FPS, distance) : 0;
      if (at.done) {
        raf = null;
        ended?.();
        if (next !== null) {
          play(next, false, 0, null, undefined);
        }
        return;
      }
      if (SHEETS[name].loop) {
        const over = stepAt(from, elapsed) >= LOOPS * SHEETS[name].frames;
        if (over) {
          shown = frameAt(name, rev, 0).shown;
        }
        if (over || !document.hasFocus()) {
          raf = null;
          resume = () => play(name, rev, over ? 0 : at.shown, next, ended);
          return;
        }
      }
      raf = requestAnimationFrame(step);
    };
    shown = frameAt(name, rev, from).shown;
    raf = requestAnimationFrame(step);
  }

  $effect(() => {
    const name = animation;
    const rev = reverse;
    const next = then;
    const isStill = still;
    untrack(() => {
      if (isStill) {
        stop();
        fall = 0;
        shownName = name;
        shown = 0;
        return;
      }
      if (reducedMotion()) {
        stop();
        fall = 0;
        const settled = !SHEETS[name].loop && next !== null ? next : name;
        shownName = settled;
        shown = settled === name ? lastFrame(name, rev) : 0;
        if (!SHEETS[name].loop) {
          queueMicrotask(() => onend?.());
        }
        return;
      }
      const from = startStep(name, rev, { name: shownName, reverse: shownReverse, shown });
      play(name, rev, from, next, onend);
    });
  });

  onDestroy(stop);
</script>

<svelte:window {onfocus} />

{#snippet layer(kind: "shadow" | "coin", url: string, cut: Cut)}
  {@const at = cutBox(cut, box)}
  <span
    class="frame {kind}"
    class:fade-in={kind === "shadow" && shadow === "fade-in"}
    style:left="{at.left}px"
    style:top="{at.top}px"
    style:width="{at.width}px"
    style:height="{at.height}px"
    style:transform={kind === "coin" && fall !== 0 ? `translateY(${fall}px)` : undefined}
    style:background-image="url({url})"
    style:background-size={sheetSize(shownName)}
    style:background-position={framePosition(shownName, shown)}
  ></span>
{/snippet}

<span class="coin-sprite" style:width="{size}px" style:height="{size}px" aria-hidden="true" bind:this={root}>
  {#if shadow !== "off"}
    {@render layer("shadow", SHEETS[shownName].shadowUrl, SHEETS[shownName].shadowCut)}
  {/if}
  {@render layer("coin", SHEETS[shownName].url, SHEETS[shownName].cut)}
</span>

<style>
  .coin-sprite {
    position: relative;
    display: block;
    flex: none;
    pointer-events: none;
    user-select: none;
  }

  .frame {
    position: absolute;
    background-repeat: no-repeat;
    pointer-events: none;
  }

  .fade-in {
    animation: shadow-in 300ms var(--ease) both;
  }

  @keyframes shadow-in {
    from {
      opacity: 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .fade-in {
      animation: none;
    }
  }
</style>
