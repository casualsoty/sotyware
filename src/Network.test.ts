// Headless tests of the Network page and its typed wrapper (ADR-076). The
// Rust side is Tauri's IPC mock, playing src-tauri/src/network/ with a
// Wi-Fi card, a VPN over it and a loopback.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, tick, unmount } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Network from "./Network.svelte";
import {
  bucketsFor,
  byProgram,
  CANCEL_SPEED_TEST,
  CLEAR_NETWORK_HISTORY,
  counterDelta,
  endpoint,
  fillBuckets,
  FIND_PUBLIC_ADDRESSES,
  formatBits,
  ipv6Scope,
  matches,
  netmask,
  NETWORK_CONNECTIONS,
  NETWORK_HISTORY,
  NETWORK_STATUS,
  NETWORK_TRAFFIC,
  niceMax,
  parseHistory,
  parseProgress,
  parseRoute,
  parseTraffic,
  RUN_SPEED_TEST,
  sampleBetween,
  stateLabel,
  today,
  TRACE_NETWORK_ROUTE,
  CANCEL_LOCATION_DOWNLOAD,
  DELETE_LOCATION_DATA,
  DOWNLOAD_LOCATION_DATA,
  LOCATE_ADDRESSES,
  LOCATION_DATA_STATUS,
  type Connection,
  type NetworkInterface,
  type SpeedTest,
  type LocationStatus,
  type Place,
  type Route,
  type TrafficReading,
} from "./network";
import { addressesOf, cityLabels, clampView, copies, distanceKm, fitView, placeRoute, project, SIZE, spotLabels, toPixels, unroll, zoomAt, type WorldMap } from "./worldMap";
import { hopTitle, networkMap } from "./networkMap";

function card(overrides: Partial<NetworkInterface> = {}): NetworkInterface {
  return {
    id: "wlan0",
    name: "Wi-Fi",
    description: null,
    kind: "Wi-Fi",
    up: true,
    isDefault: true,
    physical: true,
    counted: true,
    mac: "02:00:00:00:00:01",
    ipv4: [{ ip: "192.168.1.20", prefix: 24 }],
    ipv6: [{ ip: "fe80::1", prefix: 64 }],
    gateways: ["192.168.1.1"],
    gatewayMac: null,
    dns: ["9.9.9.9"],
    mtu: 1500,
    receiveSpeed: 866_000_000,
    transmitSpeed: 866_000_000,
    dhcp: true,
    ...overrides,
  };
}

function connection(overrides: Partial<Connection> = {}): Connection {
  return {
    protocol: "tcp",
    localIp: "192.168.1.20",
    localPort: 50000,
    remoteIp: "203.0.113.5",
    remotePort: 443,
    state: "established",
    program: "firefox",
    pid: 10,
    ...overrides,
  };
}

const counters = { rxPackets: 5, txPackets: 6, rxErrors: 0, txErrors: 0, rxDropped: null, txDropped: null };

const speedTest: SpeedTest = {
  atMs: 1_700_000_000_000,
  download: 94_200_000,
  upload: 20_000_000,
  latencyMs: 12.4,
  jitterMs: 1.2,
  bytes: 150_000_000,
  server: "CDG",
  interface: "Wi-Fi",
};

const route: Route = {
  target: "1.1.1.1",
  reached: true,
  publicIp: "198.51.100.9",
  site: "LHR",
  hops: [
    { step: 1, ip: "192.168.1.1", ms: 1.24 },
    { step: 2, ip: "100.64.0.1", ms: 22.8 },
    { step: 3, ip: null, ms: null },
    { step: 4, ip: null, ms: null },
    { step: 5, ip: "203.0.113.1", ms: 27 },
    { step: 6, ip: "1.1.1.1", ms: 24 },
  ],
};

const paris: Place = { latitude: 48.86, longitude: 2.35, city: "Paris", country: "FR" };
const london: Place = { latitude: 51.52, longitude: -0.08, city: "London", country: "GB" };

let locations: LocationStatus;
let enabled: boolean;
let calls: { cmd: string; payload: unknown }[];
let answers: Record<string, () => unknown>;
let atMs: number;
let received: number;
let page: ReturnType<typeof mount> | undefined;
let opened: number;

const interfaces = (): NetworkInterface[] => [
  card(),
  card({ id: "tun0", name: "vpn", kind: "Tunnel", isDefault: false, physical: false, counted: false, ipv4: [{ ip: "10.8.0.2", prefix: 24 }] }),
  card({ id: "lo", name: "lo", kind: "Loopback", isDefault: false, physical: false, counted: false }),
];

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  enabled = true;
  locations = { installed: { month: "2026-12", bytes: 125_000_000, outdated: false }, downloading: null };
  calls = [];
  atMs = 1_000_000;
  received = 5_000_000;
  opened = 0;
  answers = {
    [NETWORK_STATUS]: () => ({ enabled, hostName: enabled ? "desk" : null, interfaces: enabled ? interfaces() : [] }),
    // Each reading is a second later; the card received 1.25 MB in it.
    [NETWORK_TRAFFIC]: () => {
      atMs += 1000;
      received += 1_250_000;
      return {
        atMs,
        wrapsAt32Bits: false,
        interfaces: ["wlan0", "tun0"].map((id) => ({ id, rxBytes: received, txBytes: 7000, ...counters })),
      };
    },
    [NETWORK_CONNECTIONS]: () => ({
      unavailable: null,
      total: 3,
      connections: [
        connection(),
        connection({ remoteIp: "203.0.113.6" }),
        connection({ program: "sshd", localPort: 22, remoteIp: null, remotePort: null, state: "listening" }),
      ],
    }),
    [NETWORK_HISTORY]: () => ({
      hours: [{ startMs: Math.floor(Date.now() / 3_600_000) * 3_600_000, rx: 3_000_000_000, tx: 1_000_000_000 }],
      interfaces: [{ name: "Wi-Fi", rx: 3_000_000_000, tx: 1_000_000_000 }],
      speedTests: [],
      storageError: null,
    }),
    [FIND_PUBLIC_ADDRESSES]: () => ({ ipv4: { ip: "198.51.100.9", country: "FR", server: "CDG" }, ipv6: null }),
    [RUN_SPEED_TEST]: () => speedTest,
    [TRACE_NETWORK_ROUTE]: () => route,
    [LOCATION_DATA_STATUS]: () => locations,
    [LOCATE_ADDRESSES]: () => [paris, london],
  };
  mockIPC((cmd, payload) => {
    calls.push({ cmd, payload });
    return answers[cmd]?.() ?? null;
  });
});

afterEach(async () => {
  if (page !== undefined) {
    await unmount(page);
  }
  page = undefined;
  document.body.innerHTML = "";
  clearMocks();
  vi.useRealTimers();
});

async function settle(ms = 0): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  for (let i = 0; i < 8; i++) {
    await tick();
    await vi.advanceTimersByTimeAsync(0);
  }
  flushSync();
}

async function open(): Promise<void> {
  page = mount(Network, { target: document.body, props: { onopenfeatures: () => (opened += 1) } });
  await settle();
}

const text = (selector: string): string => document.querySelector(selector)?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const count = (cmd: string): number => calls.filter((c) => c.cmd === cmd).length;

function button(label: string): HTMLButtonElement {
  const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.trim() === label);
  if (b === undefined) {
    throw new Error(`no button ${label}`);
  }
  return b;
}

describe("the Network page", () => {
  it("shows the speed from two readings, of the network cards only", async () => {
    await open();
    expect(text('[data-tile="download"]')).toContain("–");
    await settle(1000);
    // 1.25 MB in a second; the VPN's same bytes are not added.
    expect(text('[data-tile="download"]')).toContain("10.0 Mbit/s");
    expect(text('[data-tile="upload"]')).toContain("0 bit/s");
    expect(text('[data-tile="today"]')).toContain("4.00 GB");
    expect(text('[data-tile="connections"]')).toContain("2");
  });

  it("shows the addresses of the interface the internet uses, or the one chosen", async () => {
    await open();
    const details = "[data-network-details]";
    for (const t of ["desk", "192.168.1.20/24", "255.255.255.0", "fe80::1/64", "link-local", "192.168.1.1", "9.9.9.9", "866 Mbit/s", "DHCP"]) {
      expect(text(details)).toContain(t);
    }
    const select = document.querySelector<HTMLSelectElement>(".filters select")!;
    select.value = "tun0";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
    expect(text(details)).toContain("10.8.0.2/24");
  });

  it("contacts nobody until asked, for the public address and the speed test", async () => {
    await open();
    await settle(65_000);
    expect(count(FIND_PUBLIC_ADDRESSES) + count(RUN_SPEED_TEST) + count(TRACE_NETWORK_ROUTE) + count(DOWNLOAD_LOCATION_DATA)).toBe(0);
    button("Show my public address").click();
    await settle();
    expect(text("[data-network-public]")).toContain("198.51.100.9");
    expect(text("[data-network-public]")).toContain("IPv6 none");
    button("Run speed test").click();
    await settle();
    expect(text("[data-network-speed]")).toContain("94.2 Mbit/s");
    expect(text("[data-network-speed]")).toContain("12 ms");
  });

  const titles = (): string[] => [...document.querySelectorAll("[data-network-map] li strong")].map((x) => x.textContent ?? "");

  it("maps the way to the internet, and every step once traced", async () => {
    await open();
    expect(titles()).toEqual(["desk", "Router", "Internet"]);
    expect(text("[data-network-map] ol")).toContain("192.168.1.20 Wi-Fi, 866 Mbit/s");
    button("Show my public address").click();
    await settle();
    expect(text("[data-network-map] li:last-child")).toContain("198.51.100.9");
    button("Trace the route").click();
    await settle();
    expect(titles()).toEqual(["desk", "Router", "Provider's network", "No answer", "Internet router", "Cloudflare"]);
    expect(text("[data-network-map] li:nth-child(2)")).toBe("Router 192.168.1.1 Step 1 1.2 ms");
    expect(text("[data-network-map] li:nth-child(4)")).toContain("2 steps");
  });

  it("forgets a traced route when the connection changes", async () => {
    await open();
    button("Trace the route").click();
    await settle();
    expect(titles()).toHaveLength(6);
    answers[NETWORK_STATUS] = () => ({ enabled, hostName: "desk", interfaces: [card({ gateways: ["10.0.0.1"] })] });
    await settle(10_000);
    expect(titles()).toEqual(["desk", "Router", "Internet"]);
  });

  it("tells why the route could not be traced, and keeps the map", async () => {
    answers[TRACE_NETWORK_ROUTE] = () => {
      throw { kind: "network", message: "there is no way to the internet" };
    };
    await open();
    button("Trace the route").click();
    await settle();
    expect(text('[data-network-map] [role="alert"]')).toContain("no way to the internet");
    expect(titles()).toEqual(["desk", "Router", "Internet"]);
    expect(button("Trace the route").disabled).toBe(false);
  });

  /** The background is a chunk of its own, loaded for real. */
  async function worldLoaded(): Promise<void> {
    for (let i = 0; i < 100 && document.querySelector(".map") === null; i++) {
      await new Promise((r) => setImmediate(r));
      await settle();
    }
  }
  const spots = (): string[] => [...document.querySelectorAll<SVGElement>("[data-spot]")].map((x) => [...x.querySelectorAll("text")].map((t) => t.textContent).join(" "));
  const land = (): string => document.querySelector(".land")?.getAttribute("transform") ?? "";

  it("puts a traced route on the world map, which zooms and goes back", async () => {
    await open();
    await worldLoaded();
    expect(count(LOCATE_ADDRESSES)).toBe(0);
    button("Trace the route").click();
    await settle();
    // It is where the provider registered it: no step, so not on the line.
    expect(document.querySelector(".way")?.getAttribute("points")?.split(" ")).toHaveLength(2);
    expect(text("[data-address-note]")).toContain("sotyware does not know where you are");
    // Only public addresses are looked up, and not the target's.
    expect(calls.find((c) => c.cmd === LOCATE_ADDRESSES)?.payload).toEqual({ addresses: ["198.51.100.9", "203.0.113.1"] });
    expect(spots()).toEqual(["Your public address Paris, France", "Step 5 London, United Kingdom", "Cloudflare London (LHR)"]);
    expect(text("[data-missing]")).toBe("Steps 1–2: private addresses, which have no place on a map.Steps 3–4: no answer.");
    const all = land();
    document.querySelector<HTMLButtonElement>('[aria-label="Zoom in"]')!.click();
    await settle();
    expect(land()).not.toBe(all);
    const map = document.querySelector<HTMLElement>(".map")!;
    map.dispatchEvent(new KeyboardEvent("keydown", { key: "0", bubbles: true }));
    await settle();
    expect(land()).toBe(all);
    // The wheel scrolls the page until the map was clicked.
    const wheel = (): boolean => map.dispatchEvent(new WheelEvent("wheel", { deltaY: -100, cancelable: true }));
    expect(wheel()).toBe(true);
    map.focus();
    expect(wheel()).toBe(false);
    await settle();
    expect(land()).not.toBe(all);
  });

  it("downloads the location data on a click, with progress, and deletes it", async () => {
    locations = { installed: null, downloading: null };
    let finish: () => void = () => undefined;
    answers[DOWNLOAD_LOCATION_DATA] = () => new Promise<void>((r) => (finish = r));
    answers[DELETE_LOCATION_DATA] = () => ((locations = { installed: null, downloading: null }), null);
    await open();
    expect(document.querySelector(".map")).toBeNull();
    button("Download location data").click();
    locations = { installed: null, downloading: { received: 30_000_000, total: 60_000_000 } };
    await settle(600);
    expect(text("[data-world-map]")).toContain("30.0 MB of 60.0 MB");
    button("Cancel").click();
    await settle();
    expect(count(CANCEL_LOCATION_DOWNLOAD)).toBe(1);
    locations = { installed: { month: "2026-11", bytes: 125_000_000, outdated: true }, downloading: null };
    finish();
    await settle();
    await worldLoaded();
    expect(text("[data-world-map]")).toContain("IP Geolocation by DB-IP, November 2026. Newer data may be out.");
    button("Update location data");
    button("Delete location data (125 MB)").click();
    await settle();
    expect(document.querySelector(".map")).toBeNull();
    button("Download location data");
  });

  it("tells why the location data could not be downloaded", async () => {
    locations = { installed: null, downloading: null };
    answers[DOWNLOAD_LOCATION_DATA] = () => {
      throw { kind: "network", message: "DB-IP's server could not be reached" };
    };
    await open();
    button("Download location data").click();
    await settle();
    expect(text('[data-world-map] [role="alert"]')).toContain("could not be reached");
    button("Download location data");
  });

  it("tells why a speed test failed, and nothing when it was cancelled", async () => {
    let fail: (e: unknown) => void = () => undefined;
    answers[RUN_SPEED_TEST] = () => new Promise((_, reject) => (fail = reject));
    await open();
    button("Run speed test").click();
    await settle();
    fail({ kind: "network", message: "the test server could not be reached" });
    await settle();
    expect(text('[data-network-speed] [role="alert"]')).toContain("could not be reached");
    button("Run speed test").click();
    await settle();
    button("Cancel").click();
    await settle();
    expect(count(CANCEL_SPEED_TEST)).toBe(1);
    fail({ kind: "other", message: "the speed test was cancelled" });
    await settle();
    expect(document.querySelector('[data-network-speed] [role="alert"]')).toBeNull();
  });

  it("cancels a running speed test when the page is left", async () => {
    answers[RUN_SPEED_TEST] = () => new Promise(() => undefined);
    await open();
    button("Run speed test").click();
    await settle();
    await unmount(page!);
    page = undefined;
    expect(count(CANCEL_SPEED_TEST)).toBe(1);
    const reads = count(NETWORK_TRAFFIC);
    await settle(5000);
    expect(count(NETWORK_TRAFFIC)).toBe(reads);
  });

  it("stops reading while paused or not visible", async () => {
    await open();
    button("Pause").click();
    await settle();
    const reads = calls.length;
    await settle(15_000);
    expect(calls.length).toBe(reads);
    button("Resume").click();
    await settle(1000);
    expect(count(NETWORK_TRAFFIC)).toBe(2);
    const visible = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    const before = calls.length;
    await settle(15_000);
    expect(calls.length).toBe(before);
    visible.mockRestore();
  });

  it("groups connections by program and searches them", async () => {
    await open();
    const programs = (): string[] => [...document.querySelectorAll<HTMLElement>("[data-program]")].map((d) => d.dataset["program"] ?? "");
    expect(programs()).toEqual(["firefox"]);
    expect(text('[data-program="firefox"] summary')).toBe("firefox 2 connections to 2 addresses");
    const select = document.querySelector<HTMLSelectElement>("[data-network-connections] select")!;
    select.value = "all";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
    expect(programs()).toEqual(["firefox", "sshd"]);
    const search = document.querySelector<HTMLInputElement>('[data-network-connections] input[type="search"]')!;
    search.value = "listening :22";
    search.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    expect(programs()).toEqual(["sshd"]);
  });

  it("shows virtual interfaces only when asked", async () => {
    await open();
    const rows = (): string[] => [...document.querySelectorAll<HTMLElement>("[data-interface]")].map((r) => r.dataset["interface"] ?? "");
    expect(rows()).toEqual(["wlan0"]);
    document.querySelector<HTMLInputElement>("[data-network-interfaces] input")?.click();
    await settle();
    expect(rows()).toEqual(["wlan0", "tun0", "lo"]);
    expect(text('[data-interface="wlan0"]')).toContain("5 / 6");
  });

  it("reads the period chosen and deletes the history only once confirmed", async () => {
    await open();
    const select = document.querySelector<HTMLSelectElement>('[aria-label="Period"]')!;
    select.value = "year";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await settle();
    const asked = calls.filter((c) => c.cmd === NETWORK_HISTORY).at(-1)?.payload as { fromMs: number };
    expect(asked.fromMs).toBe(bucketsFor("year", new Date())[0]?.startMs);
    expect(document.querySelectorAll("[data-network-usage] .bar")).toHaveLength(12);
    button("Delete history").click();
    await settle();
    expect(count(CLEAR_NETWORK_HISTORY)).toBe(0);
    [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find((b) => b.textContent === "Delete history")?.click();
    await settle();
    expect(count(CLEAR_NETWORK_HISTORY)).toBe(1);
  });

  it("offers Settings when the feature is off, and reads nothing", async () => {
    enabled = false;
    await open();
    await settle(15_000);
    expect(count(NETWORK_TRAFFIC) + count(NETWORK_CONNECTIONS) + count(NETWORK_HISTORY)).toBe(0);
    button("Turn it on in Settings").click();
    expect(opened).toBe(1);
  });

  it("says why where there is no list of connections or no history", async () => {
    answers[NETWORK_CONNECTIONS] = () => ({ unavailable: "connections are listed on Windows and Linux only", total: 0, connections: [] });
    answers[NETWORK_HISTORY] = () => ({ hours: [], interfaces: [], speedTests: [], storageError: "disk on fire" });
    await open();
    expect(text("[data-network-connections]")).toContain("Windows and Linux only");
    expect(text('[data-tile="connections"]')).toContain("–");
    expect(text('[data-network-usage] [role="alert"]')).toContain("disk on fire");
  });
});

describe("network rules", () => {
  const reading = (ms: number, rx: number): TrafficReading => ({
    atMs: ms,
    wrapsAt32Bits: false,
    interfaces: [{ id: "a", rxBytes: rx, txBytes: 0, ...counters }],
  });

  it("makes speeds from counters, also when one starts again", () => {
    expect(sampleBetween(reading(0, 100), reading(2000, 500))?.rates["a"]).toEqual({ rx: 200, tx: 0 });
    expect(sampleBetween(reading(5, 100), reading(5, 500))).toBeNull();
    expect(sampleBetween({ ...reading(0, 0), interfaces: [] }, reading(1000, 9e9))?.rates).toEqual({});
    expect(counterDelta(100, 30, false)).toBe(30);
    expect(counterDelta(2 ** 32 - 10, 5, true)).toBe(15);
  });

  it("writes speeds, masks, scopes and endpoints", () => {
    expect([0, 999, 1500, 94_200_000, 999_600_000, 2.5e9].map(formatBits)).toEqual([
      "0 bit/s",
      "999 bit/s",
      "1.50 kbit/s",
      "94.2 Mbit/s",
      "1.00 Gbit/s",
      "2.50 Gbit/s",
    ]);
    expect([0, 20, 24, 32].map(netmask)).toEqual(["0.0.0.0", "255.255.240.0", "255.255.255.0", "255.255.255.255"]);
    expect(["fe80::1", "fd00::1", "::1", "2001:db8::1"].map(ipv6Scope)).toEqual(["link-local", "private", "loopback", "global"]);
    expect(endpoint("::1", 80)).toBe("[::1]:80");
    expect([0, 1, 1.2, 4_000, 5e8, 7e8].map(niceMax)).toEqual([1, 1, 2, 5000, 5e8, 1e9]);
    expect([stateLabel("established"), stateLabel("time-wait")]).toEqual(["Established", "TIME_WAIT"]);
  });

  it("puts hours into local hours, days and months", () => {
    const now = new Date(2026, 2, 3, 14, 30);
    expect(bucketsFor("day", now)).toHaveLength(24);
    expect(bucketsFor("day", now).at(-1)?.startMs).toBe(new Date(2026, 2, 3, 14).getTime());
    expect(bucketsFor("week", now)[0]?.startMs).toBe(new Date(2026, 1, 25).getTime());
    expect(bucketsFor("year", now)[0]?.startMs).toBe(new Date(2025, 3, 1).getTime());
    const hours = [
      { startMs: new Date(2026, 1, 20).getTime(), rx: 1000, tx: 0 },
      { startMs: new Date(2026, 2, 2, 23).getTime(), rx: 5, tx: 1 },
      { startMs: new Date(2026, 2, 3, 0).getTime(), rx: 7, tx: 2 },
      { startMs: new Date(2026, 2, 3, 9).getTime(), rx: 1, tx: 1 },
    ];
    const days = fillBuckets(bucketsFor("week", now), hours);
    expect(days.map((d) => d.rx)).toEqual([0, 0, 0, 0, 0, 5, 8]);
    expect(today(hours, now)).toEqual({ rx: 8, tx: 3 });
  });

  it("groups by program, unknown ones last, and searches every column", () => {
    const list = [
      connection({ program: null, state: "time-wait" }),
      connection({ program: "b", remoteIp: null, remotePort: null, state: "listening" }),
      connection({ program: "a" }),
    ];
    expect(byProgram(list).map((g) => [g.program, g.active, g.remotes])).toEqual([
      ["a", 1, 1],
      ["b", 0, 0],
      [null, 1, 1],
    ]);
    expect(matches(connection(), "fire :443 TCP")).toBe(true);
    expect(matches(connection(), "fire :80")).toBe(false);
    expect(matches(connection(), "")).toBe(true);
  });

  it("draws what a route does not tell", () => {
    const status = { enabled: true, hostName: null, interfaces: interfaces() };
    const drawn = (r: Route | null, s = status): string[][] => networkMap(s, r, null).map((n) => [n.title, n.state]);
    // Without a connection.
    expect(drawn(null, { ...status, interfaces: [] })).toEqual([["This computer", "ok"], ["Internet", "off"]]);
    // A silent router is still the router, and not counted again.
    expect(drawn({ target: "1.1.1.1", reached: true, publicIp: null, site: null, hops: [{ step: 1, ip: null, ms: null }, { step: 2, ip: "1.1.1.1", ms: 9 }] })).toEqual([
      ["This computer", "ok"],
      ["Router", "silent"],
      ["Cloudflare", "ok"],
    ]);
    expect(drawn({ target: "1.1.1.1", reached: false, publicIp: null, site: null, hops: [] })).toEqual([["This computer", "ok"], ["Router", "silent"], ["Cloudflare", "off"]]);
    // Behind a VPN without a gateway, the first silent step counts.
    const vpn = { ...status, interfaces: [card({ kind: "Tunnel", gateways: [] })] };
    expect(networkMap(vpn, { target: "1.1.1.1", reached: true, publicIp: null, site: null, hops: [{ step: 1, ip: null, ms: null }, { step: 2, ip: "1.1.1.1", ms: 9 }] }, null)[1]?.detail).toBe("1 step");
    expect(["10.1.2.3", "172.31.0.1", "172.32.0.1", "192.168.0.1", "100.64.0.1", "100.128.0.1"].map(hopTitle)).toEqual([
      "Private network",
      "Private network",
      "Internet router",
      "Private network",
      "Provider's network",
      "Internet router",
    ]);
  });

  const airports: WorldMap["airports"] = { LHR: ["London", 51.47, -0.46], NRT: ["Narita", 35.77, 140.39] };

  it("places only what can be true", () => {
    expect(addressesOf(route)).toEqual(["198.51.100.9", "203.0.113.1"]);
    expect(addressesOf({ ...route, reached: false }).at(-1)).toBe("1.1.1.1");
    expect(distanceKm(paris, london)).toBeGreaterThan(330);
    expect(distanceKm(paris, london)).toBeLessThan(350);
    const at = (p: Place | null, r: Route = route): string[] => {
      const { spots, missing } = placeRoute(r, new Map([["198.51.100.9", paris], ...(p === null ? [] : [["203.0.113.1", p] as const])]), airports);
      return [...spots.map((s) => s.title), ...missing];
    };
    expect(at(london)).toContain("Step 5");
    // 27 ms there and back is 2,700 km at most, and Cloudflare is as near.
    const sydney: Place = { latitude: -33.87, longitude: 151.21, city: "Sydney", country: "AU" };
    expect(at(sydney)).toContain("Step 5: answered too fast to be where the location data says.");
    expect(at(null)).toContain("Step 5: not in the location data.");
    expect(at(london, { ...route, site: "XXX" })).toContain("Cloudflare did not say which of its sites answered.");
    // Where the public address is registered says nothing about the steps.
    const elsewhere = placeRoute(route, new Map([["198.51.100.9", sydney], ["203.0.113.1", london]]), airports);
    expect(elsewhere.spots.map((s) => [s.title, s.radiusKm])).toEqual([["Your public address", 0], ["Step 5", 100], ["Cloudflare", 30]]);
    // Steps in a row at one place are one spot.
    const two = { ...route, hops: route.hops.map((h) => (h.step === 4 ? { step: 4, ip: "203.0.113.2", ms: 26 } : h)) };
    const both = placeRoute(two, new Map([["203.0.113.1", london], ["203.0.113.2", london]]), airports);
    expect(both.spots.map((s) => [s.title, s.ms])).toEqual([["Steps 4–5", 26], ["Cloudflare", 24]]);
  });

  it("moves and zooms the map within the world", () => {
    const box = { width: 800, height: 400 };
    expect(project({ latitude: 0, longitude: 0 }).map(Math.round)).toEqual([SIZE / 2, SIZE / 2]);
    const world = fitView([], box);
    expect(world.scale).toBeCloseTo(0.04);
    const near = zoomAt(world, box, 1000, [600, 100]);
    expect(near.scale).toBe(4);
    // What was under the pointer still is.
    const before: [number, number] = [world.x + 200 / world.scale, world.y - 100 / world.scale];
    expect(toPixels(near, box, before).map(Math.round)).toEqual([600, 100]);
    expect(zoomAt(near, box, 0, [0, 0]).scale).toBeCloseTo(0.04);
    expect(clampView({ x: 0, y: -5000, scale: 1 }, box).y).toBe(200);
    // Tokyo to San Francisco goes over the map's edge, not across it.
    const [tokyo, california] = unroll([{ latitude: 35.7, longitude: 139.7 }, { latitude: 37.8, longitude: -122.4 }]);
    expect(california![0]).toBeGreaterThan(SIZE);
    expect(california![0] - tokyo![0]).toBeLessThan(SIZE / 2);
    expect(copies({ x: SIZE, y: SIZE / 2, scale: 1 }, box)).toEqual([0, 1]);
    // Labels of spots side by side do not cover each other.
    const { spots } = placeRoute(route, new Map([["198.51.100.9", paris], ["203.0.113.1", london]]), airports);
    const labels = spotLabels(spots, [[100, 300], [400, 100], [408, 103]], box);
    expect(labels.map((l) => l?.anchor)).toEqual(["start", "end", "start"]);
    expect(spotLabels(spots, [[100, 300], [400, 100], [408, 103]], { width: 60, height: 40 })).toEqual([null, null, null]);
    // The larger city is named where two are too close.
    const cities: WorldMap["cities"] = [["Paris", 48.86, 2.35, 0], ["Versailles", 48.8, 2.13, 6]];
    const names = (scale: number): string[] => cityLabels(cities, { x: project(paris)[0], y: project(paris)[1], scale }, box).map((l) => l.text);
    expect(names(0.05)).toEqual(["Paris"]);
    expect(names(0.7)).toEqual(["Paris"]);
    expect(names(4)).toEqual(["Paris", "Versailles"]);
  });

  it("refuses answers of another shape", () => {
    expect(() => parseTraffic({ atMs: 1, wrapsAt32Bits: false, interfaces: [{ id: "a" }] })).toThrow(/^invalid network counters/);
    expect(() => parseHistory({ hours: null })).toThrow(/^invalid network history/);
    expect(() => parseRoute({ target: "1.1.1.1", reached: true, hops: [{ step: 1 }] })).toThrow(/^invalid network step/);
    expect(() => parseProgress({ phase: "sideways" })).toThrow(/^invalid speed test progress/);
    expect(parseProgress({ phase: "upload", speed: 1, done: 0.5 })).toEqual({ phase: "upload", speed: 1, done: 0.5 });
  });
});
