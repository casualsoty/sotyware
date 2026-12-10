<script lang="ts">
  // A gold coin (ADR-063), drawn for sotyware: a gold disc with a rim, a
  // raised inner face and a shine. Decoration: whatever shows it carries the
  // words, so it is aria-hidden.

  interface Props {
    size?: number;
  }

  let { size = 16 }: Props = $props();
  // Gradient ids are document-wide: one per coin drawn.
  const uid = $props.id();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" focusable="false" class="coin">
  <defs>
    <radialGradient id="{uid}-face" cx="35%" cy="30%" r="75%">
      <stop offset="0" stop-color="#fff3b0" />
      <stop offset="0.45" stop-color="#f7c948" />
      <stop offset="1" stop-color="#c98a12" />
    </radialGradient>
  </defs>
  <circle cx="12" cy="12" r="11" fill="#a8700a" />
  <circle cx="12" cy="12" r="10" fill="url(#{uid}-face)" />
  <circle cx="12" cy="12" r="7" fill="none" stroke="#b7800e" stroke-width="1.2" opacity="0.8" />
  <path d="M12 8.2l1.1 2.3 2.5.35-1.8 1.75.42 2.5L12 13.9l-2.22 1.2.42-2.5-1.8-1.75 2.5-.35z" fill="#c98a12" opacity="0.85" />
  <path d="M6.2 9.3a6.5 6.5 0 0 1 4.1-3.6" fill="none" stroke="#fffbe6" stroke-width="1.3" stroke-linecap="round" opacity="0.85" />
</svg>

<style>
  .coin {
    flex: none;
    display: block;
  }
</style>
