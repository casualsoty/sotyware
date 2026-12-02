// Settings › Notes overlay (ADR-052), headless with Tauri's IPC mocks:
// what it shows of the overlay's status and settings, what each control
// saves, the shortcut table's states, the programs whose notes it keeps
// apart (ADR-055), and the reset. The overlay's own page is tested in
// NotesOverlay.test.ts, the rules in src-tauri.
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import NotesOverlaySettings from "./NotesOverlaySettings.svelte";
import { parseSettings, parseStatus } from "./notesOverlay";
import { OverlayModel } from "./overlayModel.svelte";

interface FakeChannel {
  onmessage: (message: unknown) => void;
}

let calls: { cmd: string; payload: Record<string, unknown> }[];
let current: Record<string, unknown>;
let cfg: Record<string, unknown>;
let channel: FakeChannel | null;
let failNext: { cmd: string; error: unknown } | null;
/** When set, each save waits here until `answer()` answers it, oldest
 * first; otherwise Rust's answer comes at once. */
let held: ((error?: unknown) => void)[] | null;
let app: ReturnType<typeof mount> | undefined;
let model: OverlayModel;
let root: HTMLElement;

const KEYS = [
  { code: "F1", label: "F1", kind: "function" },
  { code: "F2", label: "F2", kind: "function" },
  { code: "F3", label: "F3", kind: "function" },
  { code: "F4", label: "F4", kind: "function" },
  { code: "F5", label: "F5", kind: "function" },
  { code: "F9", label: "F9", kind: "function" },
  { code: "KeyN", label: "N", kind: "layout" },
  { code: "ControlLeft", label: "Left Ctrl", kind: "modifier" },
];

function settings(over: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    formatVersion: 1,
    opacity: 88,
    textSize: "medium",
    width: 360,
    height: 440,
    anchor: "top-right",
    rememberPlacement: true,
    defaultMode: "interactive",
    showAtStartup: false,
    newNote: "blank",
    openNote: "last",
    shortcuts: {
      "toggle-visible": { chord: "Ctrl+Shift+F1", enabled: true },
      "toggle-mode": { chord: "Ctrl+Shift+F2", enabled: true },
      "new-note": { chord: "Ctrl+Shift+F3", enabled: true },
      "previous-note": { chord: "Ctrl+Shift+F4", enabled: false },
      "next-note": { chord: null, enabled: false },
    },
    programs: [],
    ...over,
  };
}

function config(): Record<string, unknown> {
  return {
    settings: settings(),
    suggestions: {
      "toggle-visible": "Ctrl+Shift+F1",
      "toggle-mode": "Ctrl+Shift+F2",
      "new-note": "Ctrl+Shift+F3",
      "previous-note": "Ctrl+Shift+F4",
      "next-note": "Ctrl+Shift+F5",
    },
    keys: KEYS,
    limits: {
      minWidth: 240,
      minHeight: 160,
      maxWidth: 1600,
      maxHeight: 1600,
      minOpacity: 20,
      maxOpacity: 100,
      maxNotes: 500,
      maxTitleChars: 120,
      maxBodyChars: 50000,
      maxPrograms: 50,
      maxProgramNameChars: 80,
    },
  };
}

function hotkey(action: string, chord: string, registered = true, error: string | null = null): Record<string, unknown> {
  return { action, label: action, chord, keys: chord.replaceAll("+", " + "), registered, error };
}

function status(over: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    seq: 1,
    running: true,
    visible: true,
    mode: "interactive",
    collapsed: false,
    opacity: 88,
    textSize: "medium",
    activeNote: null,
    activeSeq: 0,
    notesSeq: 0,
    dashboardNotesSeq: 0,
    focusSeq: 0,
    focusTarget: "content",
    settingsSeq: 0,
    noteCount: 3,
    hotkeys: [
      hotkey("toggle-visible", "Ctrl+Shift+F1"),
      hotkey("toggle-mode", "Ctrl+Shift+F2"),
      hotkey("new-note", "Ctrl+Shift+F3", false, "Not registered: another program uses this shortcut"),
    ],
    shortcutsNote: null,
    program: null,
    front: null,
    recentPrograms: [],
    programsSeq: 0,
    frontNote: null,
    notice: null,
    storageError: null,
    ...over,
  };
}

function send(over: Record<string, unknown>): void {
  current = { ...current, ...over, seq: (current["seq"] as number) + 1 };
  channel?.onmessage(current);
  flushSync();
}

beforeEach(() => {
  calls = [];
  current = status();
  cfg = config();
  channel = null;
  failNext = null;
  held = null;
  mockWindows("main");
  mockIPC((cmd, payload) => {
    const p = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, payload: p });
    if (failNext !== null && failNext.cmd === cmd) {
      const e = failNext.error;
      failNext = null;
      throw e;
    }
    switch (cmd) {
      case "watch_overlay":
        channel = p["onEvent"] as FakeChannel;
        channel.onmessage(current);
        return 4;
      case "overlay_config":
        return cfg;
      case "save_overlay_settings": {
        // As Rust does: a program saved without an id gets one.
        const store = (): unknown => {
          const sent = p["settings"] as Record<string, unknown>;
          const programs = ((sent["programs"] ?? []) as Record<string, unknown>[]).map((q, i) => (q["id"] === "" ? { ...q, id: `program-${i + 1}` } : q));
          const saved = { ...sent, programs };
          cfg = { ...cfg, settings: saved };
          return saved;
        };
        const waiting = held;
        if (waiting !== null) {
          return new Promise((resolve, reject) => {
            waiting.push((error) => (error === undefined ? resolve(store()) : reject(error)));
          });
        }
        return store();
      }
      case "reset_overlay":
        cfg = config();
        return settings();
      case "set_overlay_visible":
        current = { ...current, visible: p["visible"], seq: (current["seq"] as number) + 1 };
        return current;
      case "set_overlay_mode":
        current = { ...current, mode: p["mode"], seq: (current["seq"] as number) + 1 };
        return current;
      case "set_feature_enabled":
        // As Rust does: turned on by the user, the overlay shows at once.
        current = { ...current, running: p["enabled"], visible: p["enabled"], seq: (current["seq"] as number) + 1 };
        channel?.onmessage(current);
        return {
          feature: {
            id: "notes-overlay",
            name: "Gaming notes overlay",
            description: "",
            version: "0.1.0",
            state: p["enabled"] ? "running" : "disabled",
            enabled: p["enabled"],
            error: null,
          },
          saveError: null,
        };
      default:
        return null;
    }
  });
});

afterEach(() => {
  if (app) {
    unmount(app);
    app = undefined;
  }
  model?.stop();
  clearMocks();
  document.body.innerHTML = "";
});

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    flushSync();
  }
}

async function render(): Promise<HTMLElement> {
  model = new OverlayModel();
  await model.start();
  root = document.createElement("div");
  document.body.append(root);
  app = mount(NotesOverlaySettings, { target: root, props: { model } });
  flushSync();
  await settle();
  return root;
}

function button(label: string): HTMLButtonElement {
  const b = [...document.querySelectorAll("button")].find(
    (x) => x.textContent?.trim() === label || x.getAttribute("aria-label") === label,
  );
  if (!b) {
    throw new Error(`no button "${label}"`);
  }
  return b;
}

function saved(): Record<string, unknown>[] {
  return calls.filter((c) => c.cmd === "save_overlay_settings").map((c) => c.payload["settings"] as Record<string, unknown>);
}

function choose(id: string, value: string): void {
  const select = root.querySelector<HTMLSelectElement>(`#${id}`);
  if (!select) {
    throw new Error(`no ${id}`);
  }
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}

/** Answers the oldest save still waiting: stored, or refused with `error`. */
async function answer(error?: unknown): Promise<void> {
  const next = held?.shift();
  if (next === undefined) {
    throw new Error("no save is waiting");
  }
  next(error);
  await settle();
}

/** The page's controls that are disabled, by id or name. */
function disabledControls(): string[] {
  return [...root.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLButtonElement>("input, select, button")]
    .filter((el) => el.disabled)
    .map((el) => el.id || el.getAttribute("aria-label") || el.textContent?.trim() || el.tagName);
}

function rows(): string[][] {
  return [...root.querySelectorAll("table.shortcuts tr")].map((tr) => [
    tr.querySelector("th")?.textContent?.trim() ?? "",
    tr.querySelector("td.state")?.textContent?.trim() ?? "",
  ]);
}

describe("turning it on and off", () => {
  it("off, it says so and turns the feature on", async () => {
    current = status({ running: false, visible: false, hotkeys: [] });
    await render();
    expect(root.querySelector("[role='status']")?.textContent).toContain("Off.");
    button("Turn on").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "set_feature_enabled").map((c) => c.payload)).toEqual([
      { id: "notes-overlay", enabled: true },
    ]);
    expect(root.querySelector("[role='status']")?.textContent).toContain("Shown");
  });

  it("on, it shows and hides the overlay, switches the mode and turns it off", async () => {
    await render();
    expect(root.querySelector("[role='status']")?.textContent).toMatch(/Shown\s*, interactive\s*· 3 notes/);
    button("Hide overlay").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "set_overlay_visible").map((c) => c.payload)).toEqual([{ visible: false }]);
    button("Show overlay").click();
    await settle();
    button("Make passive").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "set_overlay_mode").map((c) => c.payload)).toEqual([{ mode: "passive" }]);
    expect(root.textContent).toContain("Switch it back with Ctrl + Shift + F2, or here.");
    button("Make interactive").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "set_overlay_mode").at(-1)?.payload).toEqual({ mode: "interactive" });
    button("Turn off").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "set_feature_enabled").map((c) => c.payload)).toEqual([
      { id: "notes-overlay", enabled: false },
    ]);
  });

  it("passive without a mode shortcut, it says to switch back here", async () => {
    current = status({ mode: "passive", hotkeys: [] });
    await render();
    expect(root.textContent).toContain("Switch it back here.");
  });

  it("says when no global shortcut can work on this system", async () => {
    current = status({ shortcutsNote: "this desktop session uses Wayland, which does not let applications register global shortcuts" });
    await render();
    expect(root.querySelector(".callout.warning")?.textContent).toContain("No global shortcut can work here: this desktop session uses Wayland");
  });
});

describe("the settings", () => {
  it("saves each change at once, keeping the rest", async () => {
    await render();
    choose("overlay-text-size", "large");
    await settle();
    expect(saved()).toEqual([settings({ textSize: "large" })]);
    choose("overlay-mode", "passive");
    choose("overlay-anchor", "bottom-left");
    choose("overlay-new-note", "checklist");
    choose("overlay-open-note", "first-pinned");
    await settle();
    expect(saved().at(-1)).toEqual(
      settings({ textSize: "large", defaultMode: "passive", anchor: "bottom-left", newNote: "checklist", openNote: "first-pinned" }),
    );
    const opacity = root.querySelector<HTMLInputElement>("#overlay-opacity");
    if (opacity) {
      opacity.value = "45";
      opacity.dispatchEvent(new Event("change", { bubbles: true }));
    }
    await settle();
    expect(saved().at(-1)?.["opacity"]).toBe(45);
    const boxes = [...root.querySelectorAll<HTMLInputElement>("label.check.top input")];
    boxes[0]?.click();
    await settle();
    expect(saved().at(-1)?.["showAtStartup"]).toBe(true);
    boxes[1]?.click();
    await settle();
    expect(saved().at(-1)?.["rememberPlacement"]).toBe(false);
  });

  it("offers the places as they lie on the screen and saves each one", async () => {
    await render();
    const select = root.querySelector<HTMLSelectElement>("#overlay-anchor");
    expect([...(select?.options ?? [])].map((o) => [o.value, o.textContent?.trim()])).toEqual([
      ["top-left", "Top left"],
      ["top-right", "Top right"],
      ["center-left", "Centre left"],
      ["mid-center-left", "Mid centre left"],
      ["center", "Centre"],
      ["mid-center-right", "Mid centre right"],
      ["center-right", "Centre right"],
      ["bottom-left", "Bottom left"],
      ["bottom-right", "Bottom right"],
    ]);
    expect(select?.value).toBe("top-right");
    for (const anchor of ["center-left", "mid-center-left", "mid-center-right", "center-right"]) {
      choose("overlay-anchor", anchor);
      await settle();
      expect(saved().at(-1)).toEqual(settings({ anchor }));
      // Rust's answer is read back as the page's settings: a name the
      // page did not know would be refused and shown.
      expect(model.config?.settings.anchor).toBe(anchor);
      expect(root.querySelector('[role="alert"]')).toBeNull();
      expect(select?.value).toBe(anchor);
    }
  });

  it("refuses a size outside the limits before asking Rust", async () => {
    await render();
    const width = root.querySelector<HTMLInputElement>("#overlay-width");
    if (!width) {
      throw new Error("no width");
    }
    width.value = "100";
    width.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(root.querySelector("[role='alert']")?.textContent).toBe("The width must be a whole number from 240 to 1600 pixels.");
    expect(saved()).toEqual([]);
    width.value = "420";
    width.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
    expect(saved()).toEqual([settings({ width: 420 })]);
    expect(root.querySelector("[role='alert']")).toBeNull();
  });

  it("shows Rust's refusal", async () => {
    await render();
    failNext = { cmd: "save_overlay_settings", error: { kind: "invalid-input", message: "\"New note\" and \"Next note\" have the same shortcut" } };
    choose("overlay-text-size", "small");
    await settle();
    expect(root.querySelector(".callout.danger")?.textContent).toContain("have the same shortcut");
  });

  it("resets after asking, keeping the notes", async () => {
    cfg = { ...config(), settings: settings({ opacity: 40 }) };
    await render();
    button("Reset overlay settings…").click();
    flushSync();
    expect(document.querySelector("[role='dialog']")?.textContent).toContain("Your notes and programs are kept.");
    button("Reset").click();
    await settle();
    expect(calls.filter((c) => c.cmd === "reset_overlay")).toHaveLength(1);
    expect(root.querySelector<HTMLInputElement>("#overlay-opacity")?.value).toBe("88");
  });
});

describe("the shortcuts", () => {
  it("say whether the system accepted each one", async () => {
    await render();
    expect(rows()).toEqual([
      ["Show or hide the overlay", "Ready"],
      ["Switch between interactive and passive", "Ready"],
      ["New note", "Not registered: another program uses this shortcut"],
      ["Previous note", "Off"],
      ["Next note", "Not set"],
    ]);
    send({ running: false, hotkeys: [] });
    expect(rows()[0]?.[1]).toBe("Used while the overlay is on");
  });

  it("are changed by pressing keys, switched off and offered their suggestion", async () => {
    await render();
    const field = [...root.querySelectorAll<HTMLButtonElement>("table.shortcuts .field-button")][0];
    if (!field) {
      throw new Error("no shortcut field");
    }
    field.click();
    flushSync();
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "F9", code: "F9", ctrlKey: true, altKey: true, bubbles: true, cancelable: true }));
    await settle();
    expect((saved().at(-1)?.["shortcuts"] as Record<string, unknown>)["toggle-visible"]).toEqual({ chord: "Ctrl+Alt+F9", enabled: true });
    const toggle = root.querySelector<HTMLInputElement>("input[aria-label='Show or hide the overlay: on']");
    toggle?.click();
    await settle();
    expect((saved().at(-1)?.["shortcuts"] as Record<string, unknown>)["toggle-visible"]).toEqual({ chord: "Ctrl+Alt+F9", enabled: false });
    button("Use Ctrl + Shift + F5").click();
    await settle();
    expect((saved().at(-1)?.["shortcuts"] as Record<string, unknown>)["next-note"]).toEqual({ chord: "Ctrl+Shift+F5", enabled: true });
  });
});

describe("while a change is saved", () => {
  // WebKitGTK takes the keyboard focus from a control that becomes
  // disabled: while the page disabled its controls for each save, a select
  // changed with an arrow key lost the focus and the next key changed
  // nothing. The controls now stay enabled, and the queue keeps the order.
  it("keeps a select enabled and focused through two quick changes, saved one after another", async () => {
    await render();
    held = [];
    const select = root.querySelector<HTMLSelectElement>("#overlay-anchor");
    if (!select) {
      throw new Error("no select");
    }
    select.focus();
    choose("overlay-anchor", "center-left");
    await settle();
    expect(saved().map((s) => s["anchor"])).toEqual(["center-left"]);
    expect(disabledControls()).toEqual([]);
    expect(document.activeElement).toBe(select);
    // The next key, before the first change is saved: it waits for it.
    choose("overlay-anchor", "mid-center-left");
    await settle();
    expect(saved()).toHaveLength(1);
    await answer();
    // The first answer does not put the select back on the first choice.
    expect(select.value).toBe("mid-center-left");
    expect(saved()).toEqual([settings({ anchor: "center-left" }), settings({ anchor: "mid-center-left" })]);
    expect(disabledControls()).toEqual([]);
    await answer();
    expect(model.config?.settings.anchor).toBe("mid-center-left");
    expect(select.value).toBe("mid-center-left");
    expect(document.activeElement).toBe(select);
    expect(root.querySelector("[role='alert']")).toBeNull();
  });

  it("saves quick changes of different controls each on top of the one before", async () => {
    await render();
    held = [];
    choose("overlay-text-size", "large");
    root.querySelector<HTMLInputElement>("label.check.top input")?.click();
    const width = root.querySelector<HTMLInputElement>("#overlay-width");
    if (!width) {
      throw new Error("no width");
    }
    width.value = "420";
    width.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
    expect(disabledControls()).toEqual([]);
    await answer();
    await answer();
    await answer();
    expect(saved()).toEqual([
      settings({ textSize: "large" }),
      settings({ textSize: "large", showAtStartup: true }),
      settings({ textSize: "large", showAtStartup: true, width: 420 }),
    ]);
    expect(model.config?.settings).toEqual(settings({ textSize: "large", showAtStartup: true, width: 420 }));
  });

  it("puts a refused change back to what is saved once no later change waits, and says why", async () => {
    await render();
    held = [];
    const size = root.querySelector<HTMLSelectElement>("#overlay-text-size");
    choose("overlay-text-size", "small");
    choose("overlay-text-size", "large");
    await settle();
    const refusal = { kind: "storage", message: "The overlay's settings could not be saved: the disk is full" };
    await answer(refusal);
    // The later change still waits: the select stays on it.
    expect(size?.value).toBe("large");
    expect(root.querySelector(".callout.danger")?.textContent).toContain("the disk is full");
    await answer(refusal);
    // Nothing waits any more: the select shows what is saved, and why.
    expect(saved().map((s) => s["textSize"])).toEqual(["small", "large"]);
    expect(model.config?.settings.textSize).toBe("medium");
    expect(size?.value).toBe("medium");
    expect(root.querySelector(".callout.danger")?.textContent).toContain("the disk is full");
    const box = root.querySelector<HTMLInputElement>("label.check.top input");
    box?.click();
    await settle();
    await answer(refusal);
    expect(box?.checked).toBe(false);
  });

  it("resets after a change asked for before, and saves one asked for after on top of the defaults", async () => {
    cfg = { ...config(), settings: settings({ opacity: 40 }) };
    await render();
    held = [];
    choose("overlay-text-size", "large");
    await settle();
    const resetButton = button("Reset overlay settings…");
    resetButton.focus();
    resetButton.click();
    flushSync();
    button("Reset").click();
    await settle();
    // The dialog gives the keyboard back to the button, which stays enabled.
    expect(document.activeElement).toBe(resetButton);
    expect(disabledControls()).toEqual([]);
    choose("overlay-anchor", "center");
    await settle();
    expect(calls.filter((c) => c.cmd === "reset_overlay")).toHaveLength(0);
    await answer();
    expect(calls.map((c) => c.cmd).filter((c) => c === "save_overlay_settings" || c === "reset_overlay")).toEqual([
      "save_overlay_settings",
      "reset_overlay",
      "save_overlay_settings",
    ]);
    await answer();
    expect(saved()).toEqual([settings({ opacity: 40, textSize: "large" }), settings({ anchor: "center" })]);
    expect(root.querySelector<HTMLInputElement>("#overlay-opacity")?.value).toBe("88");
    expect(root.querySelector<HTMLSelectElement>("#overlay-text-size")?.value).toBe("medium");
    expect(root.querySelector<HTMLSelectElement>("#overlay-anchor")?.value).toBe("center");
  });
});

describe("notes for each program", () => {
  function gw2(over: Record<string, unknown> = {}): Record<string, unknown> {
    return { id: "program-1", name: "Guild Wars 2", process: "Gw2-64.exe", title: null, showOverlay: true, ...over };
  }

  function seen(name: string, process: string, program: string | null = null): Record<string, unknown> {
    return { name, process, title: name, program };
  }

  function field(id: string): HTMLInputElement {
    const f = root.querySelector<HTMLInputElement>(`#${id}`);
    if (!f) {
      throw new Error(`no ${id}`);
    }
    return f;
  }

  function changeTo(id: string, value: string): void {
    const f = field(id);
    f.value = value;
    f.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
  }

  it("lists the programs, says whose notes are shown and saves each change", async () => {
    cfg = { ...config(), settings: settings({ programs: [gw2()] }) };
    current = status({ program: { id: "program-1", name: "Guild Wars 2" } });
    await render();
    expect(root.querySelector(".program-name")?.textContent).toContain("Its notes are shown");
    // Each program's fields are named after it, so a screen reader (and a
    // driver) tells them apart.
    expect(
      ["program-name-program-1", "program-file-program-1", "program-title-program-1"].map((id) => field(id).getAttribute("aria-label")),
    ).toEqual(["Name of Guild Wars 2", "Program file of Guild Wars 2", "Window title part of Guild Wars 2"]);
    expect(root.querySelector(".program input[type='checkbox']")?.getAttribute("aria-label")).toBe("Show the overlay with Guild Wars 2");
    changeTo("program-name-program-1", "  GW2 ");
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([gw2({ name: "GW2" })]);
    changeTo("program-title-program-1", "Guild Wars");
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([gw2({ name: "GW2", title: "Guild Wars" })]);
    const show = root.querySelector<HTMLInputElement>(".program input[type='checkbox']");
    show?.click();
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([gw2({ name: "GW2", title: "Guild Wars", showOverlay: false })]);
    // A path or an empty name is refused here, before Rust.
    const count = saved().length;
    changeTo("program-file-program-1", "C:\\Games\\Gw2-64.exe");
    changeTo("program-name-program-1", " ");
    await settle();
    expect(saved()).toHaveLength(count);
    expect(root.querySelector("[role='alert']")?.textContent).toContain("needs a name");
    expect(field("program-file-program-1").value).toBe("Gw2-64.exe");
    button("Remove GW2").click();
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([]);
    expect(root.textContent).toContain("No program yet");
  });

  it("offers the programs seen in front that have no notes yet, and adds one", async () => {
    current = status({
      recentPrograms: [seen("Guild Wars 2", "Gw2-64.exe"), seen("Path of Exile", "PathOfExile.exe", "program-2"), seen("firefox", "firefox.exe")],
    });
    await render();
    const offered = (): string[] =>
      [...root.querySelectorAll("[aria-label='Programs seen in front'] li")].map((li) => li.textContent?.replace(/\s+/g, " ").trim() ?? "");
    expect(offered()).toEqual(["Guild Wars 2 Gw2-64.exe Add", "firefox firefox.exe Add"]);
    button("Add Guild Wars 2").click();
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([{ id: "", name: "Guild Wars 2", process: "Gw2-64.exe", title: null, showOverlay: true }]);
    // Rust gave it an id; it is not offered again.
    expect(offered()).toEqual(["firefox firefox.exe Add"]);
  });

  it("keeps a new program's row, and the field typed in, when Rust gives it its id", async () => {
    current = status({ recentPrograms: [seen("Guild Wars 2", "Gw2-64.exe")] });
    await render();
    held = [];
    button("Add Guild Wars 2").click();
    await settle();
    // Shown at once, before Rust saved it (and gave it its id).
    const field = root.querySelector<HTMLInputElement>("input[aria-label='Window title part of Guild Wars 2']");
    expect(field).not.toBeNull();
    field?.focus();
    await answer();
    expect(saved().at(-1)?.["programs"]).toEqual([{ id: "", name: "Guild Wars 2", process: "Gw2-64.exe", title: null, showOverlay: true }]);
    expect((cfg["settings"] as Record<string, unknown>)["programs"]).toEqual([expect.objectContaining({ id: "program-1" })]);
    // The same field, still focused: not built anew under the cursor.
    expect(root.querySelector("input[aria-label='Window title part of Guild Wars 2']")).toBe(field);
    expect(document.activeElement).toBe(field);
  });

  it("adds a program by its file, named after it unless given a name", async () => {
    current = status({ running: false, visible: false, hotkeys: [] });
    await render();
    expect(root.textContent).toContain("Turn the overlay on, then bring the program to the front once");
    const file = field("new-program-file");
    file.value = "D:\\Games\\Gw2-64.exe";
    file.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    button("Add").click();
    await settle();
    expect(saved()).toEqual([]);
    expect(root.querySelector("[role='alert']")?.textContent).toContain("without its folder");
    file.value = "Gw2-64.exe";
    file.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    button("Add").click();
    await settle();
    expect(saved().at(-1)?.["programs"]).toEqual([{ id: "", name: "Gw2-64", process: "Gw2-64.exe", title: null, showOverlay: true }]);
    expect(field("new-program-file").value).toBe("");
  });

  it("says when sotyware cannot tell which program is in front", async () => {
    current = status({ frontNote: "this desktop session uses Wayland, which does not let applications register global shortcuts" });
    await render();
    expect(root.textContent).toContain("sotyware cannot tell which program is in front here: this desktop session uses Wayland");
  });

  it("reads the programs again when the overlay kept notes for one", async () => {
    await render();
    const reads = calls.filter((c) => c.cmd === "overlay_config").length;
    cfg = { ...config(), settings: settings({ programs: [gw2()] }) };
    send({ programsSeq: 1 });
    await settle();
    expect(calls.filter((c) => c.cmd === "overlay_config")).toHaveLength(reads + 1);
    expect(root.querySelector(".program-name")?.textContent).toContain("Guild Wars 2");
  });
});

describe("what Rust sends", () => {
  it("is checked field by field, the programs and the programs seen in front too", () => {
    const front = { name: "Guild Wars 2", process: "Gw2-64.exe", title: "Guild Wars 2", program: null };
    const st = parseStatus(status({ program: { id: "program-1", name: "Guild Wars 2" }, front, recentPrograms: [front], programsSeq: 3 }));
    expect([st.program, st.front, st.recentPrograms, st.programsSeq, st.frontNote]).toEqual([
      { id: "program-1", name: "Guild Wars 2" },
      front,
      [front],
      3,
      null,
    ]);
    expect(() => parseStatus(status({ recentPrograms: [{ ...front, process: 1 }] }))).toThrow("invalid program seen in front");
    expect(() => parseStatus(status({ program: { id: "program-1" } }))).toThrow("invalid program");
    const { programsSeq: _gone, ...older } = status();
    expect(() => parseStatus(older)).toThrow("invalid overlay status");
    const program = { id: "program-1", name: "GW2", process: "Gw2-64.exe", title: null, showOverlay: false };
    expect(parseSettings(settings({ programs: [program] })).programs).toEqual([program]);
    expect(() => parseSettings(settings({ programs: [{ ...program, showOverlay: "yes" }] }))).toThrow("invalid program");
    expect(() => parseSettings(settings({ programs: undefined }))).toThrow("invalid overlay settings");
  });
});
