// Typed access to the volume mixer (ADR-066; src-tauri/src/mixer/). Rust
// reads and sets every volume through the system's audio API; the page
// shows what it returns. Responses are checked, so a Rust/TypeScript
// mismatch fails loudly.
import { call } from "./cloud";

export const VOLUME_MIXER = "volume_mixer";
export const SET_MIXER_LEVEL = "set_mixer_level";
export const SET_MIXER_MUTED = "set_mixer_muted";

/** The highest level (`MAX_LEVEL` in src-tauri/src/mixer/model.rs). */
export const MAX_LEVEL = 100;
/** How much one notch of the mouse wheel changes a volume, in percent:
 * one, the finest a level can change (the maintainer's choice, finer than
 * Windows' own volume flyout's 2). */
export const WHEEL_STEP = 1;
/** The channel id of the output device (`OUTPUT_ID`). */
export const OUTPUT_ID = "output";

/** `Channel` in src-tauri/src/mixer/model.rs. */
export interface Channel {
  id: string;
  name: string;
  /** Whole percent, 0 to 100. */
  level: number;
  muted: boolean;
  /** The program is playing sound now. */
  active: boolean;
}

/** `MixerStatus` in src-tauri/src/mixer/mod.rs. */
export interface MixerStatus {
  enabled: boolean;
  unavailable: string | null;
  output: Channel | null;
  apps: Channel[];
}

function invalid(what: string, value: unknown): Error {
  return new Error(`invalid ${what}: ${JSON.stringify(value)}`);
}

function isLevel(v: unknown): v is number {
  return typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= MAX_LEVEL;
}

export function parseChannel(value: unknown): Channel {
  if (typeof value !== "object" || value === null) {
    throw invalid("mixer channel", value);
  }
  const { id, name, level, muted, active } = value as Record<string, unknown>;
  if (typeof id !== "string" || typeof name !== "string" || !isLevel(level) || typeof muted !== "boolean" || typeof active !== "boolean") {
    throw invalid("mixer channel", value);
  }
  return { id, name, level, muted, active };
}

export function parseMixerStatus(value: unknown): MixerStatus {
  if (typeof value !== "object" || value === null) {
    throw invalid("mixer status", value);
  }
  const { enabled, unavailable, output, apps } = value as Record<string, unknown>;
  if (typeof enabled !== "boolean" || (unavailable !== null && typeof unavailable !== "string") || !Array.isArray(apps)) {
    throw invalid("mixer status", value);
  }
  return {
    enabled,
    unavailable,
    output: output === null ? null : parseChannel(output),
    apps: apps.map(parseChannel),
  };
}

/** The output's volume and each program's, now. */
export async function readMixer(): Promise<MixerStatus> {
  return parseMixerStatus(await call(VOLUME_MIXER));
}

/** Sets a channel's level; returns it as the system now has it. */
export async function setMixerLevel(channel: string, level: number): Promise<Channel> {
  return parseChannel(await call(SET_MIXER_LEVEL, { channel, level }));
}

/** Mutes or unmutes a channel; returns it as the system now has it. */
export async function setMixerMuted(channel: string, muted: boolean): Promise<Channel> {
  return parseChannel(await call(SET_MIXER_MUTED, { channel, muted }));
}

/** A level kept within 0–100, in whole percent. */
export function clampLevel(level: number): number {
  if (Number.isNaN(level)) {
    return 0;
  }
  return Math.min(MAX_LEVEL, Math.max(0, Math.round(level)));
}

/** What one wheel event moves, as `WheelEvent` gives it. */
export interface WheelInput {
  deltaY: number;
  /** 0 pixels, 1 lines, 2 pages (`WheelEvent.deltaMode`). */
  deltaMode: number;
}

/** How far a wheel moves before it counts as a notch, in pixels. A
 * mouse wheel's notch is more than this on every platform; a touchpad's
 * small movements add up to it. */
export const NOTCH_PIXELS = 50;

/**
 * Turns wheel movement into volume steps: up raises, down lowers, one step
 * per notch. `carry` is the movement left over from earlier events (a
 * touchpad's), returned updated. Steps are whole: −2 means two notches down.
 */
export function wheelSteps(event: WheelInput, carry: number): { steps: number; carry: number } {
  const scale = event.deltaMode === 1 ? 40 : event.deltaMode === 2 ? 800 : 1;
  const pixels = event.deltaY * scale;
  // A full notch counts at once, whatever pixels the platform gives it.
  if (Math.abs(pixels) >= NOTCH_PIXELS) {
    return { steps: pixels > 0 ? -1 : 1, carry: 0 };
  }
  // Movement in the other direction starts again from nothing.
  const total = Math.sign(pixels) !== Math.sign(carry) ? pixels : carry + pixels;
  const notches = Math.trunc(total / NOTCH_PIXELS);
  // `0 - x`, not `-x`: no negative zero.
  return { steps: 0 - notches, carry: total - notches * NOTCH_PIXELS };
}

/**
 * Sends a channel's level to Rust one request at a time: while one is on
 * its way, only the latest level asked for waits, so a slider dragged or a
 * wheel spun fast never queues stale levels, and the last level asked for
 * is the one the system ends at.
 */
export class LevelSender {
  #busy = false;
  #pending: number | null = null;

  constructor(
    private readonly send: (level: number) => Promise<void>,
    private readonly onerror: (e: unknown) => void,
  ) {}

  /** Asks for `level`; resolves once no request is waiting any more. */
  async set(level: number): Promise<void> {
    this.#pending = level;
    if (this.#busy) {
      return;
    }
    this.#busy = true;
    try {
      while (this.#pending !== null) {
        const next = this.#pending;
        this.#pending = null;
        try {
          await this.send(next);
        } catch (e) {
          this.onerror(e);
        }
      }
    } finally {
      this.#busy = false;
    }
  }

  /** A request is on its way or waiting. */
  get busy(): boolean {
    return this.#busy;
  }

  /** A newer level waits to be sent: what the system answers now is
   * already out of date. */
  get waiting(): boolean {
    return this.#pending !== null;
  }
}
