// Coins for the shell (ADR-063): the amount the sidebar shows and the one
// coin on its way or shown. Rust says when the next coin appears (between
// one second and a minute); this model waits that long, then places it at
// a random spot. A coin stays until it is clicked; the next one is asked for
// after that. Nothing polls: the status is read again when `refresh` is
// called (startup, focus, a sync, a page change, a feature switched).
import { CloudCommandError } from "./cloud";
import { collectCoin, coinsStatus, nextCoin, type CoinsStatus } from "./coins";

/** A coin shown: its id and where, as fractions of the free width and
 * height (so it stays inside when the window is resized). */
export interface ShownCoin {
  id: number;
  x: number;
  y: number;
}

export interface Timers {
  set: (f: () => void, ms: number) => unknown;
  clear: (handle: unknown) => void;
}

const REAL_TIMERS: Timers = {
  set: (f, ms) => setTimeout(f, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

export class CoinsModel {
  status = $state<CoinsStatus | null>(null);
  coin = $state<ShownCoin | null>(null);
  error = $state<string | null>(null);
  private timer: unknown = null;
  /** A coin was asked for and has not been shown yet. */
  private pending = false;
  private stopped = true;

  constructor(
    private readonly random: () => number = Math.random,
    private readonly timers: Timers = REAL_TIMERS,
  ) {}

  async start(): Promise<void> {
    this.stopped = false;
    await this.refresh();
  }

  stop(): void {
    this.stopped = true;
    this.cancel();
  }

  /** Reads the Coins again; asks for a coin if coins are on and none is on
   * its way, and takes the shown one away if they are off. */
  async refresh(): Promise<void> {
    try {
      this.status = await coinsStatus();
      this.error = this.status.storageError;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      return;
    }
    if (!this.status.appearing) {
      this.cancel();
      return;
    }
    await this.next();
  }

  /** Collects the coin shown. */
  async collect(): Promise<void> {
    const coin = this.coin;
    if (coin === null) {
      return;
    }
    this.coin = null;
    let failure: string | null = null;
    try {
      await collectCoin(coin.id);
    } catch (e) {
      // A coin that is gone (coins switched off meanwhile) is no error to
      // show; Coins that could not be saved are.
      if (!(e instanceof CloudCommandError && e.kind === "invalid-input")) {
        failure = e instanceof Error ? e.message : String(e);
      }
    }
    await this.refresh();
    if (failure !== null) {
      this.error = failure;
    }
  }

  private cancel(): void {
    if (this.timer !== null) {
      this.timers.clear(this.timer);
      this.timer = null;
    }
    this.pending = false;
    this.coin = null;
  }

  private async next(): Promise<void> {
    if (this.stopped || this.coin !== null || this.pending) {
      return;
    }
    this.pending = true;
    let offer;
    try {
      offer = await nextCoin();
    } catch (e) {
      this.pending = false;
      this.error = e instanceof Error ? e.message : String(e);
      return;
    }
    if (offer === null || this.stopped || !this.pending) {
      this.pending = false;
      return;
    }
    const id = offer.id;
    this.timer = this.timers.set(() => {
      this.timer = null;
      this.pending = false;
      if (!this.stopped) {
        this.coin = { id, x: this.random(), y: this.random() };
      }
    }, offer.delayMs);
  }
}
