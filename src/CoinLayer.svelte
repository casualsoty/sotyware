<script lang="ts">
  import Coin from "./Coin.svelte";
  import { COIN_VALUE } from "./coins";
  import type { CoinsModel } from "./coinsModel.svelte";

  // The coin on top of the dashboard (ADR-063): one at a time, at the spot
  // the model chose, until it is clicked. A layer that lets every click
  // through except on the coin; under dialogs, so it never covers one.

  interface Props {
    model: CoinsModel;
  }

  let { model }: Props = $props();

  /** Where the last collected coin was, for its "+10" (until it fades). */
  let pop = $state<{ key: number; x: number; y: number } | null>(null);
  let pops = 0;

  function collect(): void {
    const coin = model.coin;
    if (coin === null) {
      return;
    }
    pops += 1;
    pop = { key: pops, x: coin.x, y: coin.y };
    void model.collect();
  }

  function popDone(key: number): void {
    if (pop?.key === key) {
      pop = null;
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
        onclick={collect}><Coin size={40} /></button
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
    filter: drop-shadow(0 2px 3px rgb(0 0 0 / 0.3));
    animation:
      coin-in 300ms var(--ease) both,
      coin-bob 2.4s ease-in-out 300ms infinite;
  }

  .coin-button:hover {
    background: transparent;
    filter: drop-shadow(0 3px 6px rgb(0 0 0 / 0.35)) brightness(1.08);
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

  @keyframes coin-in {
    from {
      opacity: 0;
      transform: scale(0.4);
    }
    to {
      opacity: 1;
      transform: scale(1);
    }
  }

  @keyframes coin-bob {
    50% {
      transform: translateY(-3px);
    }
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
    .coin-button {
      animation: none;
    }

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
