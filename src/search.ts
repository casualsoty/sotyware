// The sidebar's search: what can be found (pages, features, settings,
// storage accounts), where each result leads, and the matching. Pure: the
// shell opens the chosen `Target`. A setting added to a page gets a line in
// PLACES; search.test.ts checks that every anchor exists.
import type { AccountInfo } from "./cloud";
import type { FeatureInfo } from "./features";
import type { IconName } from "./Icon.svelte";
import type { Target } from "./navigation";

export interface SearchEntry {
  id: string;
  title: string;
  /** Where it is, shown under the title ("Settings › General"). */
  where: string;
  icon: IconName;
  /** Other words it is found by. */
  keywords: string;
  target: Target;
}

const PAGE = "Page";
const GENERAL = "Settings › General";
const OVERLAY = "Settings › Notes overlay";
const ABOUT = "Settings › About & updates";

function overlaySetting(id: string, title: string, keywords: string, anchor: string): SearchEntry {
  return { id, title, where: OVERLAY, icon: "game", keywords, target: { section: "settings", settingsTab: "overlay", anchor } };
}

/** Everything found that does not depend on the user's data. Pages first:
 * equal matches keep this order. */
export const PLACES: readonly SearchEntry[] = [
  { id: "overview", title: "Overview", where: PAGE, icon: "overview", keywords: "home start dashboard", target: { section: "overview" } },
  { id: "autoclicker", title: "Autoclicker", where: PAGE, icon: "pointer", keywords: "automatic clicks mouse keyboard macros automation", target: { section: "autoclicker" } },
  { id: "backpack", title: "Backpack", where: PAGE, icon: "backpack", keywords: "coins gold inventory items slots", target: { section: "backpack" } },
  { id: "backups", title: "Backups", where: PAGE, icon: "backup", keywords: "backup jobs snapshots restore copy schedule", target: { section: "backups" } },
  { id: "calendar", title: "Calendar", where: "Overview", icon: "calendar", keywords: "google events today agenda", target: { section: "overview", anchor: "overview-calendar" } },
  { id: "cloud-storage", title: "Cloud Storage", where: PAGE, icon: "cloud", keywords: "buckets files upload download s3 backblaze b2 hetzner nas accounts", target: { section: "cloud-storage" } },
  { id: "folder-sync", title: "Folder Sync", where: "Cloud Storage › Sync", icon: "sync", keywords: "synchronise synchronize folder bucket computer", target: { section: "cloud-storage", bucketTab: "sync" } },
  { id: "network", title: "Network", where: PAGE, icon: "network", keywords: "internet download upload speed traffic", target: { section: "network" } },
  { id: "notes", title: "Notes", where: PAGE, icon: "note", keywords: "markdown checklists text", target: { section: "notes" } },
  { id: "notes-overlay", title: "Notes Overlay", where: OVERLAY, icon: "game", keywords: "gaming overlay window above game", target: { section: "settings", settingsTab: "overlay" } },
  { id: "performance", title: "Performance", where: PAGE, icon: "performance", keywords: "resources usage cpu processor memory ram processes lightweight monitor battery", target: { section: "performance" } },
  { id: "volume-mixer", title: "Volume Mixer", where: PAGE, icon: "volume", keywords: "sound audio mute programs output", target: { section: "volume-mixer" } },
  { id: "account", title: "Account", where: PAGE, icon: "account", keywords: "sotyware account sign in sign out register password recovery key devices encrypted sync delete", target: { section: "account" } },
  { id: "account-server", title: "Account server", where: "Account", icon: "account", keywords: "own server nas home self-hosted address fingerprint update server", target: { section: "account" } },
  { id: "settings", title: "Settings", where: PAGE, icon: "settings", keywords: "preferences options configuration", target: { section: "settings", settingsTab: "general" } },

  { id: "theme", title: "Theme", where: GENERAL, icon: "sun", keywords: "appearance dark light system mode colours colors", target: { section: "settings", settingsTab: "general", anchor: "appearance-heading" } },
  { id: "closing", title: "Closing the window", where: GENERAL, icon: "monitor", keywords: "system tray menu bar background hide quit", target: { section: "settings", settingsTab: "general", anchor: "window-heading" } },
  { id: "keyboard", title: "Keyboard shortcuts", where: GENERAL, icon: "keyboard", keywords: "hotkeys keys ctrl", target: { section: "settings", settingsTab: "general", anchor: "window-heading" } },
  { id: "features", title: "Features", where: "Settings › Features", icon: "feature", keywords: "turn on off enable disable", target: { section: "settings", settingsTab: "features" } },
  { id: "updates", title: "Updates", where: ABOUT, icon: "refresh", keywords: "check for updates new version release notes about", target: { section: "settings", settingsTab: "about", anchor: "updates-heading" } },
  { id: "disk", title: "Disk space", where: ABOUT, icon: "usage", keywords: "app size storage taken megabytes cache", target: { section: "settings", settingsTab: "about", anchor: "disk-heading" } },
  { id: "feedback", title: "Feedback", where: ABOUT, icon: "external", keywords: "report bug problem suggestion privacy notice github help", target: { section: "settings", settingsTab: "about", anchor: "feedback-heading" } },

  overlaySetting("overlay-opacity", "Background opacity", "overlay transparent see-through", "overlay-opacity"),
  overlaySetting("overlay-text-size", "Text size", "overlay font bigger smaller", "overlay-text-size"),
  overlaySetting("overlay-mode", "Mode when it starts", "overlay interactive passive click-through", "overlay-mode"),
  overlaySetting("overlay-place", "Size and place", "overlay width height position corner opens at", "overlay-width"),
  overlaySetting("overlay-new-note", "A new note starts", "overlay checklist empty", "overlay-new-note"),
  overlaySetting("overlay-programs", "Notes for each program", "overlay games", "overlay-programs-heading"),
  overlaySetting("overlay-shortcuts", "Overlay shortcuts", "hotkeys keys keyboard", "overlay-shortcuts-heading"),
  overlaySetting("overlay-reset", "Reset overlay settings", "default", "overlay-reset-heading"),

  { id: "clicker", title: "Clicker", where: "Autoclicker", icon: "pointer", keywords: "click speed interval mouse button repeat position", target: { section: "autoclicker", autoclickerTab: "clicker" } },
  { id: "recorder", title: "Recorder", where: "Autoclicker", icon: "record", keywords: "record macro mouse keyboard", target: { section: "autoclicker", autoclickerTab: "recorder" } },
  { id: "macros", title: "Macros", where: "Autoclicker", icon: "macro", keywords: "playback editor import export library", target: { section: "autoclicker", autoclickerTab: "macros" } },
  { id: "profiles", title: "Profiles", where: "Autoclicker", icon: "profile", keywords: "autoclicker profile", target: { section: "autoclicker", autoclickerTab: "profiles" } },
  { id: "autoclicker-shortcuts", title: "Autoclicker shortcuts", where: "Autoclicker › Settings", icon: "keyboard", keywords: "hotkeys keys keyboard emergency stop", target: { section: "autoclicker", autoclickerTab: "settings", anchor: "automation-shortcuts-heading" } },
  { id: "autoclicker-safety", title: "Autoclicker safety", where: "Autoclicker › Settings", icon: "settings", keywords: "corner countdown wait before starting", target: { section: "autoclicker", autoclickerTab: "settings", anchor: "automation-safety-heading" } },

  { id: "gw2-backup", title: "Guild Wars 2 backup", where: "Backups", icon: "game", keywords: "gw2 add-ons addons arcdps keybinds screenshots", target: { section: "backups" } },
  { id: "add-account", title: "Add storage account", where: "Cloud Storage", icon: "plus", keywords: "connect bucket new backblaze hetzner nas s3", target: { section: "cloud-storage", addAccount: true } },
  { id: "usage", title: "Usage & costs", where: "Cloud Storage", icon: "usage", keywords: "storage size price estimate bill", target: { section: "cloud-storage", bucketTab: "usage" } },
  { id: "snapshots", title: "Snapshots & backups", where: "Cloud Storage", icon: "snapshot", keywords: "bucket snapshot", target: { section: "cloud-storage", bucketTab: "snapshots" } },

  { id: "network-live", title: "Speed now", where: "Network", icon: "network", keywords: "live download upload", target: { section: "network", anchor: "network-live" } },
  { id: "network-map", title: "Network map", where: "Network", icon: "router", keywords: "route trace traceroute ping steps hops router world location city", target: { section: "network", anchor: "network-map" } },
  { id: "network-speed", title: "Speed test", where: "Network", icon: "network", keywords: "internet bandwidth latency cloudflare", target: { section: "network", anchor: "network-speed" } },
  { id: "network-usage", title: "Data used", where: "Network", icon: "usage", keywords: "traffic history month day usage", target: { section: "network", anchor: "network-usage" } },
  { id: "network-connections", title: "Connections", where: "Network", icon: "link", keywords: "programs ports", target: { section: "network", anchor: "network-connections" } },
  { id: "network-interfaces", title: "Interfaces", where: "Network", icon: "network", keywords: "ip address gateway dns wi-fi ethernet adapter", target: { section: "network", anchor: "network-interfaces" } },
];

/** Everything that can be found now: the places, each feature's switch and
 * the user's storage accounts. */
export function searchEntries(features: readonly FeatureInfo[] | null, accounts: readonly AccountInfo[] | null): SearchEntry[] {
  return [
    ...PLACES,
    ...(accounts ?? []).map(
      (a): SearchEntry => ({
        id: `account:${a.id}`,
        title: a.label,
        where: "Storage account",
        icon: "bucket",
        keywords: `${a.bucket ?? ""} ${a.providerName ?? a.provider}`,
        target: { section: "cloud-storage", account: a.id },
      }),
    ),
    ...(features ?? []).map(
      (f): SearchEntry => ({
        id: `feature:${f.id}`,
        title: f.name,
        where: `Settings › Features · ${f.enabled ? "On" : "Off"}`,
        icon: "feature",
        keywords: `${f.description} turn on off enable disable`,
        target: { section: "settings", settingsTab: "features", anchor: `feature-${f.id}` },
      }),
    ),
  ];
}

/** Lowercase, without accents. */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

function wordStart(text: string, term: string): boolean {
  return text.split(/[^\p{L}\p{N}]+/u).some((w) => w.startsWith(term));
}

/** How well one word of the query matches; lower is better, null: not. */
function rank(title: string, rest: string, term: string): number | null {
  if (title.startsWith(term)) return 0;
  if (wordStart(title, term)) return 1;
  if (title.includes(term)) return 2;
  if (wordStart(rest, term)) return 3;
  if (rest.includes(term)) return 4;
  return null;
}

/** The entries every word of `query` matches, best first. */
export function search(entries: readonly SearchEntry[], query: string): SearchEntry[] {
  const terms = fold(query).split(/\s+/).filter((t) => t !== "");
  if (terms.length === 0) {
    return [];
  }
  const found: { entry: SearchEntry; score: number }[] = [];
  for (const entry of entries) {
    const title = fold(entry.title);
    const rest = fold(`${entry.where} ${entry.keywords}`);
    let score = 0;
    let all = true;
    for (const term of terms) {
      const r = rank(title, rest, term);
      if (r === null) {
        all = false;
        break;
      }
      score += r;
    }
    if (all) {
      found.push({ entry, score });
    }
  }
  // Array.prototype.sort is stable: equal matches keep the entries' order.
  return found.sort((a, b) => a.score - b.score).map((f) => f.entry);
}
