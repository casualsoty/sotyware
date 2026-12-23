// The dashboard's places. Navigation is local state in App.svelte: the page
// is never reloaded, and the Overview is what the dashboard opens with.

export type Section = "overview" | "autoclicker" | "backups" | "cloud-storage" | "network" | "notes" | "performance" | "volume-mixer" | "backpack" | "account" | "settings";

export type SettingsTab = "general" | "features" | "overlay" | "about";

export type AutoclickerTab = "overview" | "clicker" | "recorder" | "macros" | "profiles" | "settings";

export type BucketTab = "files" | "usage" | "snapshots" | "sync";

/** Somewhere the sidebar, its search or an Overview card leads: a page and,
 * where given, the part of it to show. */
export interface Target {
  section: Section;
  settingsTab?: SettingsTab;
  autoclickerTab?: AutoclickerTab;
  /** A tab of a bucket: `account`'s, or the one the shell picks. */
  bucketTab?: BucketTab;
  /** The storage account whose bucket to open. */
  account?: string;
  /** Open the add-account form. */
  addAccount?: boolean;
  /** The id of the element to scroll to and focus. */
  anchor?: string;
}

export const SECTION_TITLES: Record<Section, string> = {
  overview: "Overview",
  autoclicker: "Autoclicker",
  backups: "Backups",
  "cloud-storage": "Cloud Storage",
  network: "Network",
  notes: "Notes",
  performance: "Performance",
  "volume-mixer": "Volume Mixer",
  backpack: "Backpack",
  account: "Account",
  settings: "Settings",
};

/** Keyboard shortcuts of the shell, with Ctrl (Windows, Linux) or ⌘
 * (macOS): 1–8 switch between the pages in the sidebar's order (its links
 * to a part of a page have no key), comma opens Settings. Typing in a field
 * is never taken over: only modified keys count. */
export function shellShortcut(e: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): Section | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) {
    return null;
  }
  switch (e.key) {
    case "1":
      return "overview";
    case "2":
      return "autoclicker";
    case "3":
      return "backups";
    case "4":
      return "cloud-storage";
    case "5":
      return "network";
    case "6":
      return "notes";
    case "7":
      return "performance";
    case "8":
      return "volume-mixer";
    case ",":
      return "settings";
    default:
      return null;
  }
}

/** Ctrl+K (⌘K) goes to the sidebar's search. */
export function searchShortcut(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): boolean {
  return (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k";
}
