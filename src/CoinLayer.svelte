<script lang="ts">
  import Coin from "./Coin.svelte";
  import { COIN_VALUE } from "./coins";
  import type { CoinsModel } from "./coinsModel.svelte";

  // The coin on top of the dashboard (ADR-063): one at a time, at the spot
  // the model chose, until it is clicked. A layer that lets every click
  // through except on the coin; under dialogs, so it never covers one.
  //
  // It grows in and then holds still (ADR-086): a coin can wait for hours,
  // and moving it costs more than all the rest of sotyware.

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
        ><span class="coin-pop-text">+{COIN_VALUE}</span></span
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
    animation: coin-in 300ms var(--ease) both;
  }

  .coin-button:hover {
    background: transparent;
    filter: drop-shadow(0 3px 6px rgb(0 0 0 / 0.35)) brightness(1.08);
  }

  .coin-button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }

  /* Read over any page, in both themes: light gold on its own dark pill,
     still long enough to read. */
  .coin-pop {
    display: grid;
    justify-items: center;
    width: var(--coin);
    animation: pop-up 1400ms linear forwards;
  }

  .coin-pop-text {
    padding: 2px 10px;
    border-radius: var(--radius-full);
    background: rgb(28 22 8 / 0.92);
    box-shadow:
      0 0 0 1px rgb(255 209 92 / 0.55),
      0 2px 8px rgb(0 0 0 / 0.35);
    color: #ffd768;
    font-size: 18px;
    font-weight: var(--weight-semibold);
    line-height: 1.3;
    white-space: nowrap;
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

  @keyframes pop-up {
    from {
      opacity: 0;
      transform: translateY(0) scale(0.7);
      animation-timing-function: var(--ease);
    }
    18% {
      opacity: 1;
      transform: translateY(-20px) scale(1);
    }
    70% {
      opacity: 1;
      transform: translateY(-28px) scale(1);
    }
    to {
      opacity: 0;
      transform: translateY(-36px) scale(1);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .coin-button {
      animation: none;
    }

    .coin-pop {
      animation: pop-fade 1400ms linear forwards;
    }

    @keyframes pop-fade {
      70% {
        opacity: 1;
      }
      to {
        opacity: 0;
      }
    }
  }
</style>
