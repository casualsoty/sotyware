<script lang="ts">
  import CoinSprite from "./CoinSprite.svelte";
  import { COIN_VALUE } from "./coins";
  import type { CoinsModel } from "./coinsModel.svelte";

  // The coin on top of the dashboard (ADR-063): one at a time, at the spot
  // the model chose, until it is clicked. A layer that lets every click
  // through except on the coin; under dialogs, so it never covers one.
  //
  // The 3D coin's animations (ADR-075): it falls in from the top of the
  // window, its shadow growing on its spot (spawn), waits (idle),
  // rises toward the pointer or the keyboard focus (hover, reversed when
  // they leave) and is tossed away when collected (collect, played by a
  // copy left where the coin was, since the model forgets the coin at once).

  interface Props {
    model: CoinsModel;
  }

  let { model }: Props = $props();

  /** Width of the coin itself; its frame (shadow, fall, toss) is larger. */
  const COIN_SIZE = 40;

  /** Where the last collected coin was, for its "+10" (until it fades). */
  let pop = $state<{ key: number; x: number; y: number } | null>(null);
  let pops = 0;
  /** The collected coin, tossed away where it was (until its animation ends). */
  let leaving = $state<{ key: number; x: number; y: number } | null>(null);
  /** The pointer or the focus on the coin: null until it first came. */
  let hovered = $state<boolean | null>(null);

  function collect(): void {
    const coin = model.coin;
    if (coin === null) {
      return;
    }
    pops += 1;
    pop = { key: pops, x: coin.x, y: coin.y };
    leaving = { key: pops, x: coin.x, y: coin.y };
    hovered = null;
    void model.collect();
  }

  function popDone(key: number): void {
    if (pop?.key === key) {
      pop = null;
    }
  }

  function leavingDone(key: number): void {
    if (leaving?.key === key) {
      leaving = null;
    }
  }
</script>

<div class="coin-layer">
  {#if model.coin}
    {@const coin = model.coin}
    {#key coin.id}
      <button
        type="button"
        class="coin-button"
        style:--x={coin.x}
        style:--y={coin.y}
        aria-label="Collect a coin, {COIN_VALUE} Coins"
        title="Collect {COIN_VALUE} Coins"
        data-coin={coin.id}
        onpointerenter={() => (hovered = true)}
        onpointerleave={() => (hovered = false)}
        onfocus={() => (hovered = true)}
        onblur={() => (hovered = false)}
        onclick={collect}
        ><CoinSprite
          size={COIN_SIZE}
          animation={hovered === null ? "spawn" : "hover"}
          reverse={hovered === false}
          then={hovered === true ? null : "idle"}
          fallFromTop
        /></button
      >
    {/key}
  {/if}
  {#if leaving}
    {@const l = leaving}
    {#key l.key}
      <span class="coin-leaving" style:--x={l.x} style:--y={l.y} aria-hidden="true"
        ><CoinSprite size={COIN_SIZE} animation="collect" onend={() => leavingDone(l.key)} /></span
      >
    {/key}
  {/if}
  {#if pop}
    {@const p = pop}
    {#key p.key}
      <span class="coin-pop" style:--x={p.x} style:--y={p.y} aria-hidden="true" onanimationend={() => popDone(p.key)}
        >+{COIN_VALUE}</span
      >
    {/key}
  {/if}
</div>

<style>
  .coin-layer {
    position: fixed;
    inset: 0;
    pointer-events: none;
    /* Under dialogs and the sidebar's scrim, above the page. */
    z-index: calc(var(--z-dialog) - 2);
    --coin: 48px;
    --margin: 24px;
  }

  .coin-button,
  .coin-leaving,
  .coin-pop {
    position: absolute;
    left: calc(var(--margin) + (100% - var(--coin) - 2 * var(--margin)) * var(--x));
    top: calc(var(--margin) + 32px + (100% - var(--coin) - 2 * var(--margin) - 32px) * var(--y));
  }

  .coin-button {
    pointer-events: auto;
    display: grid;
    place-items: center;
    width: var(--coin);
    height: var(--coin);
    padding: 0;
    border: none;
    border-radius: 50%;
    background: transparent;
    cursor: pointer;
    /* The coin's frame (its shadow, its fall) reaches past the button. */
    overflow: visible;
  }

  .coin-button:hover {
    background: transparent;
  }

  .coin-leaving {
    display: grid;
    place-items: center;
    width: var(--coin);
    height: var(--coin);
    pointer-events: none;
  }

  .coin-button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }

  .coin-pop {
    width: var(--coin);
    text-align: center;
    font-weight: var(--weight-semibold);
    color: #b7800e;
    text-shadow: 0 1px 0 rgb(255 255 255 / 0.6);
    animation: pop-up 900ms var(--ease) forwards;
  }

  @keyframes pop-up {
    from {
      opacity: 1;
      transform: translateY(0);
    }
    to {
      opacity: 0;
      transform: translateY(-28px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .coin-pop {
      animation: pop-fade 900ms linear forwards;
    }

    @keyframes pop-fade {
      to {
        opacity: 0;
      }
    }
  }
</style>
