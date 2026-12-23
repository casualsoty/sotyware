// Typed access to the Network page's commands (ADR-076;
// src-tauri/src/network/) and the page's pure rules: speeds from counters,
// periods of the history, programs behind connections. Responses are
// checked, so a Rust/TypeScript mismatch fails loudly.
import { Channel } from "@tauri-apps/api/core";
import { call } from "./cloud";
import { formatDate, formatTime, LOCALE } from "./format";

export const NETWORK_STATUS = "network_status";
export const NETWORK_TRAFFIC = "network_traffic";
export const NETWORK_CONNECTIONS = "network_connections";
export const NETWORK_HISTORY = "network_history";
export const CLEAR_NETWORK_HISTORY = "clear_network_history";
export const FIND_PUBLIC_ADDRESSES = "find_public_addresses";
export const TRACE_NETWORK_ROUTE = "trace_network_route";
export const LOCATION_DATA_STATUS = "location_data_status";
export const DOWNLOAD_LOCATION_DATA = "download_location_data";
export const CANCEL_LOCATION_DOWNLOAD = "cancel_location_download";
export const DELETE_LOCATION_DATA = "delete_location_data";
export const LOCATE_ADDRESSES = "locate_addresses";
export const OPEN_LOCATION_SOURCE = "open_location_source";
export const RUN_SPEED_TEST = "run_speed_test";
export const CANCEL_SPEED_TEST = "cancel_speed_test";

/** `Address` in src-tauri/src/network/model.rs. */
export interface Address {
  ip: string;
  prefix: number;
}

/** `Interface` in model.rs. */
export interface NetworkInterface {
  id: string;
  name: string;
  description: string | null;
  kind: string;
  up: boolean;
  isDefault: boolean;
  physical: boolean;
  /** Its traffic counts towards the computer's total. */
  counted: boolean;
  mac: string | null;
  ipv4: Address[];
  ipv6: Address[];
  gateways: string[];
  gatewayMac: string | null;
  dns: string[];
  mtu: number | null;
  /** Bits per second. */
  receiveSpeed: number | null;
  transmitSpeed: number | null;
  dhcp: boolean | null;
}

export interface NetworkStatus {
  enabled: boolean;
  hostName: string | null;
  interfaces: NetworkInterface[];
}

/** One interface's counters since the system started them. */
export interface Reading {
  id: string;
  rxBytes: number;
  txBytes: number;
  rxPackets: number | null;
  txPackets: number | null;
  rxErrors: number | null;
  txErrors: number | null;
  rxDropped: number | null;
  txDropped: number | null;
}

export interface TrafficReading {
  atMs: number;
  wrapsAt32Bits: boolean;
  interfaces: Reading[];
}

export interface Connection {
  protocol: "tcp" | "udp";
  localIp: string;
  localPort: number;
  remoteIp: string | null;
  remotePort: number | null;
  state: string;
  program: string | null;
  pid: number | null;
}

export interface Connections {
  unavailable: string | null;
  total: number;
  connections: Connection[];
}

export interface Hour {
  startMs: number;
  rx: number;
  tx: number;
}

export interface Share {
  name: string;
  rx: number;
  tx: number;
}

export interface SpeedTest {
  atMs: number;
  /** Bits per second. */
  download: number;
  upload: number;
  latencyMs: number;
  jitterMs: number;
  /** Data the test itself used. */
  bytes: number;
  server: string | null;
  interface: string | null;
}

export interface History {
  hours: Hour[];
  interfaces: Share[];
  speedTests: SpeedTest[];
  storageError: string | null;
}

export interface PublicAddress {
  ip: string;
  country: string | null;
  server: string | null;
}

export interface PublicAddresses {
  ipv4: PublicAddress | null;
  ipv6: PublicAddress | null;
}

/** One step of the route (`Hop` in route.rs); `null`: it does not answer. */
export interface Hop {
  step: number;
  ip: string | null;
  ms: number | null;
}

/** The route to the internet (ADR-077). */
export interface Route {
  target: string;
  /** The last hop is the target. */
  reached: boolean;
  hops: Hop[];
  /** The address this computer is seen under, once the target was reached. */
  publicIp: string | null;
  /** The target's site, an airport's code. */
  site: string | null;
}

/** Roughly where an address is (`Place` in location.rs, ADR-078). */
export interface Place {
  latitude: number;
  longitude: number;
  city: string | null;
  /** Two letters. */
  country: string | null;
}

/** The location data on this computer. */
export interface LocationStatus {
  installed: { month: string; bytes: number; outdated: boolean } | null;
  downloading: { received: number; total: number | null } | null;
}

export type SpeedProgress = { phase: "latency" } | { phase: "download" | "upload"; speed: number; done: number };

// ------------------------------------------------------------- parsing

type Fields = Record<string, unknown>;

function invalid(what: string, value: unknown): Error {
  return new Error(`invalid ${what}: ${JSON.stringify(value)}`);
}

/** Reads the checked fields of one object. */
class Reader {
  readonly #v: Fields;
  constructor(
    private readonly what: string,
    value: unknown,
  ) {
    if (typeof value !== "object" || value === null) {
      throw invalid(what, value);
    }
    this.#v = value as Fields;
  }
  fail(): never {
    throw invalid(this.what, this.#v);
  }
  str(key: string): string {
    const v = this.#v[key];
    return typeof v === "string" ? v : this.fail();
  }
  num(key: string): number {
    const v = this.#v[key];
    return typeof v === "number" && Number.isFinite(v) ? v : this.fail();
  }
  bool(key: string): boolean {
    const v = this.#v[key];
    return typeof v === "boolean" ? v : this.fail();
  }
  strOrNull(key: string): string | null {
    return this.#v[key] === null ? null : this.str(key);
  }
  numOrNull(key: string): number | null {
    return this.#v[key] === null ? null : this.num(key);
  }
  list<T>(key: string, parse: (v: unknown) => T): T[] {
    const v = this.#v[key];
    return Array.isArray(v) ? v.map(parse) : this.fail();
  }
  orNull<T>(key: string, parse: (v: unknown) => T): T | null {
    return this.#v[key] === null ? null : parse(this.#v[key]);
  }
}

function parseText(v: unknown): string {
  if (typeof v !== "string") {
    throw invalid("network text", v);
  }
  return v;
}

function parseAddress(v: unknown): Address {
  const r = new Reader("network address", v);
  return { ip: r.str("ip"), prefix: r.num("prefix") };
}

export function parseInterface(v: unknown): NetworkInterface {
  const r = new Reader("network interface", v);
  return {
    id: r.str("id"),
    name: r.str("name"),
    description: r.strOrNull("description"),
    kind: r.str("kind"),
    up: r.bool("up"),
    isDefault: r.bool("isDefault"),
    physical: r.bool("physical"),
    counted: r.bool("counted"),
    mac: r.strOrNull("mac"),
    ipv4: r.list("ipv4", parseAddress),
    ipv6: r.list("ipv6", parseAddress),
    gateways: r.list("gateways", parseText),
    gatewayMac: r.strOrNull("gatewayMac"),
    dns: r.list("dns", parseText),
    mtu: r.numOrNull("mtu"),
    receiveSpeed: r.numOrNull("receiveSpeed"),
    transmitSpeed: r.numOrNull("transmitSpeed"),
    dhcp: r.orNull("dhcp", () => r.bool("dhcp")),
  };
}

export function parseStatus(v: unknown): NetworkStatus {
  const r = new Reader("network status", v);
  return { enabled: r.bool("enabled"), hostName: r.strOrNull("hostName"), interfaces: r.list("interfaces", parseInterface) };
}

export function parseTraffic(v: unknown): TrafficReading {
  const r = new Reader("network traffic", v);
  return {
    atMs: r.num("atMs"),
    wrapsAt32Bits: r.bool("wrapsAt32Bits"),
    interfaces: r.list("interfaces", (x) => {
      const i = new Reader("network counters", x);
      return {
        id: i.str("id"),
        rxBytes: i.num("rxBytes"),
        txBytes: i.num("txBytes"),
        rxPackets: i.numOrNull("rxPackets"),
        txPackets: i.numOrNull("txPackets"),
        rxErrors: i.numOrNull("rxErrors"),
        txErrors: i.numOrNull("txErrors"),
        rxDropped: i.numOrNull("rxDropped"),
        txDropped: i.numOrNull("txDropped"),
      };
    }),
  };
}

export function parseConnections(v: unknown): Connections {
  const r = new Reader("network connections", v);
  return {
    unavailable: r.strOrNull("unavailable"),
    total: r.num("total"),
    connections: r.list("connections", (x) => {
      const c = new Reader("network connection", x);
      const protocol = c.str("protocol");
      if (protocol !== "tcp" && protocol !== "udp") {
        return c.fail();
      }
      return {
        protocol,
        localIp: c.str("localIp"),
        localPort: c.num("localPort"),
        remoteIp: c.strOrNull("remoteIp"),
        remotePort: c.numOrNull("remotePort"),
        state: c.str("state"),
        program: c.strOrNull("program"),
        pid: c.numOrNull("pid"),
      };
    }),
  };
}

export function parseSpeedTest(v: unknown): SpeedTest {
  const r = new Reader("speed test", v);
  return {
    atMs: r.num("atMs"),
    download: r.num("download"),
    upload: r.num("upload"),
    latencyMs: r.num("latencyMs"),
    jitterMs: r.num("jitterMs"),
    bytes: r.num("bytes"),
    server: r.strOrNull("server"),
    interface: r.strOrNull("interface"),
  };
}

export function parseHistory(v: unknown): History {
  const r = new Reader("network history", v);
  return {
    hours: r.list("hours", (x) => {
      const h = new Reader("network hour", x);
      return { startMs: h.num("startMs"), rx: h.num("rx"), tx: h.num("tx") };
    }),
    interfaces: r.list("interfaces", (x) => {
      const s = new Reader("network share", x);
      return { name: s.str("name"), rx: s.num("rx"), tx: s.num("tx") };
    }),
    speedTests: r.list("speedTests", parseSpeedTest),
    storageError: r.strOrNull("storageError"),
  };
}

export function parsePublicAddresses(v: unknown): PublicAddresses {
  const r = new Reader("public addresses", v);
  const one = (x: unknown): PublicAddress => {
    const a = new Reader("public address", x);
    return { ip: a.str("ip"), country: a.strOrNull("country"), server: a.strOrNull("server") };
  };
  return { ipv4: r.orNull("ipv4", one), ipv6: r.orNull("ipv6", one) };
}

export function parseRoute(v: unknown): Route {
  const r = new Reader("network route", v);
  return {
    target: r.str("target"),
    reached: r.bool("reached"),
    hops: r.list("hops", (x) => {
      const h = new Reader("network step", x);
      return { step: h.num("step"), ip: h.strOrNull("ip"), ms: h.numOrNull("ms") };
    }),
    publicIp: r.strOrNull("publicIp"),
    site: r.strOrNull("site"),
  };
}

export function parseLocationStatus(v: unknown): LocationStatus {
  const r = new Reader("location data", v);
  return {
    installed: r.orNull("installed", (x) => {
      const i = new Reader("location data", x);
      return { month: i.str("month"), bytes: i.num("bytes"), outdated: i.bool("outdated") };
    }),
    downloading: r.orNull("downloading", (x) => {
      const d = new Reader("location download", x);
      return { received: d.num("received"), total: d.numOrNull("total") };
    }),
  };
}

function parsePlace(v: unknown): Place | null {
  if (v === null) {
    return null;
  }
  const r = new Reader("place", v);
  return { latitude: r.num("latitude"), longitude: r.num("longitude"), city: r.strOrNull("city"), country: r.strOrNull("country") };
}

export function parseProgress(v: unknown): SpeedProgress {
  const r = new Reader("speed test progress", v);
  const phase = r.str("phase");
  if (phase === "latency") {
    return { phase };
  }
  if (phase === "download" || phase === "upload") {
    return { phase, speed: r.num("speed"), done: r.num("done") };
  }
  return r.fail();
}

// ------------------------------------------------------------- commands

export async function readNetwork(): Promise<NetworkStatus> {
  return parseStatus(await call(NETWORK_STATUS));
}

export async function readTraffic(): Promise<TrafficReading> {
  return parseTraffic(await call(NETWORK_TRAFFIC));
}

export async function readConnections(): Promise<Connections> {
  return parseConnections(await call(NETWORK_CONNECTIONS));
}

export async function readHistory(fromMs: number): Promise<History> {
  return parseHistory(await call(NETWORK_HISTORY, { fromMs }));
}

/** Deletes the traffic history and the speed tests kept here. */
export async function clearHistory(): Promise<void> {
  await call(CLEAR_NETWORK_HISTORY);
}

/** Asks Cloudflare; only on the user's click. */
export async function findPublicAddresses(): Promise<PublicAddresses> {
  return parsePublicAddresses(await call(FIND_PUBLIC_ADDRESSES));
}

/** Pings the steps on the way to Cloudflare; only on the user's click. */
export async function traceRoute(): Promise<Route> {
  return parseRoute(await call(TRACE_NETWORK_ROUTE));
}

export async function readLocationStatus(): Promise<LocationStatus> {
  return parseLocationStatus(await call(LOCATION_DATA_STATUS));
}

/** Downloads DB-IP's data; only on the user's click. Ends with the
 * download; `readLocationStatus` tells its progress. */
export async function downloadLocationData(): Promise<void> {
  await call(DOWNLOAD_LOCATION_DATA);
}

export async function cancelLocationDownload(): Promise<void> {
  await call(CANCEL_LOCATION_DOWNLOAD);
}

export async function deleteLocationData(): Promise<void> {
  await call(DELETE_LOCATION_DATA);
}

/** Looks addresses up in the data on this computer, in their order. */
export async function locateAddresses(addresses: string[]): Promise<(Place | null)[]> {
  const places = await call(LOCATE_ADDRESSES, { addresses });
  if (!Array.isArray(places) || places.length !== addresses.length) {
    throw invalid("places", places);
  }
  return places.map(parsePlace);
}

/** Opens db-ip.com in the browser, which the data's licence asks for. */
export async function openLocationSource(): Promise<void> {
  await call(OPEN_LOCATION_SOURCE);
}

/** Runs a speed test against Cloudflare; only on the user's click. */
export async function runSpeedTest(onprogress: (p: SpeedProgress) => void): Promise<SpeedTest> {
  const onEvent = new Channel<unknown>();
  onEvent.onmessage = (m): void => onprogress(parseProgress(m));
  return parseSpeedTest(await call(RUN_SPEED_TEST, { onEvent }));
}

export async function cancelSpeedTest(): Promise<void> {
  await call(CANCEL_SPEED_TEST);
}

// ------------------------------------------------------------- live speed

/** Bytes per second received and sent. */
export interface Rate {
  rx: number;
  tx: number;
}

/** Every interface's speed at one time. */
export interface Sample {
  atMs: number;
  rates: Record<string, Rate>;
}

/** What passed between two readings (`counter_delta` in model.rs). */
export function counterDelta(before: number, now: number, wraps: boolean): number {
  if (now >= before) {
    return now - before;
  }
  return wraps && before < 2 ** 32 ? now + 2 ** 32 - before : now;
}

/** The speeds between two readings; `null` when no time passed (or the
 * clock was set back). An interface needs both readings. */
export function sampleBetween(before: TrafficReading, now: TrafficReading): Sample | null {
  const seconds = (now.atMs - before.atMs) / 1000;
  if (seconds <= 0) {
    return null;
  }
  const rates: Record<string, Rate> = {};
  for (const i of now.interfaces) {
    const b = before.interfaces.find((x) => x.id === i.id);
    if (b !== undefined) {
      rates[i.id] = {
        rx: counterDelta(b.rxBytes, i.rxBytes, now.wrapsAt32Bits) / seconds,
        tx: counterDelta(b.txBytes, i.txBytes, now.wrapsAt32Bits) / seconds,
      };
    }
  }
  return { atMs: now.atMs, rates };
}

/** The speed of several interfaces together. */
export function rateOf(sample: Sample, ids: string[]): Rate {
  const sum = { rx: 0, tx: 0 };
  for (const id of ids) {
    sum.rx += sample.rates[id]?.rx ?? 0;
    sum.tx += sample.rates[id]?.tx ?? 0;
  }
  return sum;
}

// ------------------------------------------------------------- formatting

/** A speed in bits per second ("94.2 Mbit/s"), as providers name them. */
export function formatBits(bitsPerSecond: number): string {
  const units = ["bit/s", "kbit/s", "Mbit/s", "Gbit/s", "Tbit/s"];
  let value = bitsPerSecond;
  let unit = 0;
  while (value >= 999.5 && unit < units.length - 1) {
    value /= 1000;
    unit++;
  }
  const digits = unit === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toLocaleString(LOCALE, { maximumFractionDigits: digits, minimumFractionDigits: digits })} ${units[unit]}`;
}

/** A response time ("4.2 ms", "38 ms"). */
export function formatMs(ms: number): string {
  return `${ms.toFixed(ms < 10 ? 1 : 0)} ms`;
}

/** The end of a chart's axis: the next 1, 2 or 5 times a power of ten. */
export function niceMax(value: number): number {
  if (value <= 0) {
    return 1;
  }
  const power = 10 ** Math.floor(Math.log10(value));
  // The tolerance keeps 5e8 / 1e8 from becoming 5.000000001.
  const step = [1, 2, 5, 10].find((s) => value <= s * power * (1 + 1e-9)) ?? 10;
  return step * power;
}

const STATES: Record<string, string> = {
  established: "Established",
  listening: "Listening",
  open: "Open",
  connected: "Connected",
};

/** A connection's state in words; the rarer TCP ones keep their names. */
export function stateLabel(state: string): string {
  return STATES[state] ?? state.toUpperCase().replaceAll("-", "_");
}

/** `ip:port`, an IPv6 address in brackets. */
export function endpoint(ip: string, port: number): string {
  return ip.includes(":") ? `[${ip}]:${port}` : `${ip}:${port}`;
}

/** An IPv4 network's mask ("255.255.255.0" for 24). */
export function netmask(prefix: number): string {
  return [0, 1, 2, 3].map((i) => 256 - 2 ** (8 - Math.min(8, Math.max(0, prefix - 8 * i)))).join(".");
}

/** What an IPv6 address is for, by its first bits. */
export function ipv6Scope(ip: string): string {
  const first = Number.parseInt(ip.split(":")[0] || "0", 16);
  if ((first & 0xffc0) === 0xfe80) {
    return "link-local";
  }
  if ((first & 0xfe00) === 0xfc00) {
    return "private";
  }
  return ip === "::1" ? "loopback" : "global";
}

// ------------------------------------------------------------- history

export const RANGES = [
  { id: "day", label: "24 hours" },
  { id: "week", label: "7 days" },
  { id: "month", label: "30 days" },
  { id: "year", label: "12 months" },
] as const;
export type RangeId = (typeof RANGES)[number]["id"];

/** One bar of the history. */
export interface Bucket {
  startMs: number;
  /** Under the bar. */
  label: string;
  /** In the tooltip and the table. */
  title: string;
  rx: number;
  tx: number;
}

/** The empty bars of a period that ends now, in local time: hours, days or
 * months. */
export function bucketsFor(range: RangeId, now: Date): Bucket[] {
  const count = { day: 24, week: 7, month: 30, year: 12 }[range];
  const [y, m, d, h] = [now.getFullYear(), now.getMonth(), now.getDate(), now.getHours()];
  return Array.from({ length: count }, (_, i) => {
    const back = count - 1 - i;
    if (range === "day") {
      // Whole hours back, not local hours: right on the day clocks change.
      const start = new Date(new Date(y, m, d, h).getTime() - back * 3_600_000);
      return {
        startMs: start.getTime(),
        label: formatTime(start, { hour: "numeric" }),
        title: formatDate(start, { weekday: "short" }) + ", " + formatTime(start, { hour: "numeric", minute: "2-digit" }),
        rx: 0,
        tx: 0,
      };
    }
    const start = range === "year" ? new Date(y, m - back, 1) : new Date(y, m, d - back);
    const label: Intl.DateTimeFormatOptions =
      range === "year" ? { month: "short" } : range === "week" ? { weekday: "short" } : { month: "short", day: "numeric" };
    const title: Intl.DateTimeFormatOptions =
      range === "year" ? { month: "long", year: "numeric" } : { weekday: "short", month: "short", day: "numeric" };
    return { startMs: start.getTime(), label: formatDate(start, label), title: formatDate(start, title), rx: 0, tx: 0 };
  });
}

/** Puts hours into the bars they belong to; earlier ones are left out. */
export function fillBuckets(buckets: Bucket[], hours: Hour[]): Bucket[] {
  const out = buckets.map((b) => ({ ...b }));
  for (const h of hours) {
    const b = out.filter((x) => x.startMs <= h.startMs).at(-1);
    if (b !== undefined) {
      b.rx += h.rx;
      b.tx += h.tx;
    }
  }
  return out;
}

/** What passed since midnight, local time. */
export function today(hours: Hour[], now: Date): Rate {
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const sum = { rx: 0, tx: 0 };
  for (const h of hours.filter((x) => x.startMs >= midnight)) {
    sum.rx += h.rx;
    sum.tx += h.tx;
  }
  return sum;
}

// ------------------------------------------------------------- connections

export interface ProgramGroup {
  /** `null`: the system does not tell whose these are. */
  program: string | null;
  connections: Connection[];
  /** Connections with another end. */
  active: number;
  /** Different addresses at the other end. */
  remotes: number;
}

/** Connections by program, those with the most active ones first. */
export function byProgram(connections: Connection[]): ProgramGroup[] {
  const groups = new Map<string | null, Connection[]>();
  for (const c of connections) {
    const g = groups.get(c.program);
    if (g === undefined) {
      groups.set(c.program, [c]);
    } else {
      g.push(c);
    }
  }
  return [...groups]
    .map(([program, list]) => ({
      program,
      connections: list,
      active: list.filter((c) => c.remoteIp !== null).length,
      remotes: new Set(list.flatMap((c) => (c.remoteIp === null ? [] : [c.remoteIp]))).size,
    }))
    .sort(
      (a, b) =>
        Number(a.program === null) - Number(b.program === null) ||
        b.active - a.active ||
        b.connections.length - a.connections.length ||
        (a.program ?? "").localeCompare(b.program ?? "", LOCALE),
    );
}

/** Whether a connection has every word of the search in it. */
export function matches(c: Connection, search: string): boolean {
  const text = [
    c.program ?? "unknown",
    c.pid ?? "",
    c.protocol,
    stateLabel(c.state),
    endpoint(c.localIp, c.localPort),
    c.remoteIp === null ? "" : endpoint(c.remoteIp, c.remotePort ?? 0),
  ]
    .join(" ")
    .toLowerCase();
  return search
    .toLowerCase()
    .split(/\s+/)
    .every((w) => text.includes(w));
}
