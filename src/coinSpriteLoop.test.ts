// The coin's animation loop (ADR-075) only runs while the window has the
// focus, and not for ever (ADR-083). The frames are stepped by hand.
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import CoinSprite from "./CoinSprite.svelte";
import { SHEETS } from "./coinSprite";

let frames: Map<number, FrameRequestCallback>;
let now = 0;
let focused = true;
let app: ReturnType<typeof mount> | undefined;

/** One screen refresh; how many callbacks were waiting for it. */
function refresh(): number {
  const waiting = [...frames.values()];
  frames.clear();
  now += 1000 / 60;
  waiting.forEach((f) => f(now));
  flushSync();
  return waiting.length;
}

const shown = (): string => document.querySelector<HTMLElement>(".frame.coin")!.style.backgroundPosition;

beforeEach(() => {
  frames = new Map();
  now = 0;
  focused = true;
  let id = 0;
  vi.stubGlobal("requestAnimationFrame", (f: FrameRequestCallback) => (frames.set(++id, f), id));
  vi.stubGlobal("cancelAnimationFrame", (i: number) => frames.delete(i));
  vi.spyOn(document, "hasFocus").mockImplementation(() => focused);
});

afterEach(() => {
  if (app) {
    void unmount(app);
  }
  app = undefined;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

it("rests while another window has the focus and carries on from the same frame", () => {
  app = mount(CoinSprite, { target: document.body, props: { animation: "idle" } });
  flushSync();
  for (let i = 0; i < 6; i++) {
    expect(refresh()).toBe(1);
  }
  focused = false;
  refresh();
  const at = shown();
  expect(refresh()).toBe(0);
  focused = true;
  window.dispatchEvent(new Event("focus"));
  flushSync();
  expect(shown()).toBe(at);
  refresh();
  refresh();
  expect(shown()).not.toBe(at);
});

it("rests on its first frame after ten rounds, until the window gets the focus again", () => {
  app = mount(CoinSprite, { target: document.body, props: { animation: "idle" } });
  flushSync();
  const first = shown();
  for (let i = 0; i < 10 * SHEETS.idle.frames - 5; i++) {
    refresh();
  }
  expect(frames.size).toBe(1);
  for (let i = 0; i < 10; i++) {
    refresh();
  }
  expect(frames.size).toBe(0);
  expect(shown()).toBe(first);
  window.dispatchEvent(new Event("focus"));
  expect(frames.size).toBe(1);
});

it("lets a one-shot end without the focus, and then waits", () => {
  focused = false;
  const onend = vi.fn();
  app = mount(CoinSprite, { target: document.body, props: { animation: "hover", then: "idle", onend } });
  flushSync();
  for (let i = 0; i < 40; i++) {
    refresh();
  }
  expect(onend).toHaveBeenCalledOnce();
  expect(frames.size).toBe(0);
});

it("does not wake up for a focus once it is gone", () => {
  focused = false;
  app = mount(CoinSprite, { target: document.body, props: { animation: "idle" } });
  flushSync();
  refresh();
  void unmount(app);
  app = undefined;
  window.dispatchEvent(new Event("focus"));
  expect(frames.size).toBe(0);
});
