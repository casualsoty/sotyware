// The dashboard's colour theme (ADR-035): follow the system, or always light
// or dark. The choice is kept twice: in the webview's own storage, read
// synchronously before the first paint so the page never flashes the other
// theme, and by Rust (`appearance_theme`, `set_appearance_theme`), which the
// sotyware account syncs to the user's other computers (ADR-058); after the
// first paint the two are brought together, Rust's copy winning. It is
// mirrored to the native window so its title bar matches (Windows, macOS,
// GTK). Storage that is missing or throws (a private profile, cleared data)
// only means the system theme is used.
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** #[tauri::command]s in src-tauri/src/features/mod.rs. */
export const APPEARANCE_THEME = "appearance_theme";
export const SET_APPEARANCE_THEME = "set_appearance_theme";

export type ThemeChoice = "system" | "light" | "dark";

export const THEME_CHOICES: readonly { id: ThemeChoice; label: string }[] = [
  { id: "system", label: "System" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
];

/** The storage key; versioned so a future format can ignore old values. */
export const THEME_KEY = "sotyware.theme.v1";

function isChoice(value: unknown): value is ThemeChoice {
  return value === "system" || value === "light" || value === "dark";
}

/** The saved choice, or "system" when none (or an unreadable one) is stored. */
export function loadTheme(storage: Pick<Storage, "getItem"> | null = safeStorage()): ThemeChoice {
  try {
    const value = storage?.getItem(THEME_KEY) ?? null;
    return isChoice(value) ? value : "system";
  } catch {
    return "system";
  }
}

/** Saves `choice`; false if the webview refused to store it (it still
 * applies for this session). */
export function saveTheme(choice: ThemeChoice, storage: Pick<Storage, "setItem" | "removeItem"> | null = safeStorage()): boolean {
  try {
    if (storage === null) {
      return false;
    }
    if (choice === "system") {
      storage.removeItem(THEME_KEY);
    } else {
      storage.setItem(THEME_KEY, choice);
    }
    return true;
  } catch {
    return false;
  }
}

/** Sets the page's colours: `data-theme` on <html> overrides the system's
 * `prefers-color-scheme` (tokens.css); "system" removes it. */
export function applyTheme(choice: ThemeChoice, root: HTMLElement = document.documentElement): void {
  if (choice === "system") {
    delete root.dataset["theme"];
  } else {
    root.dataset["theme"] = choice;
  }
}

/** Asks the native window to use the same theme (title bar, native
 * controls); `null` follows the system. A refusal is harmless: only the
 * title bar keeps the system's colours. */
export async function applyWindowTheme(choice: ThemeChoice): Promise<void> {
  try {
    await getCurrentWindow().setTheme(choice === "system" ? null : choice);
  } catch {
    // No window (tests, the browser preview) or the permission is missing.
  }
}

/** The theme Rust keeps, or null if none was ever chosen or synced on this
 * computer. Throws if Rust cannot be asked. */
export async function storedTheme(): Promise<ThemeChoice | null> {
  const value: unknown = await invoke(APPEARANCE_THEME);
  return isChoice(value) ? value : null;
}

/** Gives Rust the user's choice, so it syncs; false if Rust refused it. */
export async function storeTheme(choice: ThemeChoice): Promise<boolean> {
  try {
    await invoke(SET_APPEARANCE_THEME, { theme: choice });
    return true;
  } catch {
    return false;
  }
}

/** Brings the page's copy and Rust's together and returns the theme in
 * effect. Rust's wins (it may have been synced from another computer); a
 * choice made before Rust kept one is handed to Rust once. */
export async function reconcileTheme(
  storage: Pick<Storage, "getItem" | "setItem" | "removeItem"> | null = safeStorage(),
  root: HTMLElement = document.documentElement,
): Promise<ThemeChoice> {
  const local = loadTheme(storage);
  let stored: ThemeChoice | null;
  try {
    stored = await storedTheme();
  } catch {
    return local;
  }
  if (stored === null) {
    if (local !== "system") {
      await storeTheme(local);
    }
    return local;
  }
  if (stored !== local) {
    applyTheme(stored, root);
    void applyWindowTheme(stored);
    saveTheme(stored, storage);
  }
  return stored;
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
