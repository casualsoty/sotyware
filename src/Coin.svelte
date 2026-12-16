<script lang="ts">
  // A coin (ADR-063): the picture in assets/coins/coin.png. Decoration:
  // whatever shows it carries the words, so it has an empty alt text.
  import coinUrl from "./assets/coins/coin.png";

  interface Props {
    size?: number;
  }

  let { size = 16 }: Props = $props();
</script>

<img src={coinUrl} width={size} height={size} alt="" draggable="false" class="coin" />

<style>
  .coin {
    flex: none;
    display: block;
    object-fit: contain;
    user-select: none;
    pointer-events: none;
  }
</style>
