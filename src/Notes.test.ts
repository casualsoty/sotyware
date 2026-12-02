// The dashboard's Notes page (ADR-052), headless with Tauri's IPC mocks:
// the overlay's notes listed and edited here (autosave, formatting,
// checklists, links), created, pinned, moved, duplicated, deleted and
// searched, and read again when, and only when, the overlay changed
// them. Rust's side (who is told of which change) is tested in
// src-tauri/src/overlay/tests.rs.
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Notes, { forgetShown } from "./Notes.svelte";
import { OverlayModel } from "./overlayModel.svelte";

vi.mock("./noteEmoji", async (original) => {
  const actual = await original<typeof import("./noteEmoji")>();
  const emojis = [{ id: "guardian", name: "Guardian", src: "/guardian.png" }];
  return { ...actual, EMOJI_ROWS: [emojis], EMOJI_BY_ID: new Map(emojis.map((e) => [e.id, e])) };
});

let calls: { cmd: string; payload: Record<string, unknown> }[];
let notes: Record<string, unknown>[];
let fail: { cmd: string; error: unknown } | null;
let model: OverlayModel;
let seq: number;
let app: ReturnType<typeof mount> | undefined;
let root: HTMLElement;
let opened: number;

function note(id: string, title: string, body: string, over: Record<string, unknown> = {}): Record<string, unknown> {
  return { id, title, body, pinned: false, position: 0, createdMs: 1, updatedMs: 1, revision: 1, ...over };
}

function status(over: Record<string, unknown> = {}): Parameters<OverlayModel["put"]>[0] {
  seq += 1;
  return {
    seq,
    running: true,
    visible: false,
    mode: "interactive",
    collapsed: false,
    opacity: 88,
    textSize: "medium",
    activeNote: "boss",
    activeSeq: 0,
    notesSeq: 0,
    dashboardNotesSeq: 0,
    focusSeq: 0,
    focusTarget: "content",
    settingsSeq: 0,
    noteCount: notes.length,
    hotkeys: [],
    shortcutsNote: null,
    program: null,
    front: null,
    recentPrograms: [],
    programsSeq: 0,
    frontNote: null,
    notice: null,
    storageError: null,
    ...over,
  } as Parameters<OverlayModel["put"]>[0];
}

function orderOf(ids: string[], pinned: string[] = []): Record<string, unknown>[] {
  return ids.map((id, position) => ({ id, pinned: pinned.includes(id), position }));
}

beforeEach(() => {
  forgetShown();
  calls = [];
  seq = 0;
  opened = 0;
  fail = null;
  notes = [
    note("route", "Route", "1. Bridge\n2. Cave", { pinned: true }),
    note("boss", "Boss strategy", "- [ ] Heal\n- [x] Gear\n\nSee [wiki](https://wiki.example/boss)"),
    note("loot", "Loot", "Legendary sword"),
  ];
  mockWindows("main");
  mockIPC((cmd, payload) => {
    const p = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, payload: p });
    if (fail !== null && fail.cmd === cmd) {
      const e = fail.error;
      fail = null;
      throw e;
    }
    switch (cmd) {
      case "list_notes":
        return { notes: notes.map((n) => ({ ...n })), activeNote: "boss", open: notes.map((n) => n["id"]), program: null };
      case "save_note": {
        const n = notes.find((x) => x["id"] === p["id"]);
        if (n) {
          Object.assign(n, { title: p["title"], body: p["body"], revision: (p["revision"] as number) + 1 });
        }
        return { revision: (p["revision"] as number) + 1, updatedMs: 2 };
      }
      case "create_note": {
        const n = note("new-1", "New note", "");
        notes.push(n);
        return n;
      }
      case "delete_note":
        notes = notes.filter((x) => x["id"] !== p["id"]);
        return { activeNote: "boss" };
      case "duplicate_note":
        return { note: note("route-2", "Route (2)", "1. Bridge\n2. Cave"), order: orderOf(["route", "route-2", "boss", "loot"], ["route"]) };
      case "set_note_pinned":
        return orderOf(["route", "loot", "boss"], ["route", "loot"]);
      case "move_note":
        return orderOf(["route", "loot", "boss"], ["route"]);
      default:
        return null;
    }
  });
  model = new OverlayModel();
  model.put(status());
});

afterEach(() => {
  if (app) {
    unmount(app);
    app = undefined;
  }
  clearMocks();
  vi.useRealTimers();
  document.body.innerHTML = "";
});

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    flushSync();
  }
}

async function render(): Promise<HTMLElement> {
  root = document.createElement("div");
  document.body.append(root);
  app = mount(Notes, { target: root, props: { overlay: model, onopensettings: () => (opened += 1) } });
  flushSync();
  await settle();
  return root;
}

function sent(cmd: string): Record<string, unknown>[] {
  return calls.filter((c) => c.cmd === cmd).map((c) => c.payload);
}

function button(label: string): HTMLButtonElement {
  const b = [...root.ownerDocument.querySelectorAll("button")].find(
    (x) => x.getAttribute("aria-label") === label || x.textContent?.trim() === label,
  );
  if (!b) {
    throw new Error(`no button "${label}" in ${document.body.innerHTML}`);
  }
  return b;
}

function listed(): string[] {
  return [...root.querySelectorAll<HTMLElement>(".item-title")].map((t) => t.textContent?.trim().replace(/\s+/g, " ") ?? "");
}

function current(): string {
  return root.querySelector<HTMLElement>(".item[aria-current='true'] .item-title")?.textContent?.trim() ?? "";
}

function title(): HTMLInputElement {
  const t = root.querySelector<HTMLInputElement>("input.title");
  if (!t) {
    throw new Error("no title field");
  }
  return t;
}

function editor(): HTMLTextAreaElement {
  const t = root.querySelector<HTMLTextAreaElement>("textarea.text");
  if (!t) {
    throw new Error("no editor");
  }
  return t;
}

function type(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

function key(target: EventTarget, k: string, over: KeyboardEventInit = {}): void {
  target.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...over }));
  flushSync();
}

describe("the Notes page", () => {
  it("lists the notes in the overlay's order and opens the first one for editing", async () => {
    await render();
    expect(root.querySelector("h1")?.textContent).toBe("Notes");
    expect(listed()).toEqual(["Pinned: Route", "Boss strategy", "Loot"]);
    expect(current()).toBe("Pinned: Route");
    expect(title().value).toBe("Route");
    expect(editor().value).toBe("1. Bridge\n2. Cave");
    expect(root.querySelector(".callout.neutral")).toBeNull();
    // Choosing a note here never chooses the overlay's.
    root.querySelectorAll<HTMLButtonElement>(".item")[1]?.click();
    flushSync();
    expect(title().value).toBe("Boss strategy");
    expect(sent("select_note")).toEqual([]);
  });

  it("autosaves the title and the text half a second after typing stops", async () => {
    await render();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    type(title(), "Route: north");
    type(editor(), "1. Bridge\n2. Cave\n3. Tower");
    await vi.advanceTimersByTimeAsync(300);
    expect(sent("save_note")).toEqual([]);
    await vi.advanceTimersByTimeAsync(300);
    expect(sent("save_note")).toEqual([{ id: "route", title: "Route: north", body: "1. Bridge\n2. Cave\n3. Tower", revision: 1 }]);
    vi.useRealTimers();
    await settle();
    expect(root.querySelector(".state")?.textContent).toContain("Saved");
    expect(listed()[0]).toBe("Pinned: Route: north");
  });

  it("formats with the toolbar and the keyboard, and continues lists", async () => {
    await render();
    const t = editor();
    t.setSelectionRange(3, 9);
    button("Bold (Ctrl+B)").click();
    flushSync();
    expect(t.value).toBe("1. **Bridge**\n2. Cave");
    t.setSelectionRange(t.value.length, t.value.length);
    key(t, "Enter");
    expect(t.value).toBe("1. **Bridge**\n2. Cave\n3. ");
    const cave = t.value.indexOf("Cave");
    t.setSelectionRange(cave, cave + 4);
    key(t, "i", { ctrlKey: true });
    expect(t.value).toBe("1. **Bridge**\n2. *Cave*\n3. ");
    // Escape is left to the browser (nothing to close here).
    key(t, "Escape");
    await new Promise((r) => setTimeout(r, 600));
    await settle();
    expect(sent("save_note").at(-1)?.["body"]).toBe("1. **Bridge**\n2. *Cave*\n3. ");
  });

  it("previews the note: a tick is saved at once and a link opens through Rust", async () => {
    await render();
    root.querySelectorAll<HTMLButtonElement>(".item")[1]?.click();
    flushSync();
    button("Preview").click();
    flushSync();
    expect(root.querySelector("textarea")).toBeNull();
    root.querySelector<HTMLInputElement>(".note-view input[type='checkbox']")?.click();
    flushSync();
    await settle();
    expect(sent("save_note")).toEqual([
      { id: "boss", title: "Boss strategy", body: "- [x] Heal\n- [x] Gear\n\nSee [wiki](https://wiki.example/boss)", revision: 1 },
    ]);
    root.querySelector<HTMLAnchorElement>(".note-view a")?.click();
    await settle();
    expect(sent("open_note_link")).toEqual([{ id: "boss", url: "https://wiki.example/boss" }]);
    button("Edit").click();
    flushSync();
    expect(editor().value).toContain("- [x] Heal");
  });

  it("creates a note and puts the keyboard in its title", async () => {
    await render();
    button("New note").click();
    await settle();
    expect(sent("create_note")).toEqual([{ title: null }]);
    expect(listed()).toContain("New note");
    expect(title().value).toBe("New note");
    expect(document.activeElement).toBe(title());
  });

  it("pins, moves and duplicates the note shown", async () => {
    await render();
    root.querySelectorAll<HTMLButtonElement>(".item")[2]?.click();
    flushSync();
    button("Pin to the top").click();
    await settle();
    expect(sent("set_note_pinned")).toEqual([{ id: "loot", pinned: true }]);
    expect(listed()).toEqual(["Pinned: Route", "Pinned: Loot", "Boss strategy"]);
    button("Move down").click();
    await settle();
    expect(sent("move_note")).toEqual([{ id: "loot", index: 2 }]);
    root.querySelectorAll<HTMLButtonElement>(".item")[0]?.click();
    flushSync();
    expect(button("Move up").disabled).toBe(true);
    button("Duplicate").click();
    await settle();
    expect(sent("duplicate_note")).toEqual([{ id: "route" }]);
    expect(current()).toBe("Route (2)");
  });

  it("deletes a note only after asking, then shows the next one", async () => {
    await render();
    button("Delete…").click();
    flushSync();
    expect(document.querySelector("[role='dialog']")?.textContent).toContain("also from the overlay");
    button("Cancel").click();
    flushSync();
    expect(sent("delete_note")).toEqual([]);
    button("Delete…").click();
    flushSync();
    button("Delete").click();
    await settle();
    expect(sent("delete_note")).toEqual([{ id: "route" }]);
    expect(listed()).toEqual(["Boss strategy", "Loot"]);
    expect(current()).toBe("Boss strategy");
  });

  it("searches titles and text", async () => {
    await render();
    const search = root.querySelector<HTMLInputElement>("input[type='search']");
    if (!search) {
      throw new Error("no search field");
    }
    type(search, "sword");
    expect(listed()).toEqual(["Loot"]);
    type(search, "nothing like it");
    expect(root.querySelector(".none")?.textContent).toContain("No note matches");
  });

  it("reads the notes again when the overlay changed them, keeping text not saved yet", async () => {
    await render();
    const before = sent("list_notes").length;
    // The page's own changes bump only the overlay's sequence.
    model.put(status({ notesSeq: 1 }));
    await settle();
    expect(sent("list_notes").length).toBe(before);

    // Typed here, not saved yet (the autosave waits half a second).
    type(editor(), "1. Bridge (typed here)");
    const loot = notes[2];
    const boss = notes[1];
    if (loot === undefined || boss === undefined) {
      throw new Error("no notes");
    }
    Object.assign(loot, { body: "Legendary sword\nShield", revision: 2 });
    Object.assign(notes[0] ?? {}, { body: "1. Bridge (from the overlay)", revision: 2 });
    notes.push(note("new-2", "Made in the overlay", ""));
    model.put(status({ notesSeq: 1, dashboardNotesSeq: 1 }));
    await settle();
    expect(sent("list_notes").length).toBe(before + 1);
    expect(listed()).toEqual(["Pinned: Route", "Boss strategy", "Loot", "Made in the overlay"]);
    expect(editor().value).toBe("1. Bridge (typed here)");
    await new Promise((r) => setTimeout(r, 600));
    await settle();
    // What was typed here wins, saved over the overlay's revision.
    expect(sent("save_note").at(-1)).toEqual({ id: "route", title: "Route", body: "1. Bridge (typed here)", revision: 2 });
    root.querySelectorAll<HTMLButtonElement>(".item")[2]?.click();
    flushSync();
    expect(editor().value).toBe("Legendary sword\nShield");
  });

  it("follows the overlay deleting the note shown", async () => {
    await render();
    notes = notes.filter((n) => n["id"] !== "route");
    model.put(status({ dashboardNotesSeq: 1 }));
    await settle();
    expect(listed()).toEqual(["Boss strategy", "Loot"]);
    expect(title().value).toBe("Boss strategy");
  });

  it("retries a save after a conflict with the revision Rust holds", async () => {
    await render();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    Object.assign(notes[0] ?? {}, { revision: 5 });
    fail = { cmd: "save_note", error: { kind: "conflict", message: "this note changed meanwhile (revision 5)" } };
    type(editor(), "mine");
    await vi.advanceTimersByTimeAsync(600);
    vi.useRealTimers();
    await settle();
    await new Promise((r) => setTimeout(r, 0));
    await settle();
    expect(sent("save_note").map((p) => p["revision"])).toEqual([1, 5]);
    expect(root.querySelector("[role='alert']")).toBeNull();
  });

  it("works with the overlay off, saying where to turn it on", async () => {
    model.put(status({ running: false }));
    await render();
    expect(listed()).toHaveLength(3);
    expect(root.querySelector(".callout.neutral")?.textContent).toContain("The overlay is off");
    button("Overlay settings").click();
    expect(opened).toBe(1);
  });

  it("offers a first note when there is none", async () => {
    notes = [];
    await render();
    expect(root.textContent).toContain("No notes yet.");
    expect(root.querySelector("textarea")).toBeNull();
  });
});
