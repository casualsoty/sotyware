// The 3D coin's playback rules (ADR-075): which frame a step shows, where a
// reversed animation picks up, and where the frame goes around the coin.
import { describe, expect, it } from "vitest";
import meta from "./assets/coins/sprites/sprites.json";
import { COIN_ANIMATIONS, SHEETS, fallOffset, frameAt, frameBox, framePosition, lastFrame, sheetHeight, startStep } from "./coinSprite";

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
    expect(startStep("hover", false, { name: "idle", reverse: false, shown: 40 })).toBe(0);
    expect(startStep("spawn", false, null)).toBe(0);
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
    expect(box.left + (meta.rest.x / 2)).toBeCloseTo(meta.rest.width / 4);
    expect(box.top + (meta.rest.y / 2)).toBeCloseTo(meta.rest.width / 4);
    expect(box.sheetWidth).toBe(meta.columns * box.frame);
    expect(framePosition(0, 50)).toBe("0px 0px");
    expect(framePosition(meta.columns + 2, 50)).toBe("-100px -50px");
    expect(sheetHeight("hover", 50)).toBe(Math.ceil(SHEETS.hover.frames / meta.columns) * 50);
  });
});
