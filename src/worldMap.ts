// The Network page's world map (ADR-078): where a traced route's steps
// roughly are, and the geometry of a map that zooms from the whole world to
// a city. Pure rules; NetworkWorldMap.svelte draws them. The background
// (assets/world-map.json) is built by scripts/build-world-map.mjs.
import { LOCALE } from "./format";
import type { Place, Route } from "./network";
import { hopTitle } from "./networkMap";

/** The map's width and height in its own units, as in the build script. */
export const SIZE = 20_000;
const MAX_LATITUDE = 85;
const EARTH_KM = 40_075;

export interface WorldMap {
  /** Every country's outline as one SVG path. */
  land: string;
  /** Name, latitude, longitude, rank (0: the largest), the largest first. */
  cities: [string, number, number, number][];
  /** Airport code → city, latitude, longitude. */
  airports: Record<string, [string, number, number]>;
}

/** The background, in its own chunk: loaded only when a map is shown. */
export async function loadWorldMap(): Promise<WorldMap> {
  const text = (await import("./assets/world-map.json?raw")).default;
  const map = JSON.parse(text) as WorldMap & { size: number };
  if (map.size !== SIZE) {
    throw new Error("the world map was built for another size");
  }
  return map;
}

// ------------------------------------------------------------- places

export interface Point {
  latitude: number;
  longitude: number;
}

/** A place on the map, with every step in a row that is there. */
export interface Spot extends Point {
  /** `address`: where the provider registered this computer's public
   * address. That is not where the computer is, nor a step of the route. */
  kind: "address" | "step" | "site";
  title: string;
  place: string;
  /** `null` for the public address. */
  steps: [number, number] | null;
  ms: number | null;
  /** Roughly how far off it may be; 0 where nothing can be said. */
  radiusKm: number;
}

export interface Placed {
  spots: Spot[];
  /** Why the other steps are not on the map, a sentence each. */
  missing: string[];
}

/** The database gives cities; how far off they are it does not say. */
const CITY_KM = 100;
const COUNTRY_KM = 500;
/** Cloudflare names its site by the nearest airport. */
const SITE_KM = 30;
/** Places this near each other are one spot. */
const SAME_KM = 20;
/** Light in glass goes 200 km in a millisecond, there and back 100. */
const KM_PER_MS = 100;

export function distanceKm(a: Point, b: Point): number {
  const rad = Math.PI / 180;
  const h =
    Math.sin(((b.latitude - a.latitude) * rad) / 2) ** 2 +
    Math.cos(a.latitude * rad) * Math.cos(b.latitude * rad) * Math.sin(((b.longitude - a.longitude) * rad) / 2) ** 2;
  return (EARTH_KM / Math.PI) * Math.asin(Math.min(1, Math.sqrt(h)));
}

/** The addresses to locate: this computer's, then each step's that has a
 * place at all. The target is left out: it is in many places at once, and
 * its site says in which one it answered. */
export function addressesOf(route: Route): string[] {
  const steps = route.hops.slice(0, route.reached ? -1 : undefined);
  return [route.publicIp, ...steps.map((h) => h.ip)].filter((ip): ip is string => ip !== null && hopTitle(ip) === "Internet router");
}

const countries = new Intl.DisplayNames(LOCALE, { type: "region" });

function nameOf(p: Place): string {
  const country = p.country === null ? null : (countries.of(p.country) ?? p.country);
  return [p.city, country].filter((x) => x !== null).join(", ") || "Unknown place";
}

const range = (list: number[]): string => {
  const runs: [number, number][] = [];
  for (const n of list) {
    const last = runs.at(-1);
    if (last !== undefined && last[1] === n - 1) {
      last[1] = n;
    } else {
      runs.push([n, n]);
    }
  }
  return `${list.length === 1 ? "Step" : "Steps"} ${runs.map(([a, b]) => (a === b ? `${a}` : `${a}–${b}`)).join(", ")}`;
};

/** "Step 3" or "Steps 3–5". */
export const stepsLabel = ([from, to]: [number, number]): string => (from === to ? `Step ${from}` : `Steps ${from}–${to}`);

/** Puts a route on the map. A place that light could not reach and come
 * back from in the time the step took to answer is wrong, and left out. */
export function placeRoute(route: Route, places: ReadonlyMap<string, Place>, airports: WorldMap["airports"]): Placed {
  const spots: Spot[] = [];
  const missing: string[] = [];
  const target = route.reached ? route.hops.at(-1) : undefined;
  const airport = route.site === null || target === undefined ? undefined : airports[route.site];
  const site = airport === undefined ? null : { latitude: airport[1], longitude: airport[2] };
  /** Whether both answered too fast to be this far from each other. */
  const tooFar = (a: Point, b: Point, ms: number, slack: number): boolean => distanceKm(a, b) - slack > ms * KM_PER_MS;
  const radius = (p: Place): number => (p.city === null ? COUNTRY_KM : CITY_KM);

  // Not checked against the steps' times, nor they against it: a provider
  // may register an address in a city far from its customer (satellite and
  // mobile ones do).
  const own = route.publicIp === null ? undefined : places.get(route.publicIp);
  if (own !== undefined) {
    spots.push({ kind: "address", title: "Your public address", place: nameOf(own), latitude: own.latitude, longitude: own.longitude, steps: null, ms: null, radiusKm: 0 });
  }

  const without = { silent: [] as number[], unlisted: [] as number[], private: [] as number[], wrong: [] as number[] };
  for (const h of route.hops) {
    if (h === target) {
      continue;
    }
    if (h.ip === null) {
      without.silent.push(h.step);
      continue;
    }
    if (hopTitle(h.ip) !== "Internet router") {
      without.private.push(h.step);
      continue;
    }
    const p = places.get(h.ip);
    if (p === undefined) {
      without.unlisted.push(h.step);
      continue;
    }
    const ms = h.ms ?? Infinity;
    if (site !== null && tooFar(p, site, ms + (target?.ms ?? Infinity), radius(p) + SITE_KM)) {
      without.wrong.push(h.step);
      continue;
    }
    const last = spots.at(-1);
    if (last?.kind === "step" && last.steps !== null && distanceKm(last, p) < SAME_KM) {
      last.steps = [last.steps[0], h.step];
      last.title = stepsLabel(last.steps);
      last.ms = Math.min(last.ms ?? Infinity, ms);
      continue;
    }
    spots.push({ kind: "step", title: stepsLabel([h.step, h.step]), place: nameOf(p), latitude: p.latitude, longitude: p.longitude, steps: [h.step, h.step], ms: h.ms, radiusKm: radius(p) });
  }
  if (target !== undefined) {
    if (airport !== undefined && site !== null) {
      spots.push({ kind: "site", title: "Cloudflare", place: `${airport[0]} (${route.site})`, ...site, steps: [target.step, target.step], ms: target.ms, radiusKm: SITE_KM });
    } else {
      missing.push("Cloudflare did not say which of its sites answered.");
    }
  }
  if (without.private.length > 0) {
    missing.push(`${range(without.private)}: private addresses, which have no place on a map.`);
  }
  if (without.silent.length > 0) {
    missing.push(`${range(without.silent)}: no answer.`);
  }
  if (without.unlisted.length > 0) {
    missing.push(`${range(without.unlisted)}: not in the location data.`);
  }
  if (without.wrong.length > 0) {
    missing.push(`${range(without.wrong)}: answered too fast to be where the location data says.`);
  }
  return { spots, missing };
}

// ------------------------------------------------------------- geometry

export type XY = [number, number];

/** Web Mercator, as the background. */
export function project(p: Point): XY {
  const lat = (Math.max(-MAX_LATITUDE, Math.min(MAX_LATITUDE, p.latitude)) * Math.PI) / 180;
  return [((p.longitude + 180) / 360) * SIZE, (0.5 - Math.log(Math.tan(Math.PI / 4 + lat / 2)) / (2 * Math.PI)) * SIZE];
}

/** The spots in map units, each on the side of the last one that is nearer:
 * a route over the Pacific leaves the map's edge instead of crossing it. */
export function unroll(points: Point[]): XY[] {
  const out: XY[] = [];
  for (const p of points) {
    const [x, y] = project(p);
    const last = out.at(-1)?.[0] ?? x;
    out.push([x + Math.round((last - x) / SIZE) * SIZE, y]);
  }
  return out;
}

/** Kilometres in map units at a latitude: Mercator stretches away from the
 * equator. */
export function units(km: number, latitude: number): number {
  return ((km / EARTH_KM) * SIZE) / Math.cos((Math.min(MAX_LATITUDE, Math.abs(latitude)) * Math.PI) / 180);
}

/** What the map shows: its centre in map units, and pixels per unit. */
export interface View {
  x: number;
  y: number;
  scale: number;
}

export interface Box {
  width: number;
  height: number;
}

/** Some 300 km across in Europe: a city and what is around it. Nearer, the
 * places would look more exact than they are, and the coasts have no more
 * detail. */
const MAX_SCALE = 4;

export function clampView(v: View, box: Box): View {
  const least = Math.max(box.width, box.height) / SIZE;
  const scale = Math.min(MAX_SCALE, Math.max(least, v.scale));
  const halfHeight = box.height / 2 / scale;
  return {
    // One world further on either side, for a route over the edge.
    x: Math.min(SIZE * 1.5, Math.max(-SIZE / 2, v.x)),
    y: Math.min(SIZE - halfHeight, Math.max(halfHeight, v.y)),
    scale,
  };
}

/** Zooms by `factor`, keeping what is under a pixel of the box there. */
export function zoomAt(v: View, box: Box, factor: number, [px, py]: XY): View {
  const scale = clampView({ ...v, scale: v.scale * factor }, box).scale;
  const [dx, dy] = [px - box.width / 2, py - box.height / 2];
  return clampView({ x: v.x + dx / v.scale - dx / scale, y: v.y + dy / v.scale - dy / scale, scale }, box);
}

/** Shows every spot with the circle around it; the world without any. */
export function fitView(spots: Spot[], box: Box): View {
  const at = unroll(spots);
  if (at.length === 0) {
    return clampView({ x: SIZE / 2, y: SIZE * 0.4, scale: 0 }, box);
  }
  const reach = spots.map((s) => units(s.radiusKm, s.latitude));
  const edge = (axis: 0 | 1, side: 1 | -1): number => side * Math.max(...at.map((p, i) => side * p[axis] + (reach[i] ?? 0)));
  const [left, right, top, bottom] = [edge(0, -1), edge(0, 1), edge(1, -1), edge(1, 1)];
  const scale = Math.min((box.width - 80) / (right - left), (box.height - 80) / (bottom - top));
  return clampView({ x: (left + right) / 2, y: (top + bottom) / 2, scale: Math.max(scale, 0) }, box);
}

export function toPixels(v: View, box: Box, [x, y]: XY): XY {
  return [(x - v.x) * v.scale + box.width / 2, (y - v.y) * v.scale + box.height / 2];
}

/** The copies of the world in view: 0, and its neighbours at the edges. */
export function copies(v: View, box: Box): number[] {
  const half = box.width / 2 / v.scale;
  const [from, to] = [Math.floor((v.x - half) / SIZE), Math.floor((v.x + half) / SIZE)];
  return Array.from({ length: to - from + 1 }, (_, i) => from + i);
}

interface Label {
  text: string;
  at: XY;
}

const LABEL_HEIGHT = 14;
/** About as wide as the label's font draws a letter. */
const LETTER = 6.2;

/** Left, top, right, bottom. */
export type Rectangle = [number, number, number, number];

const overlap = (a: Rectangle, b: Rectangle): boolean => a[2] >= b[0] && a[0] <= b[2] && a[3] >= b[1] && a[1] <= b[3];

export interface SpotLabel {
  /** Where its two lines start, or end. */
  x: number;
  y: number;
  anchor: "start" | "end";
  box: Rectangle;
}

/** Where each spot's two lines go: right of it, else left, below or above,
 * wherever no other label or spot is; `null` when there is no room (zooming
 * in makes some). The ends of the route choose first. */
export function spotLabels(spots: Spot[], at: XY[], box: Box, taken: Rectangle[] = []): (SpotLabel | null)[] {
  const dots = at.map(([x, y]): Rectangle => [x - 7, y - 7, x + 7, y + 7]);
  const used = [...taken];
  const out: (SpotLabel | null)[] = spots.map(() => null);
  const last = spots.length - 1;
  const order = spots.map((_, i) => i).sort((a, b) => Number(b === 0 || b === last) - Number(a === 0 || a === last) || a - b);
  for (const i of order) {
    const [s, p] = [spots[i], at[i]];
    if (s === undefined || p === undefined) {
      continue;
    }
    const width = Math.max(s.title.length + 1, s.place.length) * LETTER;
    for (const [side, down] of [[1, 0], [-1, 0], [1, 26], [1, -26], [-1, 26], [-1, -26]] as const) {
      const [x, y] = [p[0] + side * 11, p[1] + down];
      const b: Rectangle = [side === 1 ? x : x - width, y - LABEL_HEIGHT, side === 1 ? x + width : x, y + LABEL_HEIGHT];
      const inside = b[0] >= 0 && b[2] <= box.width && b[1] >= 0 && b[3] <= box.height;
      if (inside && used.every((u) => !overlap(b, u)) && dots.every((d, j) => j === i || !overlap(b, d))) {
        used.push(b);
        out[i] = { x, y, anchor: side === 1 ? "start" : "end", box: b };
        break;
      }
    }
  }
  return out;
}

/** The cities named at this zoom: the largest ones, none over another or
 * over what is `taken`. */
export function cityLabels(cities: WorldMap["cities"], v: View, box: Box, taken: Rectangle[] = []): Label[] {
  const rank = v.scale < 0.08 ? 0 : v.scale < 0.2 ? 2 : v.scale < 0.5 ? 4 : v.scale < 1.25 ? 6 : 8;
  const used = [...taken];
  const out: Label[] = [];
  for (const copy of copies(v, box)) {
    for (const [text, latitude, longitude, r] of cities) {
      if (r > rank) {
        break;
      }
      const [x, y] = project({ latitude, longitude });
      const at = toPixels(v, box, [x + copy * SIZE, y]);
      if (at[0] < 0 || at[0] > box.width || at[1] < 0 || at[1] > box.height) {
        continue;
      }
      const b: Rectangle = [at[0] - 6, at[1] - LABEL_HEIGHT * 0.6, at[0] + 12 + text.length * LETTER, at[1] + LABEL_HEIGHT * 0.6];
      if (used.every((u) => !overlap(b, u))) {
        used.push(b);
        out.push({ text, at });
      }
    }
  }
  return out;
}
