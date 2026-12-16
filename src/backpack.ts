// Typed access to the Backpack (ADR-074; src-tauri/src/backpack.rs), and
// the page's pure rules. Rust keeps the arrangement and checks every move;
// the page only says which slot to move from and to, and how many. Responses
// are checked, so a Rust/TypeScript mismatch fails loudly.
import { call } from "./cloud";
import { LOCALE } from "./format";

export const BACKPACK_CONTENTS = "backpack_contents";
export const BACKPACK_MOVE = "backpack_move";

/** How many slots there are (`SLOTS` in src-tauri/src/backpack.rs). */
export const SLOTS = 40;
/** How many slots one row of the grid shows. */
export const COLUMNS = 8;

/** `SlotView` in src-tauri/src/backpack.rs. */
export interface Stack {
  item: string;
  count: number;
  /** How much of the item the Backpack holds in all slots. */
  total: number;
  name: string;
  description: string;
}

/** `BackpackContents` in src-tauri/src/backpack.rs. */
export interface BackpackContents {
  slots: (Stack | null)[];
  linked: boolean;
  storageError: string | null;
}

function invalid(what: string, value: unknown): Error {
  return new Error(`invalid ${what}: ${JSON.stringify(value)}`);
}

function count(v: unknown): v is number {
  return typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
}

function parseStack(value: unknown): Stack | null {
  if (value === null) {
    return null;
  }
  if (typeof value !== "object") {
    throw invalid("backpack slot", value);
  }
  const { item, count: n, total, name, description } = value as Record<string, unknown>;
  if (typeof item !== "string" || !count(n) || n === 0 || !count(total) || total < n || typeof name !== "string" || typeof description !== "string") {
    throw invalid("backpack slot", value);
  }
  return { item, count: n, total, name, description };
}

export function parseBackpack(value: unknown): BackpackContents {
  if (typeof value !== "object" || value === null) {
    throw invalid("backpack", value);
  }
  const { slots, linked, storageError } = value as Record<string, unknown>;
  if (!Array.isArray(slots) || slots.length !== SLOTS || typeof linked !== "boolean" || (storageError !== null && typeof storageError !== "string")) {
    throw invalid("backpack", value);
  }
  return { slots: slots.map(parseStack), linked, storageError };
}

export async function backpackContents(): Promise<BackpackContents> {
  return parseBackpack(await call(BACKPACK_CONTENTS));
}

/** Moves the stack in slot `from` to slot `to`: all of it, or `count`. */
export async function moveInBackpack(from: number, to: number, count: number | null = null): Promise<BackpackContents> {
  return parseBackpack(await call(BACKPACK_MOVE, { from, to, count }));
}

/** What dropping the stack in slot `from` on slot `to` does. */
export type Drop =
  /** Nothing: the same slot, or an empty one picked up. */
  | { kind: "none" }
  /** Part of a stack onto another item: it stays where it is. */
  | { kind: "refused"; reason: string }
  /** The whole stack moves (merged with the same item, swapped with another). */
  | { kind: "move" }
  /** Ask how many to move: Alt held, more than one in the stack. */
  | { kind: "ask"; max: number };

/** Alt splits a stack: only onto an empty slot or the same item, and only a
 * stack of more than one. A whole stack goes anywhere. */
export function dropAction(slots: readonly (Stack | null)[], from: number, to: number, alt: boolean): Drop {
  const source = slots[from] ?? null;
  const target = slots[to];
  if (source === null || target === undefined || from === to) {
    return { kind: "none" };
  }
  if (alt && source.count > 1) {
    if (target !== null && target.item !== source.item) {
      return { kind: "refused", reason: "Part of a stack can only go into an empty slot or onto the same item." };
    }
    return { kind: "ask", max: source.count };
  }
  return { kind: "move" };
}

/** The slot the arrow keys lead to from `slot`, or the same one at an edge. */
export function slotFrom(slot: number, key: string): number {
  const row = Math.floor(slot / COLUMNS);
  const col = slot % COLUMNS;
  const rows = Math.ceil(SLOTS / COLUMNS);
  switch (key) {
    case "ArrowLeft":
      return col > 0 ? slot - 1 : slot;
    case "ArrowRight":
      return col < COLUMNS - 1 && slot + 1 < SLOTS ? slot + 1 : slot;
    case "ArrowUp":
      return row > 0 ? slot - COLUMNS : slot;
    case "ArrowDown":
      return row < rows - 1 && slot + COLUMNS < SLOTS ? slot + COLUMNS : slot;
    case "Home":
      return row * COLUMNS;
    case "End":
      return Math.min(row * COLUMNS + COLUMNS - 1, SLOTS - 1);
    default:
      return slot;
  }
}

const COMPACT = new Intl.NumberFormat(LOCALE, { notation: "compact", maximumFractionDigits: 1 });

/** A stack's count as its slot shows it: whole up to 9,999, then short
 * ("12.3K", "4M"); the tooltip has the whole number. */
export function slotCount(n: number): string {
  return n < 10_000 ? n.toLocaleString(LOCALE) : COMPACT.format(n);
}
