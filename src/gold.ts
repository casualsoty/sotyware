// Typed access to gold (ADR-063; src-tauri/src/gold.rs). Rust keeps the
// gold and decides which coin may be collected: the page asks for the next
// coin, shows it once its wait is over, and collects it by id. Responses are
// checked, so a Rust/TypeScript mismatch fails loudly.
import { call } from "./cloud";

export const GOLD_STATUS = "gold_status";
export const GOLD_NEXT_COIN = "gold_next_coin";
export const GOLD_COLLECT = "gold_collect";

/** What one coin is worth (`COIN_VALUE` in src-tauri/src/gold.rs). */
export const COIN_VALUE = 10;

/** `GoldStatus` in src-tauri/src/gold.rs. */
export interface GoldStatus {
  balance: number;
  /** The gold is the sotyware account's (signed in), not this computer's. */
  linked: boolean;
  /** Coins appear (the `gold-coins` feature runs). */
  coins: boolean;
  storageError: string | null;
}

/** `CoinOffer` in src-tauri/src/gold.rs. */
export interface CoinOffer {
  id: number;
  delayMs: number;
}

function invalid(what: string, value: unknown): Error {
  return new Error(`invalid ${what}: ${JSON.stringify(value)}`);
}

function count(v: unknown): v is number {
  return typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
}

export function parseGoldStatus(value: unknown): GoldStatus {
  if (typeof value !== "object" || value === null) {
    throw invalid("gold status", value);
  }
  const { balance, linked, coins, storageError } = value as Record<string, unknown>;
  if (!count(balance) || typeof linked !== "boolean" || typeof coins !== "boolean" || (storageError !== null && typeof storageError !== "string")) {
    throw invalid("gold status", value);
  }
  return { balance, linked, coins, storageError };
}

export function parseCoinOffer(value: unknown): CoinOffer | null {
  if (value === null) {
    return null;
  }
  if (typeof value !== "object") {
    throw invalid("coin", value);
  }
  const { id, delayMs } = value as Record<string, unknown>;
  if (!count(id) || !count(delayMs)) {
    throw invalid("coin", value);
  }
  return { id, delayMs };
}

export async function goldStatus(): Promise<GoldStatus> {
  return parseGoldStatus(await call(GOLD_STATUS));
}

/** The next coin, or null while coins are off. */
export async function nextCoin(): Promise<CoinOffer | null> {
  return parseCoinOffer(await call(GOLD_NEXT_COIN));
}

/** Collects the coin the user clicked; the gold after it. */
export async function collectCoin(id: number): Promise<GoldStatus> {
  return parseGoldStatus(await call(GOLD_COLLECT, { id }));
}
