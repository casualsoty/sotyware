// What the sidebar's search finds, and that its results lead somewhere.
import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { AccountInfo } from "./cloud";
import type { FeatureInfo } from "./features";
import { PLACES, search, searchEntries } from "./search";

const ids = (query: string): string[] => search(PLACES, query).map((e) => e.id);

describe("search", () => {
  it("finds nothing without a word", () => {
    expect(ids("")).toEqual([]);
    expect(ids("   ")).toEqual([]);
  });

  it("puts a title before a keyword, and needs every word", () => {
    expect(ids("net")[0]).toBe("network");
    expect(ids("notes").slice(0, 2)).toEqual(["notes", "notes-overlay"]);
    expect(ids("speed test")).toEqual(["network-speed"]);
    expect(ids("speed banana")).toEqual([]);
  });

  it("ignores case and accents", () => {
    expect(ids("THÈME")).toEqual(ids("theme"));
    expect(ids("theme")[0]).toBe("theme");
  });

  it("finds storage accounts by name, bucket and provider, and features by description", () => {
    const account = { id: "a1", label: "Photos", bucket: "soty-pics", provider: "backblaze-b2", providerName: "Backblaze B2" } as AccountInfo;
    const feature: FeatureInfo = { id: "gold-coins", name: "Coins", description: "Click one to collect.", version: "1", state: "disabled", enabled: false, error: null };
    const entries = searchEntries([feature], [account]);
    expect(search(entries, "photos")[0]?.target).toEqual({ section: "cloud-storage", account: "a1" });
    expect(search(entries, "soty-pics").map((e) => e.id)).toEqual(["account:a1"]);
    const coins = search(entries, "collect")[0];
    expect(coins?.id).toBe("feature:gold-coins");
    expect(coins?.where).toContain("Off");
  });
});

describe("PLACES", () => {
  it("has unique ids", () => {
    expect(new Set(PLACES.map((p) => p.id)).size).toBe(PLACES.length);
  });

  it("points only at elements the pages have", () => {
    const pages = readdirSync("src").filter((f) => f.endsWith(".svelte")).map((f) => readFileSync(`src/${f}`, "utf8")).join("\n");
    for (const { target } of PLACES) {
      if (target.anchor !== undefined) {
        expect(pages).toContain(`id="${target.anchor}"`);
      }
    }
  });
});
