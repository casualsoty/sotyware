// Typed access to what sotyware itself uses (ADR-082;
// src-tauri/src/performance/) and the page's pure rules. Rust answers with
// counters that only grow; a use is the difference between two readings.
// The response is checked, so a Rust/TypeScript mismatch fails loudly.
import { invoke } from "@tauri-apps/api/core";

export const PERFORMANCE_READING = "performance_reading";

export const PROCESS_KINDS = ["app", "page", "network", "graphics", "engine"] as const;
export type ProcessKind = (typeof PROCESS_KINDS)[number];

/** `Process` in performance/mod.rs. */
export interface AppProcess {
  pid: number;
  kind: ProcessKind;
  name: string;
  cpuMs: number;
  memory: number | null;
  threads: number | null;
}

/** `Background`: the last time the dashboard was hidden or minimized. */
export interface Background {
  endedMs: number;
  lastedMs: number;
  cpuMs: number;
  memory: number | null;
}

/** `Reading`. */
export interface Reading {
  atMs: number;
  uptimeMs: number;
  processes: AppProcess[];
  engineCounted: boolean;
  computer: {
    processors: number;
    memory: number | null;
    memoryUsed: number | null;
    cpu: { busyMs: number; totalMs: number } | null;
  };
  background: Background | null;
}

type Fields = Record<string, unknown>;

export function parseReading(v: unknown): Reading {
  const invalid = (): Error => new Error(`invalid performance reading: ${JSON.stringify(v)}`);
  const object = (x: unknown): Fields => {
    if (typeof x !== "object" || x === null) {
      throw invalid();
    }
    return x as Fields;
  };
  const num = (x: unknown): number => {
    if (typeof x !== "number" || !Number.isFinite(x) || x < 0) {
      throw invalid();
    }
    return x;
  };
  const maybe = (x: unknown): number | null => (x === null ? null : num(x));
  const o = object(v);
  const computer = object(o["computer"]);
  const cpu = computer["cpu"] === null ? null : object(computer["cpu"]);
  const background = o["background"] === null ? null : object(o["background"]);
  if (!Array.isArray(o["processes"]) || typeof o["engineCounted"] !== "boolean" || num(computer["processors"]) < 1) {
    throw invalid();
  }
  return {
    atMs: num(o["atMs"]),
    uptimeMs: num(o["uptimeMs"]),
    processes: o["processes"].map((x): AppProcess => {
      const p = object(x);
      const kind = PROCESS_KINDS.find((k) => k === p["kind"]);
      if (kind === undefined || typeof p["name"] !== "string") {
        throw invalid();
      }
      return { pid: num(p["pid"]), kind, name: p["name"], cpuMs: num(p["cpuMs"]), memory: maybe(p["memory"]), threads: maybe(p["threads"]) };
    }),
    engineCounted: o["engineCounted"],
    computer: {
      processors: num(computer["processors"]),
      memory: maybe(computer["memory"]),
      memoryUsed: maybe(computer["memoryUsed"]),
      cpu: cpu === null ? null : { busyMs: num(cpu["busyMs"]), totalMs: num(cpu["totalMs"]) },
    },
    background:
      background === null
        ? null
        : {
            endedMs: num(background["endedMs"]),
            lastedMs: num(background["lastedMs"]),
            cpuMs: num(background["cpuMs"]),
            memory: maybe(background["memory"]),
          },
  };
}

export async function readPerformance(): Promise<Reading> {
  return parseReading(await invoke(PERFORMANCE_READING));
}

/** Processor time as a share of what the whole computer could give in that
 * time (0–100), the way Task Manager counts. */
export function share(cpuMs: number, lastedMs: number, processors: number): number {
  return lastedMs <= 0 ? 0 : Math.min(100, (100 * cpuMs) / (lastedMs * processors));
}

/** What was used between two readings, as shares of the whole computer. */
export interface Use {
  /** Everything sotyware runs. */
  total: number;
  byPid: Map<number, number>;
  /** The whole computer, all programs. */
  computer: number | null;
}

export function useBetween(before: Reading, now: Reading): Use {
  const lasted = now.uptimeMs - before.uptimeMs;
  const byPid = new Map(
    now.processes.map((p) => {
      const had = before.processes.find((b) => b.pid === p.pid)?.cpuMs ?? 0;
      return [p.pid, share(Math.max(0, p.cpuMs - had), lasted, now.computer.processors)];
    }),
  );
  const [a, b] = [before.computer.cpu, now.computer.cpu];
  const busy = a !== null && b !== null && b.totalMs > a.totalMs ? (100 * Math.max(0, b.busyMs - a.busyMs)) / (b.totalMs - a.totalMs) : null;
  return { total: Math.min(100, [...byPid.values()].reduce((sum, x) => sum + x, 0)), byPid, computer: busy };
}

/** All processes' memory; null when one's is not known. */
export function memoryOf(processes: readonly AppProcess[]): number | null {
  let sum = 0;
  for (const p of processes) {
    if (p.memory === null) {
      return null;
    }
    sum += p.memory;
  }
  return sum;
}

export function cpuOf(processes: readonly AppProcess[]): number {
  return processes.reduce((sum, p) => sum + p.cpuMs, 0);
}

/** A share ("12%", "3.4%", "0.03%"); what is not nothing never reads 0. */
export function formatShare(percent: number): string {
  if (percent <= 0) {
    return "0%";
  }
  if (percent < 0.01) {
    return "<0.01%";
  }
  return `${percent.toFixed(percent < 1 ? 2 : percent < 10 ? 1 : 0)}%`;
}

/** How long something lasted ("8 s", "12 min", "3 h 5 min", "2 d 4 h"). */
export function formatLasted(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) {
    return `${s} s`;
  }
  const min = Math.floor(s / 60);
  if (min < 60) {
    return `${min} min`;
  }
  const h = Math.floor(min / 60);
  const pair = (a: number, unit: string, b: number, small: string): string => (b === 0 ? `${a} ${unit}` : `${a} ${unit} ${b} ${small}`);
  return h < 24 ? pair(h, "h", min % 60, "min") : pair(Math.floor(h / 24), "d", h % 24, "h");
}

const KIND_LABELS: Record<ProcessKind, string> = {
  app: "sotyware",
  page: "Window contents",
  network: "Page loading",
  graphics: "Drawing",
  engine: "Browser engine",
};

export function kindLabel(kind: ProcessKind): string {
  return KIND_LABELS[kind];
}
