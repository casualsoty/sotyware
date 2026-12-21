// The 3D coin's animations (ADR-075): sprite sheets rendered in Blender from
// design/coin-3d/build_coin.py and exported by export_app_sprites.py into
// src/assets/coins/sprites/. Pure rules here; src/CoinSprite.svelte plays them.
//
// Each animation has two sheets: the coin alone and its shadow alone, so the
// page can move the coin without its shadow (falling from the top of the
// window) or hide the shadow (a coin carried in the Backpack). The shadow's
// sheet has smaller frames; both are drawn at the same size.
//
// Every animation starts and ends on a pose another one picks up from, so
// they chain without a jump:
//   spawn: above → rest     idle: rest (loops)    hover: rest → hover
//   collect: hover → gone   lift: rest → held     held: held (loops)
//   drop: held → rest

import meta from "./assets/coins/sprites/sprites.json";
import collectUrl from "./assets/coins/sprites/coin-collect.webp";
import dropUrl from "./assets/coins/sprites/coin-drop.webp";
import heldUrl from "./assets/coins/sprites/coin-held.webp";
import hoverUrl from "./assets/coins/sprites/coin-hover.webp";
import idleUrl from "./assets/coins/sprites/coin-idle.webp";
import liftUrl from "./assets/coins/sprites/coin-lift.webp";
import spawnUrl from "./assets/coins/sprites/coin-spawn.webp";
import collectShadowUrl from "./assets/coins/sprites/shadow-collect.webp";
import dropShadowUrl from "./assets/coins/sprites/shadow-drop.webp";
import heldShadowUrl from "./assets/coins/sprites/shadow-held.webp";
import hoverShadowUrl from "./assets/coins/sprites/shadow-hover.webp";
import idleShadowUrl from "./assets/coins/sprites/shadow-idle.webp";
import liftShadowUrl from "./assets/coins/sprites/shadow-lift.webp";
import spawnShadowUrl from "./assets/coins/sprites/shadow-spawn.webp";

export const COIN_ANIMATIONS = ["spawn", "idle", "hover", "collect", "lift", "held", "drop"] as const;
export type CoinAnimation = (typeof COIN_ANIMATIONS)[number];

export interface Sheet {
  url: string;
  shadowUrl: string;
  frames: number;
  loop: boolean;
}

const URLS: Record<CoinAnimation, string> = {
  spawn: spawnUrl,
  idle: idleUrl,
  hover: hoverUrl,
  collect: collectUrl,
  lift: liftUrl,
  held: heldUrl,
  drop: dropUrl,
};

const SHADOW_URLS: Record<CoinAnimation, string> = {
  spawn: spawnShadowUrl,
  idle: idleShadowUrl,
  hover: hoverShadowUrl,
  collect: collectShadowUrl,
  lift: liftShadowUrl,
  held: heldShadowUrl,
  drop: dropShadowUrl,
};

export const SHEETS: Record<CoinAnimation, Sheet> = Object.fromEntries(
  COIN_ANIMATIONS.map((name) => {
    const a = meta.animations[name];
    return [name, { url: URLS[name], shadowUrl: SHADOW_URLS[name], frames: a.frames, loop: a.loop }];
  }),
) as Record<CoinAnimation, Sheet>;

/** Frames per second the animations were rendered at. */
export const FPS = meta.fps;

/**
 * Where the coin's frame goes and how big it is, for a coin drawn `size` CSS
 * pixels wide: the frame is larger than the coin (room for its shadow, a fall
 * from above, a toss), placed so the coin at rest is centred on the box.
 */
export function frameBox(size: number): { frame: number; left: number; top: number; sheetWidth: number } {
  const scale = size / meta.rest.width;
  const frame = meta.frameSize * scale;
  return {
    frame,
    left: size / 2 - meta.rest.x * scale,
    top: size / 2 - meta.rest.y * scale,
    sheetWidth: meta.columns * frame,
  };
}

/**
 * How far above its place the falling coin is drawn, `step` frames (a
 * fraction, for a smooth fall) into `spawn`, when it starts `distance` CSS
 * pixels above the frame: the rendered fall happens inside the frame, and
 * the page continues it above with the same ease, so the coin comes from
 * the top of the window. 0 once it has landed.
 */
export function fallOffset(step: number, distance: number): number {
  const u = Math.min(1, Math.max(0, step / meta.spawnFallSpan));
  return -distance * (1 - u * u);
}

/** The CSS background position that shows frame `index` of a sheet. */
export function framePosition(index: number, frame: number): string {
  const col = index % meta.columns;
  const row = Math.floor(index / meta.columns);
  return `${-col * frame}px ${-row * frame}px`;
}

/** Sheet height in CSS pixels for an animation, at a given frame size. */
export function sheetHeight(name: CoinAnimation, frame: number): number {
  return Math.ceil(SHEETS[name].frames / meta.columns) * frame;
}

/** The frame an animation ends on (its first, for a loop). */
export function lastFrame(name: CoinAnimation, reverse: boolean): number {
  const n = SHEETS[name].frames;
  if (SHEETS[name].loop) {
    return 0;
  }
  return reverse ? 0 : n - 1;
}

/**
 * The step to start a new animation at. Switching direction on the same
 * sheet (the pointer leaves while the coin is still rising) carries on from
 * the frame shown; anything else starts at the beginning.
 */
export function startStep(name: CoinAnimation, reverse: boolean, previous: { name: CoinAnimation; reverse: boolean; shown: number } | null): number {
  const n = SHEETS[name].frames;
  if (previous === null || previous.name !== name || previous.reverse === reverse || SHEETS[name].loop) {
    return 0;
  }
  return reverse ? n - 1 - previous.shown : previous.shown;
}

/**
 * Which frame step `step` (0, 1, … since the start) shows, and whether a
 * one-shot has finished (it then holds its last frame).
 */
export function frameAt(name: CoinAnimation, reverse: boolean, step: number): { shown: number; done: boolean } {
  const { frames: n, loop } = SHEETS[name];
  let k = step;
  let done = false;
  if (loop) {
    k = ((k % n) + n) % n;
  } else if (k >= n - 1) {
    k = n - 1;
    done = true;
  }
  return { shown: reverse ? n - 1 - k : k, done };
}
