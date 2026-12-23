<script lang="ts" module>
  // sotyware's icon set: simple 24×24 line drawings in the current text
  // colour, drawn for this app (no icon font, no external asset). Icons are
  // decoration: the control next to them always has its own text or
  // aria-label, so every icon is aria-hidden.
  export const ICONS = {
    overview: "M4 11.5 12 5l8 6.5V19a1 1 0 0 1-1 1h-4.5v-5h-5v5H5a1 1 0 0 1-1-1z",
    cloud: "M7.5 18.5h9.8a3.7 3.7 0 0 0 .5-7.37A5.5 5.5 0 0 0 7.2 9.6 4.45 4.45 0 0 0 7.5 18.5z",
    backup: "M4 7.5h16M5.5 7.5V18a1.5 1.5 0 0 0 1.5 1.5h10a1.5 1.5 0 0 0 1.5-1.5V7.5M4.5 4.5h15v3h-15zM10 11.5h4",
    account: "M12 12a3.75 3.75 0 1 0 0-7.5 3.75 3.75 0 0 0 0 7.5zM4.75 19.5c.9-3.3 3.75-5 7.25-5s6.35 1.7 7.25 5",
    settings:
      "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 13.5l1.4 1.1-1.8 3.1-1.7-.6a7 7 0 0 1-1.9 1.1l-.3 1.8h-3.6l-.3-1.8a7 7 0 0 1-1.9-1.1l-1.7.6-1.8-3.1 1.4-1.1a7 7 0 0 1 0-3L3.8 9.4l1.8-3.1 1.7.6a7 7 0 0 1 1.9-1.1l.3-1.8h3.6l.3 1.8a7 7 0 0 1 1.9 1.1l1.7-.6 1.8 3.1-1.4 1.1a7 7 0 0 1 0 3z",
    plus: "M12 5v14M5 12h14",
    folder: "M3.5 7A1.5 1.5 0 0 1 5 5.5h4.2l2 2.2H19A1.5 1.5 0 0 1 20.5 9.2V17A1.5 1.5 0 0 1 19 18.5H5A1.5 1.5 0 0 1 3.5 17z",
    file: "M7 3.5h6.5l4.5 4.5V19a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5zM13.5 3.5V8H18",
    upload: "M12 15.5V4.5M7.5 9 12 4.5 16.5 9M4.5 15v3a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-3",
    "folder-upload":
      "M3.5 7A1.5 1.5 0 0 1 5 5.5h4.2l2 2.2H19A1.5 1.5 0 0 1 20.5 9.2V17A1.5 1.5 0 0 1 19 18.5H5A1.5 1.5 0 0 1 3.5 17zM12 16v-5.5M9.5 13 12 10.5l2.5 2.5",
    "folder-plus":
      "M3.5 7A1.5 1.5 0 0 1 5 5.5h4.2l2 2.2H19A1.5 1.5 0 0 1 20.5 9.2V17A1.5 1.5 0 0 1 19 18.5H5A1.5 1.5 0 0 1 3.5 17zM12 10.5v5.5M9.25 13.25h5.5",
    download: "M12 4.5v11M7.5 11 12 15.5 16.5 11M4.5 15v3a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-3",
    refresh: "M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4.5v4h-4",
    "arrow-up": "M12 19V5M6 11l6-6 6 6",
    "arrow-left": "M19 12H5M11 6l-6 6 6 6",
    search: "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM15.5 15.5 20 20",
    filter: "M4 6h16M7 12h10M10 18h4",
    sort: "M8 5v14M4.5 15.5 8 19l3.5-3.5M16 19V5M12.5 8.5 16 5l3.5 3.5",
    trash: "M4.5 7h15M9.5 7V4.5h5V7M6.5 7l.9 11.6a1.5 1.5 0 0 0 1.5 1.4h6.2a1.5 1.5 0 0 0 1.5-1.4L17.5 7",
    copy: "M9 9h9.5v11H9zM15 9V4.5H5.5V15H9",
    move: "M5 12h13M13 7l5 5-5 5",
    edit: "M14.5 5.5l4 4L9 19H5v-4zM12.5 7.5l4 4",
    star: "M12 4.5l2.3 4.7 5.2.75-3.75 3.65.9 5.15L12 16.3l-4.65 2.45.9-5.15L4.5 9.95l5.2-.75z",
    close: "M6.5 6.5l11 11M17.5 6.5l-11 11",
    more: "M6 12h.01M12 12h.01M18 12h.01",
    check: "M5 12.5 10 17.5 19 7",
    alert: "M12 4.5 21 19.5H3zM12 10v4M12 17h.01",
    info: "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM12 11v5.5M12 7.75h.01",
    sidebar: "M4.5 5.5h15v13h-15zM9.5 5.5v13",
    usage: "M4.5 19.5h15M7 19.5v-7M12 19.5V5.5M17 19.5v-10",
    snapshot: "M12 7.5V12l3 2M4.6 12a7.4 7.4 0 1 0 2.2-5.25M4.5 4.5v3.25h3.25",
    "chevron-right": "M9.5 6l6 6-6 6",
    "chevron-down": "M6 9.5l6 6 6-6",
    link: "M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1",
    restore: "M4.5 9.5h10a5 5 0 0 1 0 10H9M8.5 5.5l-4 4 4 4",
    sun: "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4",
    moon: "M19.5 14.5A7.5 7.5 0 0 1 9.5 4.5a7.5 7.5 0 1 0 10 10z",
    monitor: "M3.5 5h17v11h-17zM8.5 20h7M12 16v4",
    key: "M14.5 9.5a4 4 0 1 1-1.2-2.8M13.3 6.7 20 13.4V16h-2.6v-2.1h-2.1v-2.1",
    lock: "M6.5 10.5h11v9h-11zM8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5",
    clock: "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM12 7.5V12l3 2",
    calendar: "M5 5.5h14a1 1 0 0 1 1 1V19a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6.5a1 1 0 0 1 1-1zM4 10h16M8 3.5v4M16 3.5v4",
    eye: "M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 14.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5z",
    sync: "M4.5 12a7.5 7.5 0 0 1 12.8-5.3l2.2 2.3M19.5 12a7.5 7.5 0 0 1-12.8 5.3L4.5 15M19.5 4.5V9H15M4.5 19.5V15H9",
    feature: "M5 5h6v6H5zM13 5h6v6h-6zM5 13h6v6H5zM13 16h6M16 13v6",
    bucket: "M5 7c0-1.4 3.1-2.5 7-2.5s7 1.1 7 2.5-3.1 2.5-7 2.5S5 8.4 5 7zM5 7l1.6 11.2c.2 1.2 2.6 2.3 5.4 2.3s5.2-1.1 5.4-2.3L19 7",
    history: "M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9M4.5 4.5V9H9M12 8v4.5l3 1.5",
    external: "M13.5 4.5h6v6M19.5 4.5l-8 8M17.5 13.5v5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1h5",
    power: "M12 3.5v8M7 6.6a7 7 0 1 0 10 0",
    pointer: "M6.5 3.5 18 11l-5.2 1.3 3 6.1-2.4 1.2-3-6.1-3.9 3.6z",
    record: "M12 18.5a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13z",
    play: "M8 5.5v13l10.5-6.5z",
    pause: "M8.5 5.5v13M15.5 5.5v13",
    stop: "M6.5 6.5h11v11h-11z",
    keyboard: "M3.5 7h17v10h-17zM7 10.5h.01M10.5 10.5h.01M14 10.5h.01M17.5 10.5h.01M8 14h8",
    macro: "M4.5 6.5h9M4.5 11.5h9M4.5 16.5h6M16 13.5v6l4.5-3z",
    profile: "M12 4.5 20.5 9 12 13.5 3.5 9zM3.5 13l8.5 4.5 8.5-4.5",
    target: "M12 19.5a7.5 7.5 0 1 0 0-15 7.5 7.5 0 0 0 0 15zM12 2.5v4M12 17.5v4M2.5 12h4M17.5 12h4",
    "arrow-down": "M12 5v14M6 13l6 6 6-6",
    // The gaming notes overlay (ADR-052).
    note: "M6.5 3.5h11A1.5 1.5 0 0 1 19 5v14a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19V5a1.5 1.5 0 0 1 1.5-1.5zM8.5 8h7M8.5 12h7M8.5 16h4",
    game: "M7 7.5h10a4.5 4.5 0 0 1 4.4 5.5l-.9 3.8a2 2 0 0 1-3.5.8l-1.8-2.1H8.8L7 17.6a2 2 0 0 1-3.5-.8L2.6 13A4.5 4.5 0 0 1 7 7.5zM7.5 10v3.5M5.75 11.75h3.5M15.5 11h.01M17.5 13h.01",
    pin: "M9 4.5h6M10 4.5v5.25L7 13.5h10l-3-3.75V4.5M12 13.5v6",
    "chevron-up": "M6 14.5l6-6 6 6",
    passive: "M6.5 3.5 18 11l-5.2 1.3 3 6.1-2.4 1.2-3-6.1-3.9 3.6zM3.5 20.5l17-17",
    opacity: "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM12 3.5v17M12 8h4.75M12 12h7M12 16h4.75",
    grip: "M19.5 13.5l-6 6M19.5 8.5l-11 11M19.5 18.5l-1 1",
    bold: "M7.5 4.5h5.25a3.5 3.5 0 0 1 0 7H7.5zM7.5 11.5h6a3.75 3.75 0 0 1 0 7.5h-6z",
    italic: "M10.5 4.5h7M6.5 19.5h7M14 4.5l-4 15",
    strike: "M5 12h14M16.25 7.5c-.6-1.8-2.3-3-4.25-3-2.4 0-4.25 1.4-4.25 3.3 0 1 .4 1.7 1.2 2.2M7.75 16.5c.6 1.8 2.3 3 4.5 3 2.4 0 4.25-1.4 4.25-3.4",
    // The volume mixer (ADR-066).
    volume: "M4.5 9.5h3l4.5-4v13l-4.5-4h-3zM15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11",
    "volume-off": "M4.5 9.5h3l4.5-4v13l-4.5-4h-3zM16 9.5l5 5M21 9.5l-5 5",
    "list-bullet": "M10 6.5h9.5M10 12h9.5M10 17.5h9.5M5 6.5h.01M5 12h.01M5 17.5h.01",
    "list-number": "M10.5 6.5h9M10.5 12h9M10.5 17.5h9M4.5 5l1.5-1v5M4.5 15h2.5l-2.5 3.5h2.75",
    checklist: "M4 6.5l1.75 1.75L9 5M11.5 6.5h8M4 13l1.75 1.75L9 11.5M11.5 13h8M11.5 18.5h8M4.75 18.5h3.5",
    emoji: "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM8.75 14.25c.8 1.2 1.9 1.75 3.25 1.75s2.45-.55 3.25-1.75M9.25 9.75h.01M14.75 9.75h.01",
    heading: "M6.5 4.5v15M17.5 4.5v15M6.5 12h11",
    // The Network page (ADR-076): a globe.
    network: "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM3.5 12h17M12 3.5c2.4 2.3 3.6 5.1 3.6 8.5s-1.2 6.2-3.6 8.5c-2.4-2.3-3.6-5.1-3.6-8.5s1.2-6.2 3.6-8.5z",
    // Its map (ADR-077).
    router: "M4 13.5h16v5.5H4zM8 13.5V6M16 13.5V6M7.5 16.25h.01M11 16.25h.01",
    server: "M4.5 5h15v6h-15zM4.5 13h15v6h-15zM8 8h.01M8 16h.01",
    // The Performance page (ADR-082): a gauge.
    performance: "M5.5 18a8.5 8.5 0 1 1 13 0M12 14.5l3.5-4.5M12 14.5h.01",
    // The Backpack (ADR-074).
    backpack:
      "M9.5 7.5V6a2.5 2.5 0 0 1 5 0v1.5M6.5 7.5h11A1.5 1.5 0 0 1 19 9v10a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19V9a1.5 1.5 0 0 1 1.5-1.5zM8.5 13.5h7v4h-7zM10.5 15.5h3",
  } as const;

  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  interface Props {
    name: IconName;
    /** Pixel size; the token sizes are 14, 16 and 20. */
    size?: number;
    /** Filled shape (the star of a favourite). */
    filled?: boolean;
  }

  let { name, size = 16, filled = false }: Props = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill={filled ? "currentColor" : "none"}
  stroke="currentColor"
  stroke-width="1.75"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"><path d={ICONS[name]} /></svg
>

<style>
  .icon {
    flex: none;
    display: inline-block;
    vertical-align: middle;
  }
</style>
