import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { parseCoinOffer, parseCoinsStatus, type CoinsStatus } from "./coins";
import { CoinsModel, type Timers } from "./coinsModel.svelte";

// Commands of src-tauri/src/coins.rs (ADR-063).
let status: CoinsStatus;
let offer: unknown;
let collectAnswer: (id: number) => unknown;
let calls: { cmd: string; payload: unknown }[];

/** Timers run by hand. */
class FakeTimers implements Timers {
  pending: { f: () => void; ms: number; handle: number }[] = [];
  private next = 1;
  set = (f: () => void, ms: number): unknown => {
    const handle = this.next++;
    this.pending.push({ f, ms, handle });
    return handle;
  };
  clear = (handle: unknown): void => {
    this.pending = this.pending.filter((t) => t.handle !== handle);
  };
  fire(): void {
    const t = this.pending.shift();
    t?.f();
  }
}

async function settle(): Promise<void> {
  for (let i = 0; i < 5; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

beforeEach(() => {
  status = { balance: 40, linked: true, appearing: true, storageError: null };
  offer = { id: 3, delayMs: 12_000 };
  calls = [];
  collectAnswer = (): unknown => {
    status = { ...status, balance: status.balance + 10 };
    return status;
  };
  mockIPC((cmd, payload) => {
    calls.push({ cmd, payload });
    switch (cmd) {
      case "coins_status":
        return status;
      case "coins_next_coin":
        return offer;
      case "coins_collect":
        return collectAnswer((payload as { id: number }).id);
      default:
        throw new Error(`unexpected ${cmd}`);
    }
  });
});

afterEach(() => {
  clearMocks();
});

describe("coins responses", () => {
  it("are checked", () => {
    expect(parseCoinsStatus({ balance: 0, linked: false, appearing: true, storageError: null }).appearing).toBe(true);
    expect(() => parseCoinsStatus({ balance: -1, linked: false, appearing: true, storageError: null })).toThrow();
    expect(() => parseCoinsStatus({ balance: 1.5, linked: false, appearing: true, storageError: null })).toThrow();
    expect(() => parseCoinsStatus({ balance: 1, linked: "yes", appearing: true, storageError: null })).toThrow();
    expect(parseCoinOffer(null)).toBeNull();
    expect(parseCoinOffer({ id: 1, delayMs: 1000 })).toEqual({ id: 1, delayMs: 1000 });
    expect(() => parseCoinOffer({ id: 1 })).toThrow();
  });
});

describe("CoinsModel", () => {
  it("shows a coin after Rust's wait, at a random spot, and asks for the next once it is collected", async () => {
    const timers = new FakeTimers();
    const randoms = [0.25, 0.75];
    const model = new CoinsModel(() => randoms.shift() ?? 0.5, timers);
    await model.start();
    expect(model.status?.balance).toBe(40);
    expect(timers.pending.map((t) => t.ms)).toEqual([12_000]);
    expect(model.coin).toBeNull();
    // A refresh meanwhile asks for no second coin.
    await model.refresh();
    expect(calls.filter((c) => c.cmd === "coins_next_coin")).toHaveLength(1);
    timers.fire();
    expect(model.coin).toEqual({ id: 3, x: 0.25, y: 0.75 });
    offer = { id: 4, delayMs: 1_000 };
    await model.collect();
    expect(model.coin).toBeNull();
    expect(model.status?.balance).toBe(50);
    expect(calls.filter((c) => c.cmd === "coins_collect").map((c) => c.payload)).toEqual([{ id: 3 }]);
    expect(timers.pending.map((t) => t.ms)).toEqual([1_000]);
    // Nothing to collect without a coin shown.
    await model.collect();
    expect(calls.filter((c) => c.cmd === "coins_collect")).toHaveLength(1);
    model.stop();
    expect(timers.pending).toEqual([]);
  });

  it("takes the coin away when coins are switched off, and asks again when they are back", async () => {
    const timers = new FakeTimers();
    const model = new CoinsModel(() => 0.5, timers);
    await model.start();
    timers.fire();
    expect(model.coin).not.toBeNull();
    status = { ...status, appearing: false };
    await model.refresh();
    expect(model.coin).toBeNull();
    expect(timers.pending).toEqual([]);
    status = { ...status, appearing: true };
    await model.refresh();
    expect(timers.pending).toHaveLength(1);
    // Off in Rust before the page knew: no coin is offered.
    offer = null;
    timers.clear(timers.pending[0]?.handle);
    const other = new CoinsModel(() => 0.5, timers);
    await other.start();
    expect(timers.pending).toEqual([]);
    expect(other.coin).toBeNull();
  });

  it("ignores a coin that is gone but says when coins could not be saved", async () => {
    const timers = new FakeTimers();
    const model = new CoinsModel(() => 0.5, timers);
    await model.start();
    timers.fire();
    collectAnswer = (): unknown => Promise.reject({ kind: "invalid-input", message: "this coin is gone" });
    await model.collect();
    expect(model.error).toBeNull();
    timers.fire();
    collectAnswer = (): unknown => Promise.reject({ kind: "storage", message: "the coins could not be saved: disk full" });
    await model.collect();
    await settle();
    expect(model.error).toBe("the coins could not be saved: disk full");
    expect(model.status?.balance).toBe(40);
  });
});
