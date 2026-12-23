// How much space sotyware takes on the disk (ADR-079;
// src-tauri/src/disk_usage.rs). The response is checked, so a
// Rust/TypeScript mismatch fails loudly.
import { invoke } from "@tauri-apps/api/core";

export const APP_SIZE = "app_size";

/** `AppSize` in disk_usage.rs, in bytes. */
export interface AppSize {
  /** `null`: not known. */
  program: number | null;
  data: number;
  locations: number;
  webview: number;
}

export function parseAppSize(v: unknown): AppSize {
  const o = (typeof v === "object" && v !== null ? v : {}) as Record<string, unknown>;
  const num = (key: string): number => {
    const n = o[key];
    if (typeof n !== "number" || !Number.isFinite(n) || n < 0) {
      throw new Error(`invalid app size: ${JSON.stringify(v)}`);
    }
    return n;
  };
  return { program: o["program"] === null ? null : num("program"), data: num("data"), locations: num("locations"), webview: num("webview") };
}

export async function readAppSize(): Promise<AppSize> {
  return parseAppSize(await invoke(APP_SIZE));
}
