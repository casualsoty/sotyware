// The 3D coin's playback rules (ADR-075): which frame a step shows, where a
// reversed animation picks up, and where the frame goes around the coin.
import { describe, expect, it } from "vitest";
import meta from "./assets/coins/sprites/sprites.json";
import { COIN_ANIMATIONS, FPS, SHEETS, cutBox, fallOffset, frameAt, frameBox, framePosition, lastFrame, sheetSize, startStep, stepAt, type CoinAnimation } from "./coinSprite";

const FILES = import.meta.glob<string>("./assets/coins/sprites/*.webp", { query: "?inline", import: "default", eager: true });

/** A sheet's size in pixels, from its WebP header (extended format: it has transparency). */
function webpSize(file: string): { width: number; height: number } {
  const head = atob(FILES[`./assets/coins/sprites/${file}`]!.split(",")[1]!.slice(0, 40));
  expect(head.slice(8, 16), file).toBe("WEBPVP8X");
  const at = (i: number): number => 1 + head.charCodeAt(i) + (head.charCodeAt(i + 1) << 8) + (head.charCodeAt(i + 2) << 16);
  return { width: at(24), height: at(27) };
}

describe("coin sprite sheets", () => {
  it("has a sheet with frames for every animation the app plays", () => {
    for (const name of COIN_ANIMATIONS) {
      expect(SHEETS[name].frames, name).toBeGreaterThan(1);
      expect(SHEETS[name].url, name).toBeTruthy();
      expect(SHEETS[name].shadowUrl, name).toContain(`shadow-${name}`);
    }
    expect(COIN_ANIMATIONS.filter((n) => SHEETS[n].loop)).toEqual(["idle", "held"]);
  });

  it("loops a loop and holds a one-shot on its last frame", () => {
    const idle = SHEETS.idle.frames;
    expect(frameAt("idle", false, idle + 3)).toEqual({ shown: 3, done: false });
    const hover = SHEETS.hover.frames;
    expect(frameAt("hover", false, 2)).toEqual({ shown: 2, done: false });
    expect(frameAt("hover", false, hover + 5)).toEqual({ shown: hover - 1, done: true });
    expect(frameAt("hover", true, 0)).toEqual({ shown: hover - 1, done: false });
    expect(frameAt("hover", true, hover)).toEqual({ shown: 0, done: true });
  });

  it("reverses from the frame shown, and starts anything else at the beginning", () => {
    const n = SHEETS.hover.frames;
    // The pointer leaves while the coin is rising, on frame 3: back from 3.
    const back = startStep("hover", true, { name: "hover", reverse: false, shown: 3 });
    expect(frameAt("hover", true, back).shown).toBe(3);
    expect(back).toBe(n - 4);
    // And comes back while it sinks, on frame 2: up from 2.
    expect(startStep("hover", false, { name: "hover", reverse: true, shown: 2 })).toBe(2);
    // The same animation again, another one, or a first one: from the start.
    expect(startStep("drop", false, { name: "drop", reverse: false, shown: SHEETS.drop.frames - 1 })).toBe(0);
    expect(startStep("collect", false, { name: "idle", reverse: false, shown: 40 })).toBe(0);
    expect(startStep("spawn", false, null)).toBe(0);
  });

  it("starts hover from as high as the waiting coin has floated", () => {
    const from = (shown: number): number => startStep("hover", false, { name: "idle", reverse: false, shown });
    expect(from(0)).toBe(0);
    const top = from(SHEETS.idle.frames / 2);
    expect(top).toBe(Math.round(meta.idleHoverShare * (SHEETS.hover.frames - 1)));
    expect(top).toBeGreaterThan(0);
    expect(from(SHEETS.idle.frames - 1)).toBe(0);
  });

  it("plays 60 frames a second, each once on a 60 Hz screen even with timer jitter", () => {
    expect(FPS).toBe(60);
    const jitter = [0, -0.4, 0.3, -0.1, 0.4];
    const steps = Array.from({ length: 200 }, (_, i) => stepAt(0, (i * 1000) / 60 + jitter[i % jitter.length]!));
    expect(steps).toEqual(Array.from({ length: 200 }, (_, i) => i));
    expect(stepAt(3, 1000)).toBe(63);
  });

  it("draws every frame on whole device pixels, so the coin does not shake", () => {
    for (const ratio of [1, 1.25, 1.5, 1.75, 2]) {
      for (const size of [36, 40, 48]) {
        const box = frameBox(size, ratio);
        const cuts = COIN_ANIMATIONS.flatMap((n) => [SHEETS[n].cut, SHEETS[n].shadowCut]).map((c) => cutBox(c, box));
        for (const v of [box.frame, box.left, box.top, ...cuts.flatMap((c) => [c.left, c.top, c.width, c.height])]) {
          expect(Math.abs(v * ratio - Math.round(v * ratio)), `${size} at ${ratio}`).toBeLessThan(1e-9);
        }
      }
    }
  });

  it("continues spawn's fall above the frame with the rendered ease, and lands with it", () => {
    const span = meta.spawnFallSpan;
    expect(span).toBeGreaterThan(1);
    expect(span).toBeLessThan(SHEETS.spawn.frames);
    expect(fallOffset(0, 600)).toBe(-600);
    expect(fallOffset(span / 2, 600)).toBeCloseTo(-450);
    expect(fallOffset(span, 600)).toBeCloseTo(0);
    expect(fallOffset(span + 5, 600)).toBeCloseTo(0);
    expect(fallOffset(3, 0)).toBeCloseTo(0);
  });

  it("shows a one-shot's end and a loop's first frame when nothing moves", () => {
    expect(lastFrame("drop", false)).toBe(SHEETS.drop.frames - 1);
    expect(lastFrame("hover", true)).toBe(0);
    expect(lastFrame("idle", false)).toBe(0);
  });

  it("centres the coin at rest on its box and scales the sheet with it", () => {
    const box = frameBox(meta.rest.width / 2);
    expect(box.frame).toBe(meta.frameSize / 2);
    expect(Math.abs(box.left + meta.rest.x / 2 - meta.rest.width / 4)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(box.top + meta.rest.y / 2 - meta.rest.width / 4)).toBeLessThanOrEqual(0.5);
  });

  it("shows one frame of a sheet in percent", () => {
    // hover: 19 frames in two rows of ten.
    expect(sheetSize("hover")).toBe("1000% 200%");
    expect(framePosition("hover", 0)).toBe("0% 0%");
    expect(framePosition("hover", 9)).toBe("100% 0%");
    expect(framePosition("hover", 10)).toBe("0% 100%");
  });

  it("draws the coin about as wide as asked for", () => {
    for (const ratio of [1, 1.25, 1.5, 1.75, 2]) {
      for (const size of [36, 40, 48]) {
        const wide = frameBox(size, ratio).scale * meta.rest.width;
        expect(Math.abs(wide - size) * ratio, `${size} at ${ratio}`).toBeLessThanOrEqual(1);
      }
    }
  });

  // The browser keeps every pixel of a decoded sheet, empty or not (ADR-084).
  it("keeps the decoded sheets small, and says how big they are", () => {
    const bytes = (name: CoinAnimation): number => {
      let total = 0;
      for (const [kind, cut, scale] of [
        ["coin", SHEETS[name].cut, 1],
        ["shadow", SHEETS[name].shadowCut, meta.shadowFrameSize / meta.frameSize],
      ] as const) {
        const { width, height } = webpSize(`${kind}-${name}.webp`);
        expect(width, `${kind}-${name}`).toBe(meta.columns * cut.width * scale);
        expect(height, `${kind}-${name}`).toBe(Math.ceil(SHEETS[name].frames / meta.columns) * cut.height * scale);
        total += width * height * 4;
      }
      return total;
    };
    const onDashboard = bytes("spawn") + bytes("idle") + bytes("hover") + bytes("collect");
    expect(onDashboard).toBeLessThan(26_000_000);
    expect(bytes("lift") + bytes("held") + bytes("drop")).toBeLessThan(26_000_000);
    expect(bytes("hover")).toBeLessThan(bytes("idle") / 5);
  });
});
