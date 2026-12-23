// Headless tests of the Backpack page and its typed wrapper (ADR-074). The
// Rust side is Tauri's IPC mock, playing src-tauri/src/backpack.rs's moves
// on a layout of 40 slots. Drags are pointer events; happy-dom has no
// layout, so the slot under the pointer is given through elementFromPoint.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, tick, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Backpack from "./Backpack.svelte";
import { BACKPACK_CONTENTS, BACKPACK_MOVE, SLOTS, dropAction, parseBackpack, slotCount, slotFrom, type Stack } from "./backpack";

function coins(count: number, total = count): Stack {
  return { item: "coins", count, total, name: "Coins", description: "Collected by clicking coins." };
}

let layout: (number | null)[];
let linked: boolean;
let storageError: string | null;
let calls: { cmd: string; payload: unknown }[];
let page: ReturnType<typeof mount> | undefined;

function contents(): unknown {
  const total = layout.reduce<number>((s, n) => s + (n ?? 0), 0);
  return { slots: layout.map((n) => (n === null ? null : coins(n, total))), linked, storageError };
}

/** `apply_move` for Coins only. */
function backend(cmd: string, payload: unknown): unknown {
  calls.push({ cmd, payload });
  switch (cmd) {
    case BACKPACK_CONTENTS:
      return contents();
    case BACKPACK_MOVE: {
      const { from, to, count } = payload as { from: number; to: number; count: number | null };
      const source = layout[from] ?? null;
      if (source === null) {
        throw { kind: "invalid-input", message: "that slot is empty" };
      }
      const n = count ?? source;
      layout[to] = (layout[to] ?? 0) + n;
      layout[from] = source - n === 0 ? null : source - n;
      return contents();
    }
    default:
      return null;
  }
}

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

async function render(balance: number | null = 100): Promise<HTMLElement> {
  const target = document.createElement("div");
  document.body.append(target);
  page = mount(Backpack, { target, props: { balance } });
  await settle();
  return target;
}

function slot(root: HTMLElement, i: number): HTMLButtonElement {
  const el = root.querySelector<HTMLButtonElement>(`[data-slot="${i}"]`);
  if (!el) {
    throw new Error(`no slot ${i}`);
  }
  return el;
}

function counts(root: HTMLElement): [number, number][] {
  return [...root.querySelectorAll<HTMLElement>("[data-count]")].map((el) => [Number(el.dataset.slot), Number(el.dataset.count)]);
}

/** Drags the stack in slot `from` onto slot `to`. */
async function dragTo(root: HTMLElement, from: number, to: number, alt = false): Promise<void> {
  const source = slot(root, from);
  const target = slot(root, to);
  document.elementFromPoint = vi.fn(() => target);
  source.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerId: 1, clientX: 10, clientY: 10 }));
  source.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerId: 1, clientX: 60, clientY: 10 }));
  flushSync();
  source.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId: 1, clientX: 60, clientY: 10, altKey: alt }));
  await settle();
}

async function key(el: HTMLElement, k: string, alt = false): Promise<void> {
  el.dispatchEvent(new KeyboardEvent("keydown", { key: k, altKey: alt, bubbles: true }));
  await settle();
}

function moves(): unknown[] {
  return calls.filter((c) => c.cmd === BACKPACK_MOVE).map((c) => c.payload);
}

beforeEach(() => {
  layout = Array.from({ length: SLOTS }, (_, i) => (i === 0 ? 100 : null));
  linked = false;
  storageError = null;
  calls = [];
  mockIPC((cmd, payload) => backend(cmd, payload));
});

afterEach(() => {
  if (page) {
    unmount(page);
    page = undefined;
  }
  clearMocks();
  document.body.innerHTML = "";
});

describe("the Backpack page", () => {
  it("shows 40 slots with the Coins stacked in one", async () => {
    const root = await render();
    expect(root.querySelector("h1")?.textContent).toBe("Backpack");
    expect(root.querySelectorAll("[data-slot]")).toHaveLength(SLOTS);
    expect(counts(root)).toEqual([[0, 100]]);
    expect(slot(root, 0).getAttribute("aria-label")).toBe("Slot 1, 100 Coins");
    expect(slot(root, 1).getAttribute("aria-label")).toBe("Slot 2, empty");
    // One tab stop: the first slot.
    expect([...root.querySelectorAll("[data-slot]")].filter((el) => el.getAttribute("tabindex") === "0")).toHaveLength(1);
  });

  it("says when nothing is collected yet", async () => {
    layout = layout.map(() => null);
    const root = await render(0);
    expect(root.textContent).toContain("Nothing collected yet");
  });

  it("shows an item's information when the mouse is over it", async () => {
    layout[0] = 70;
    layout[5] = 30;
    linked = true;
    const root = await render();
    slot(root, 0).dispatchEvent(new PointerEvent("pointerenter"));
    flushSync();
    const tip = document.querySelector('[role="tooltip"]');
    expect(tip?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "Coins 70 in this slot, 100 in the backpack Collected by clicking coins. Kept with your sotyware account",
    );
    expect(slot(root, 0).getAttribute("aria-describedby")).toBe(tip?.id);
    slot(root, 0).dispatchEvent(new PointerEvent("pointerleave"));
    flushSync();
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
    // An empty slot has none.
    slot(root, 1).dispatchEvent(new PointerEvent("pointerenter"));
    flushSync();
    expect(document.querySelector('[role="tooltip"]')).toBeNull();
  });

  it("moves a whole stack by dragging it to another slot", async () => {
    const root = await render();
    await dragTo(root, 0, 9);
    expect(moves()).toEqual([{ from: 0, to: 9, count: null }]);
    expect(counts(root)).toEqual([[9, 100]]);
  });

  it("merges two stacks dropped on each other", async () => {
    layout[0] = 95;
    layout[3] = 5;
    const root = await render();
    await dragTo(root, 3, 0);
    expect(moves()).toEqual([{ from: 3, to: 0, count: null }]);
    expect(counts(root)).toEqual([[0, 100]]);
  });

  it("a click without a drag moves nothing", async () => {
    const root = await render();
    const s = slot(root, 0);
    document.elementFromPoint = vi.fn(() => slot(root, 4));
    s.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerId: 1, clientX: 10, clientY: 10 }));
    s.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId: 1, clientX: 11, clientY: 10 }));
    await settle();
    expect(moves()).toEqual([]);
  });

  it("asks how many to move when Alt is held on release, and moves that many", async () => {
    const root = await render();
    await dragTo(root, 0, 4, true);
    expect(moves()).toEqual([]);
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog?.textContent).toContain("How many Coins to move?");
    const input = dialog?.querySelector<HTMLInputElement>("input");
    // Half by default, focused to type over.
    expect(input?.value).toBe("50");
    expect(document.activeElement).toBe(input);
    input!.value = "30";
    input!.dispatchEvent(new Event("input", { bubbles: true }));
    dialog?.querySelector("form")?.requestSubmit();
    await settle();
    expect(moves()).toEqual([{ from: 0, to: 4, count: 30 }]);
    expect(counts(root)).toEqual([
      [0, 70],
      [4, 30],
    ]);
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it("cancels the question with Escape and moves nothing", async () => {
    const root = await render();
    await dragTo(root, 0, 4, true);
    const input = document.querySelector<HTMLInputElement>('[role="dialog"] input');
    await key(input!, "Escape");
    await settle();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(moves()).toEqual([]);
    expect(document.activeElement).toBe(slot(root, 4));
  });

  it("moves with the keyboard: Enter picks up, arrows choose, Enter or Alt+Enter puts down", async () => {
    const root = await render();
    const first = slot(root, 0);
    first.focus();
    await key(first, "Enter");
    expect(first.getAttribute("aria-label")).toBe("Slot 1, 100 Coins, picked up");
    expect(root.querySelector('[role="status"]')?.textContent).toContain("Picked up 100 Coins");
    await key(first, "ArrowRight");
    await key(slot(root, 1), "ArrowDown");
    expect(document.activeElement).toBe(slot(root, 9));
    await key(slot(root, 9), "Enter");
    await settle();
    expect(moves()).toEqual([{ from: 0, to: 9, count: null }]);
    expect(counts(root)).toEqual([[9, 100]]);

    await key(slot(root, 9), "Enter");
    await key(slot(root, 9), "ArrowLeft");
    await key(slot(root, 8), "Enter", true);
    await settle();
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("How many Coins to move?");
  });

  it("puts a picked up stack back with Escape", async () => {
    const root = await render();
    const first = slot(root, 0);
    await key(first, " ");
    await key(first, "Escape");
    expect(first.getAttribute("aria-label")).toBe("Slot 1, 100 Coins");
  });

  it("shows Coins as the 3D coin: at rest, rising when picked up, landing when put down", async () => {
    const root = await render();
    const sheet = (i: number): string => slot(root, i).querySelector<HTMLElement>(".frame.coin")?.style.backgroundImage ?? "";
    // The rest pose from the small sheet, not from the long waiting loop.
    expect(sheet(0)).toContain("coin-hover");
    // Carried over the page, the coin has no shadow; landing, it fades in.
    const source = slot(root, 0);
    document.elementFromPoint = vi.fn(() => slot(root, 9));
    source.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerId: 1, clientX: 10, clientY: 10 }));
    source.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerId: 1, clientX: 60, clientY: 10 }));
    flushSync();
    const ghost = document.querySelector(".ghost-stack");
    expect(ghost?.querySelector<HTMLElement>(".frame.coin")?.style.backgroundImage).toContain("coin-lift");
    expect(ghost?.querySelector(".frame.shadow")).toBeNull();
    source.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId: 1, clientX: 60, clientY: 10 }));
    await settle();
    expect(sheet(9)).toContain("coin-drop");
    expect(slot(root, 9).querySelector(".frame.shadow.fade-in")).not.toBeNull();
    await key(slot(root, 9), " ");
    expect(sheet(9)).toContain("coin-lift");
    await key(slot(root, 9), "Escape");
    expect(sheet(9)).toContain("coin-drop");
  });

  it("says why nothing can be moved when the backpack cannot be kept", async () => {
    storageError = "cannot read the backpack: disk I/O error";
    const root = await render();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Nothing can be moved now: cannot read the backpack: disk I/O error");
  });
});

describe("the Backpack's rules", () => {
  const slots: (Stack | null)[] = Array.from({ length: SLOTS }, () => null);
  slots[0] = coins(100);
  slots[1] = coins(1);
  slots[2] = { item: "gem", count: 3, total: 3, name: "Gem", description: "" };

  it("moves whole stacks anywhere and asks only for a part onto an empty slot or the same item", () => {
    expect(dropAction(slots, 0, 5, false)).toEqual({ kind: "move" });
    expect(dropAction(slots, 0, 2, false)).toEqual({ kind: "move" });
    expect(dropAction(slots, 0, 5, true)).toEqual({ kind: "ask", max: 100 });
    expect(dropAction(slots, 0, 1, true)).toEqual({ kind: "ask", max: 100 });
    expect(dropAction(slots, 0, 2, true).kind).toBe("refused");
    // A stack of one has nothing to split.
    expect(dropAction(slots, 1, 5, true)).toEqual({ kind: "move" });
    expect(dropAction(slots, 0, 0, false)).toEqual({ kind: "none" });
    expect(dropAction(slots, 5, 0, false)).toEqual({ kind: "none" });
    expect(dropAction(slots, 0, SLOTS, false)).toEqual({ kind: "none" });
  });

  it("follows the arrow keys inside the grid", () => {
    expect(slotFrom(0, "ArrowLeft")).toBe(0);
    expect(slotFrom(0, "ArrowUp")).toBe(0);
    expect(slotFrom(0, "ArrowRight")).toBe(1);
    expect(slotFrom(7, "ArrowRight")).toBe(7);
    expect(slotFrom(0, "ArrowDown")).toBe(8);
    expect(slotFrom(39, "ArrowDown")).toBe(39);
    expect(slotFrom(12, "Home")).toBe(8);
    expect(slotFrom(12, "End")).toBe(15);
    expect(slotFrom(12, "a")).toBe(12);
  });

  it("writes large counts short", () => {
    expect(slotCount(9_999)).toBe("9,999");
    expect(slotCount(12_345)).toBe("12.3K");
    expect(slotCount(4_000_000)).toBe("4M");
  });

  it("refuses a response it does not understand", () => {
    expect(() => parseBackpack({ slots: [], linked: false, storageError: null })).toThrow(/invalid backpack/);
    const ok = { slots: Array.from({ length: SLOTS }, () => null), linked: false, storageError: null };
    expect(parseBackpack(ok).slots).toHaveLength(SLOTS);
    const bad = { ...ok, slots: [{ item: "coins", count: 0, total: 0, name: "Coins", description: "" }, ...ok.slots.slice(1)] };
    expect(() => parseBackpack(bad)).toThrow(/invalid backpack slot/);
  });
});
