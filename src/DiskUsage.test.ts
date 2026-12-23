// The disk space section (ADR-079) with Tauri's IPC mock playing
// src-tauri/src/disk_usage.rs, which measures and is tested there.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it } from "vitest";
import DiskUsage from "./DiskUsage.svelte";
import { APP_SIZE, parseAppSize } from "./diskUsage";

let app: ReturnType<typeof mount> | undefined;

async function open(answer: () => unknown): Promise<string> {
  mockIPC((cmd) => (cmd === APP_SIZE ? answer() : null));
  app = mount(DiskUsage, { target: document.body });
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
  }
  flushSync();
  return document.body.textContent?.replace(/\s+/g, " ") ?? "";
}

afterEach(() => {
  if (app) {
    void unmount(app);
  }
  app = undefined;
  clearMocks();
  document.body.innerHTML = "";
});

describe("the disk space section", () => {
  it("shows the total and what it is made of", async () => {
    const text = await open(() => ({ program: 20_000_000, data: 300_000, locations: 125_000_000, webview: 4_700_000 }));
    expect(text).toContain("sotyware takes 150 MB on this computer");
    for (const part of ["Program 20.0 MB", "Your data 300 kB", "Location data 125 MB", "Cache 4.70 MB"]) {
      expect(text).toContain(part);
    }
  });

  it("leaves out location data that is not there, and says what is unknown", async () => {
    const text = await open(() => ({ program: null, data: 300_000, locations: 0, webview: 0 }));
    expect(text).not.toContain("Location data");
    expect(text).toContain("Program unknown");
  });

  it("tells why it could not be measured", async () => {
    expect(
      await open(() => {
        throw "no disk";
      }),
    ).toContain("The disk space could not be measured: no disk");
  });

  it("refuses an answer of another shape", () => {
    expect(() => parseAppSize({ program: 1, data: -1, locations: 0, webview: 0 })).toThrow(/^invalid app size/);
    expect(() => parseAppSize(null)).toThrow(/^invalid app size/);
  });
});
