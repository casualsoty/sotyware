// The Performance page and its rules (ADR-082). Rust is Tauri's IPC mock,
// playing src-tauri/src/performance/, which reads the system and is tested
// there.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LIST_FEATURES } from "./features";
import Performance from "./Performance.svelte";
import { formatLasted, formatShare, memoryOf, parseReading, PERFORMANCE_READING, share, useBetween, type Reading } from "./performance";

function reading(overrides: Partial<Reading> = {}): Reading {
  return {
    atMs: 1_000_000,
    uptimeMs: 60_000,
    processes: [
      { pid: 10, kind: "app", name: "sotyware", cpuMs: 1000, memory: 40_000_000, threads: 30 },
      { pid: 11, kind: "page", name: "WebKitWebProces", cpuMs: 2000, memory: 60_000_000, threads: null },
    ],
    engineCounted: true,
    computer: { processors: 4, memory: 16_000_000_000, memoryUsed: 8_000_000_000, cpu: { busyMs: 1000, totalMs: 10_000 } },
    background: null,
    ...overrides,
  };
}

/** `reading()` two seconds later: 80 ms and 400 ms of processor time. */
function later(overrides: Partial<Reading> = {}): Reading {
  const r = reading({ atMs: 1_002_000, uptimeMs: 62_000, ...overrides });
  r.processes = r.processes.map((p, i) => ({ ...p, cpuMs: p.cpuMs + [80, 400][i]! }));
  r.computer.cpu = { busyMs: 3000, totalMs: 18_000 };
  return r;
}

describe("the rules", () => {
  it("count the use between two readings as a share of the whole computer", () => {
    const use = useBetween(reading(), later());
    expect(use.byPid.get(10)).toBeCloseTo(1);
    expect(use.byPid.get(11)).toBeCloseTo(5);
    expect(use.total).toBeCloseTo(6);
    expect(use.computer).toBeCloseTo(25);
  });

  it("count a process that started meanwhile from its start, and leave out one that ended", () => {
    const now = later();
    now.processes = [now.processes[0]!, { pid: 12, kind: "network", name: "n", cpuMs: 80, memory: null, threads: 1 }];
    const use = useBetween(reading(), now);
    expect([...use.byPid.keys()]).toEqual([10, 12]);
    expect(use.total).toBeCloseTo(2);
    expect(memoryOf(now.processes)).toBeNull();
  });

  it("do not divide by nothing", () => {
    expect(share(5, 0, 4)).toBe(0);
    expect(useBetween(reading(), reading()).computer).toBeNull();
  });

  it("write shares and durations", () => {
    expect([0, 0.004, 0.034, 3.42, 41.7].map(formatShare)).toEqual(["0%", "<0.01%", "0.03%", "3.4%", "42%"]);
    expect([900, 59_000, 12 * 60_000, 185 * 60_000, 120 * 60_000, 52 * 3_600_000].map(formatLasted)).toEqual(["1 s", "59 s", "12 min", "3 h 5 min", "2 h", "2 d 4 h"]);
  });

  it("refuse an answer of another shape", () => {
    expect(parseReading(reading())).toEqual(reading());
    for (const bad of [null, {}, { ...reading(), processes: [{ pid: 1 }] }, { ...reading(), uptimeMs: -1 }, { ...reading(), computer: { processors: 0 } }]) {
      expect(() => parseReading(bad)).toThrow("invalid performance reading");
    }
  });
});

describe("the page", () => {
  let app: ReturnType<typeof mount> | undefined;
  let answers: (() => unknown)[];
  let asked: number;
  let hidden = false;

  async function settle(ms = 0): Promise<string> {
    await vi.advanceTimersByTimeAsync(ms);
    flushSync();
    return document.body.textContent?.replace(/\s+/g, " ") ?? "";
  }

  const tile = (id: string): string => document.querySelector(`[data-tile="${id}"]`)?.textContent?.replace(/\s+/g, " ") ?? "";

  function setHidden(value: boolean): void {
    hidden = value;
    document.dispatchEvent(new Event("visibilitychange"));
  }

  beforeEach(() => {
    vi.useFakeTimers();
    hidden = false;
    asked = 0;
    vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
    mockIPC((cmd) => {
      if (cmd === LIST_FEATURES) {
        const feature = { description: "", version: "1", error: null };
        return {
          features: [
            { ...feature, id: "network", name: "Network", state: "running", enabled: true },
            { ...feature, id: "autoclicker", name: "Autoclicker", state: "disabled", enabled: false },
          ],
          storageError: null,
        };
      }
      if (cmd === PERFORMANCE_READING) {
        asked += 1;
        return (answers.length > 1 ? answers.shift()! : answers[0]!)();
      }
      return null;
    });
  });

  afterEach(() => {
    if (app) {
      void unmount(app);
    }
    app = undefined;
    clearMocks();
    vi.restoreAllMocks();
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  function open(): void {
    app = mount(Performance, { target: document.body, props: { onopenfeatures: () => {} } });
  }

  it("shows memory at once and the processor from the second reading", async () => {
    answers = [() => reading(), () => later()];
    open();
    await settle();
    expect(tile("memory")).toContain("100 MB");
    expect(tile("cpu")).toContain("–");
    const text = await settle(2000);
    expect(tile("cpu")).toContain("6.0%");
    expect(tile("cpu")).toContain("all programs together 25%");
    expect(tile("background")).toContain("Hide or minimize the window");
    expect(document.querySelector('[data-process="11"]')?.textContent).toContain("5.0%");
    expect(text).toContain("Network");
    expect(text).not.toContain("Autoclicker");
  });

  it("tells what sotyware used while it was out of sight", async () => {
    answers = [() => reading({ background: { endedMs: 1_000_000, lastedMs: 3_600_000, cpuMs: 1440, memory: 50_000_000 } })];
    open();
    await settle();
    expect(tile("background")).toContain("0.01%");
    expect(tile("background")).toContain("for 1 h, until just now; 50.0 MB of memory");
  });

  it("reads nothing while hidden, and does not average over the break", async () => {
    answers = [() => reading(), () => later({ atMs: 9_000_000, uptimeMs: 8_060_000 })];
    open();
    await settle();
    setHidden(true);
    await settle(60_000);
    expect(asked).toBe(1);
    setHidden(false);
    await settle();
    expect(asked).toBe(2);
    expect(tile("cpu")).toContain("–");
    void unmount(app!);
    app = undefined;
    await settle(60_000);
    expect(asked).toBe(2);
  });

  it("says why there are no numbers, and that macOS keeps the engine's", async () => {
    answers = [
      () => {
        throw "no answer";
      },
      () => reading({ engineCounted: false }),
    ];
    open();
    expect(await settle()).toContain("sotyware's use could not be read: no answer");
    const text = await settle(2000);
    expect(text).not.toContain("could not be read");
    expect(text).toContain("which macOS does not let sotyware count");
  });
});
