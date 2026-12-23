// The Network page's map (ADR-077): this computer, its router and the
// internet from what the system says, and every step between once the route
// was traced. Pure rules; NetworkMap.svelte draws them.
import type { IconName } from "./Icon.svelte";
import { formatBits, type NetworkInterface, type NetworkStatus, type Route } from "./network";

export interface MapNode {
  icon: IconName;
  title: string;
  /** Its address, or how many steps do not answer. */
  detail: string | null;
  note: string | null;
  ms: number | null;
  /** `silent`: it did not answer. `off`: it cannot be reached. */
  state: "ok" | "silent" | "off";
}

/** Whose an IPv4 address is, as far as its number tells. */
export function hopTitle(ip: string): string {
  const [a = 0, b = 0] = ip.split(".").map(Number);
  if (a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)) {
    return "Private network";
  }
  // Shared by a provider's customers (RFC 6598).
  if (a === 100 && b >= 64 && b <= 127) {
    return "Provider's network";
  }
  return "Internet router";
}

function computer(status: NetworkStatus, primary: NetworkInterface | undefined): MapNode {
  const speed = primary?.receiveSpeed ?? primary?.transmitSpeed ?? null;
  return {
    icon: "monitor",
    title: status.hostName ?? "This computer",
    detail: primary?.ipv4[0]?.ip ?? primary?.ipv6[0]?.ip ?? null,
    note: primary === undefined ? null : `${primary.kind}${speed === null ? "" : `, ${formatBits(speed)}`}`,
    ms: null,
    state: "ok",
  };
}

const steps = (n: number): string => `${n} ${n === 1 ? "step" : "steps"}`;

/** The map from this computer outwards. `publicIp`: once the user asked for
 * it. */
export function networkMap(status: NetworkStatus, route: Route | null, publicIp: string | null): MapNode[] {
  const primary = status.interfaces.find((i) => i.isDefault);
  const nodes = [computer(status, primary)];
  const internet: MapNode = { icon: "network", title: "Internet", detail: null, note: null, ms: null, state: "ok" };
  if (primary === undefined) {
    return [...nodes, { ...internet, note: "Not connected", state: "off" }];
  }
  const router: MapNode = { ...internet, icon: "router", title: "Router", detail: primary.gateways[0] ?? null };
  if (route === null) {
    if (primary.gateways.length > 0) {
      nodes.push(router);
    }
    return [...nodes, { ...internet, detail: publicIp, note: publicIp === null ? null : "Your public address" }];
  }

  // The router is known even when it does not answer.
  const gateway = primary.gateways.find((g) => !g.includes(":"));
  const first = route.hops[0];
  if (gateway !== undefined && (first === undefined || first.ip === null)) {
    nodes.push({ ...router, detail: gateway, note: "Does not answer", state: "silent" });
  }
  let silent = 0;
  const flush = (): void => {
    if (silent > 0) {
      nodes.push({ ...internet, icon: "more", title: "No answer", detail: steps(silent), state: "silent" });
    }
    silent = 0;
  };
  for (const [i, hop] of route.hops.entries()) {
    if (hop.ip === null) {
      silent += i === 0 && gateway !== undefined ? 0 : 1;
      continue;
    }
    flush();
    const isTarget = route.reached && i === route.hops.length - 1;
    const isRouter = primary.gateways.includes(hop.ip);
    nodes.push({
      icon: isTarget ? "cloud" : isRouter ? "router" : "server",
      title: isTarget ? "Cloudflare" : isRouter ? "Router" : hopTitle(hop.ip),
      detail: hop.ip,
      note: `Step ${hop.step}`,
      ms: hop.ms,
      state: "ok",
    });
  }
  if (!route.reached) {
    nodes.push({ ...internet, icon: "cloud", title: "Cloudflare", detail: route.target, note: "Not reached", state: "off" });
  }
  return nodes;
}

/** What a traced route belongs to: with another connection it is out of
 * date. */
export function connectionKey(status: NetworkStatus): string {
  const p = status.interfaces.find((i) => i.isDefault);
  return JSON.stringify(p === undefined ? null : [p.id, p.gateways, p.ipv4.map((a) => a.ip)]);
}
