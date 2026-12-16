// Typed access to Coins (ADR-063; src-tauri/src/coins.rs). Rust keeps the
// Coins and decides which coin may be collected: the page asks for the next
// coin, shows it once its wait is over, and collects it by id. Responses are
// checked, so a Rust/TypeScript mismatch fails loudly.
import { call } from "./cloud";

export const COINS_STATUS = "coins_status";
export const COINS_NEXT_COIN = "coins_next_coin";
export const COINS_COLLECT = "coins_collect";

/** What one coin is worth (`COIN_VALUE` in src-tauri/src/coins.rs). */
export const COIN_VALUE = 10;

/** `CoinsStatus` in src-tauri/src/coins.rs. */
export interface CoinsStatus {
  balance: number;
  /** The Coins are the sotyware account's (signed in), not this computer's. */
  linked: boolean;
  /** Coins appear (the `gold-coins` feature runs). */
  appearing: boolean;
  storageError: string | null;
}

/** `CoinOffer` in src-tauri/src/coins.rs. */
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

export function parseCoinsStatus(value: unknown): CoinsStatus {
  if (typeof value !== "object" || value === null) {
    throw invalid("coins status", value);
  }
  const { balance, linked, appearing, storageError } = value as Record<string, unknown>;
  if (!count(balance) || typeof linked !== "boolean" || typeof appearing !== "boolean" || (storageError !== null && typeof storageError !== "string")) {
    throw invalid("coins status", value);
  }
  return { balance, linked, appearing, storageError };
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

export async function coinsStatus(): Promise<CoinsStatus> {
  return parseCoinsStatus(await call(COINS_STATUS));
}

/** The next coin, or null while coins are off. */
export async function nextCoin(): Promise<CoinOffer | null> {
  return parseCoinOffer(await call(COINS_NEXT_COIN));
}

/** Collects the coin the user clicked; the Coins after it. */
export async function collectCoin(id: number): Promise<CoinsStatus> {
  return parseCoinsStatus(await call(COINS_COLLECT, { id }));
}
