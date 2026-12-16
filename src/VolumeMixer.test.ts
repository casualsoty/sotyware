// Headless tests of the Volume Mixer page and its typed wrapper (ADR-066).
// The Rust side is Tauri's IPC mock, playing src-tauri/src/mixer/ with an
// output and two programs.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, tick, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import VolumeMixer from "./VolumeMixer.svelte";
import {
  LevelSender,
  NOTCH_PIXELS,
  OUTPUT_ID,
  SET_MIXER_LEVEL,
  SET_MIXER_MUTED,
  VOLUME_MIXER,
  WHEEL_STEP,
  clampLevel,
  parseMixerStatus,
  wheelSteps,
  type Channel,
  type MixerStatus,
} from "./volumeMixer";

function channel(overrides: Partial<Channel> = {}): Channel {
  return { id: "app:pid-1", name: "Firefox", level: 50, muted: false, active: true, ...overrides };
}

let current: MixerStatus;
let calls: { cmd: string; payload: unknown }[];
let page: ReturnType<typeof mount> | undefined;
let opened: number;

function find(id: string): Channel | undefined {
  return [current.output, ...current.apps].find((c) => c?.id === id) ?? undefined;
}

function backend(cmd: string, payload: unknown): unknown {
  calls.push({ cmd, payload });
  switch (cmd) {
    case VOLUME_MIXER:
      return current;
    case SET_MIXER_LEVEL: {
      const { channel: id, level } = payload as { channel: string; level: number };
      const ch = find(id);
      if (ch === undefined) {
        throw { kind: "invalid-input", message: "this program is no longer playing sound" };
      }
      ch.level = level;
      return { ...ch };
    }
    case SET_MIXER_MUTED: {
      const { channel: id, muted } = payload as { channel: string; muted: boolean };
      const ch = find(id);
      if (ch === undefined) {
        throw { kind: "invalid-input", message: "this program is no longer playing sound" };
      }
      ch.muted = muted;
      return { ...ch };
    }
    default:
      return null;
  }
}

async function settle(): Promise<void> {
  for (let i = 0; i < 6; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

function row(id: string): HTMLElement {
  const r = document.querySelector<HTMLElement>(`[data-channel="${id}"]`);
  if (r === null) {
    throw new Error(`no channel ${id} in ${document.body.innerHTML}`);
  }
  return r;
}

function slider(id: string): HTMLInputElement {
  const s = row(id).querySelector<HTMLInputElement>('input[type="range"]');
  if (s === null) {
    throw new Error(`no slider for ${id}`);
  }
  return s;
}

function wheel(el: Element, deltaY: number): WheelEvent {
  const e = new WheelEvent("wheel", { deltaY, deltaMode: 0, bubbles: true, cancelable: true });
  el.dispatchEvent(e);
  return e;
}

function levelsSet(): { channel: string; level: number }[] {
  return calls.filter((c) => c.cmd === SET_MIXER_LEVEL).map((c) => c.payload as { channel: string; level: number });
}

beforeEach(() => {
  current = {
    enabled: true,
    unavailable: null,
    output: channel({ id: OUTPUT_ID, name: "Speakers", level: 40 }),
    apps: [channel(), channel({ id: "app:pid-2", name: "Spotify", level: 80, active: false })],
  };
  calls = [];
  opened = 0;
  mockIPC(backend);
});

afterEach(() => {
  if (page !== undefined) {
    unmount(page);
    page = undefined;
  }
  clearMocks();
  document.body.innerHTML = "";
});

async function open(): Promise<void> {
  page = mount(VolumeMixer, { target: document.body, props: { onopenfeatures: () => (opened += 1) } });
  await settle();
}

describe("volume mixer helpers", () => {
  it("checks Rust's answers", () => {
    expect(parseMixerStatus(current)).toEqual(current);
    expect(() => parseMixerStatus({ ...current, apps: [channel({ level: 101 })] })).toThrow();
    expect(() => parseMixerStatus({ ...current, output: { id: "output" } })).toThrow();
    expect(() => parseMixerStatus(null)).toThrow();
  });

  it("keeps levels whole and within 0–100", () => {
    expect([clampLevel(-3), clampLevel(42.6), clampLevel(140), clampLevel(Number.NaN)]).toEqual([0, 43, 100, 0]);
  });

  it("counts one step per wheel notch, up raising and down lowering", () => {
    expect(wheelSteps({ deltaY: -100, deltaMode: 0 }, 0)).toEqual({ steps: 1, carry: 0 });
    expect(wheelSteps({ deltaY: 120, deltaMode: 0 }, 0)).toEqual({ steps: -1, carry: 0 });
    expect(wheelSteps({ deltaY: 53, deltaMode: 0 }, 0).steps).toBe(-1);
    expect(wheelSteps({ deltaY: -3, deltaMode: 1 }, 0).steps).toBe(1);
    expect(wheelSteps({ deltaY: 1, deltaMode: 2 }, 0).steps).toBe(-1);
  });

  it("adds up a touchpad's small movements, starting again when it turns", () => {
    let carry = 0;
    let steps = 0;
    for (let i = 0; i < 5; i++) {
      const r = wheelSteps({ deltaY: -(NOTCH_PIXELS / 4), deltaMode: 0 }, carry);
      carry = r.carry;
      steps += r.steps;
    }
    expect(steps).toBe(1);
    expect(carry).toBe(-NOTCH_PIXELS / 4);
    const turned = wheelSteps({ deltaY: 10, deltaMode: 0 }, carry);
    expect(turned).toEqual({ steps: 0, carry: 10 });
  });

  it("sends one level at a time and only the latest one waiting", async () => {
    const sent: number[] = [];
    const releases: (() => void)[] = [];
    const sender = new LevelSender(
      (level) =>
        new Promise<void>((resolve) => {
          sent.push(level);
          releases.push(resolve);
        }),
      () => {},
    );
    const done = sender.set(10);
    void sender.set(20);
    void sender.set(30);
    expect(sent).toEqual([10]);
    expect(sender.waiting).toBe(true);
    releases.shift()?.();
    await tick();
    await new Promise((r) => setTimeout(r, 0));
    expect(sent).toEqual([10, 30]);
    releases.shift()?.();
    await done;
    expect(sender.busy).toBe(false);
  });

  it("goes on after a failed request", async () => {
    const errors: unknown[] = [];
    const sent: number[] = [];
    const sender = new LevelSender(async (level) => {
      sent.push(level);
      if (level === 1) {
        throw new Error("gone");
      }
    }, (e) => errors.push(e));
    await sender.set(1);
    await sender.set(2);
    expect(sent).toEqual([1, 2]);
    expect(errors).toHaveLength(1);
  });
});

describe("the Volume Mixer page", () => {
  it("shows the output and each program", async () => {
    await open();
    expect(row(OUTPUT_ID).textContent).toContain("Speakers");
    expect(slider(OUTPUT_ID).value).toBe("40");
    expect(row("app:pid-1").textContent).toContain("Playing");
    expect(row("app:pid-2").textContent).toContain("Not playing now");
    expect(slider("app:pid-2").value).toBe("80");
  });

  it("turns a slider up and down with the mouse wheel", async () => {
    await open();
    const up = wheel(slider("app:pid-1"), -100);
    expect(up.defaultPrevented).toBe(true);
    await settle();
    expect(slider("app:pid-1").value).toBe(String(50 + WHEEL_STEP));
    expect(current.apps[0]?.level).toBe(50 + WHEEL_STEP);
    // Over the number next to the track too.
    wheel(row(OUTPUT_ID).querySelector(".value") as Element, 100);
    await settle();
    expect(current.output?.level).toBe(40 - WHEEL_STEP);
    expect(levelsSet()).toEqual([
      { channel: "app:pid-1", level: 50 + WHEEL_STEP },
      { channel: OUTPUT_ID, level: 40 - WHEEL_STEP },
    ]);
  });

  it("stops at 0 and 100 without asking Rust again", async () => {
    current.apps[0] = channel({ level: 99 });
    await open();
    wheel(slider("app:pid-1"), -100);
    wheel(slider("app:pid-1"), -100);
    await settle();
    expect(current.apps[0]?.level).toBe(100);
    wheel(slider("app:pid-1"), -100);
    await settle();
    expect(levelsSet()).toEqual([{ channel: "app:pid-1", level: 100 }]);
  });

  it("ends at the last level a fast wheel asked for", async () => {
    await open();
    for (let i = 0; i < 5; i++) {
      wheel(slider(OUTPUT_ID), 100);
    }
    await settle();
    expect(current.output?.level).toBe(40 - 5 * WHEEL_STEP);
    expect(slider(OUTPUT_ID).value).toBe(String(40 - 5 * WHEEL_STEP));
    expect(levelsSet().length).toBeLessThan(5);
  });

  it("leaves the page's own scrolling alone outside the sliders", async () => {
    await open();
    const e = wheel(row("app:pid-1").querySelector(".name") as Element, -100);
    expect(e.defaultPrevented).toBe(false);
    expect(levelsSet()).toEqual([]);
  });

  it("follows a dragged slider", async () => {
    await open();
    const s = slider("app:pid-2");
    s.value = "15";
    s.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    expect(current.apps[1]?.level).toBe(15);
  });

  it("mutes and unmutes", async () => {
    await open();
    const mute = row("app:pid-1").querySelector<HTMLButtonElement>("button.mute");
    expect(mute?.getAttribute("aria-label")).toBe("Mute Firefox");
    mute?.click();
    await settle();
    expect(current.apps[0]?.muted).toBe(true);
    expect(mute?.getAttribute("aria-pressed")).toBe("true");
    expect(mute?.getAttribute("aria-label")).toBe("Unmute Firefox");
  });

  it("says when a program is gone and reads the volumes again", async () => {
    await open();
    current.apps = current.apps.filter((a) => a.id !== "app:pid-1");
    wheel(slider("app:pid-1"), -100);
    await settle();
    expect(document.querySelector('[role="alert"]')?.textContent).toContain("no longer playing sound");
    expect(document.querySelector('[data-channel="app:pid-1"]')).toBeNull();
  });

  it("offers to turn the feature on when it is off", async () => {
    current = { enabled: false, unavailable: null, output: null, apps: [] };
    await open();
    expect(document.body.textContent).toContain("turned off");
    const on = [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Turn it on"));
    on?.click();
    expect(opened).toBe(1);
  });

  it("says why the mixer is not available", async () => {
    current = { enabled: true, unavailable: "no PulseAudio or PipeWire sound server answered", output: null, apps: [] };
    await open();
    expect(document.body.textContent).toContain("not available here: no PulseAudio or PipeWire sound server answered");
    expect(document.querySelector('input[type="range"]')).toBeNull();
  });

  it("reads the volumes again when the window gets focus", async () => {
    await open();
    const before = calls.filter((c) => c.cmd === VOLUME_MIXER).length;
    current.apps[1] = channel({ id: "app:pid-2", name: "Spotify", level: 5 });
    window.dispatchEvent(new Event("focus"));
    await settle();
    expect(calls.filter((c) => c.cmd === VOLUME_MIXER).length).toBe(before + 1);
    expect(slider("app:pid-2").value).toBe("5");
  });
});
