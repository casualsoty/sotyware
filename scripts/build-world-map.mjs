// Builds src/assets/world-map.json, the background of the Network page's
// world map (ADR-078), from public-domain data. Run by hand when the data
// should change; the result is committed.
//
//   node scripts/build-world-map.mjs <folder>
//
// The folder holds:
// - ne_50m_admin_0_countries.geojson and
//   ne_10m_populated_places_simple.geojson (Natural Earth 5.1.2, public
//   domain, github.com/nvkelso/natural-earth-vector, geojson/)
// - airports.csv (OurAirports, public domain,
//   davidmegginson.github.io/ourairports-data/airports.csv)
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

// As in src/worldMap.ts: Web Mercator on a square this wide, one unit about
// 2 km at the equator, finer than the 1:50 million outlines.
const SIZE = 20_000;
const MAX_LATITUDE = 85;
/** Small places clutter the map and add nothing at its precision. */
const MAX_RANK = 8;

const folder = process.argv[2];
if (folder === undefined) {
  console.error("usage: node scripts/build-world-map.mjs <folder with the source files>");
  process.exit(2);
}
const read = (name) => readFileSync(join(folder, name), "utf8");

function project([longitude, latitude]) {
  const lat = (Math.max(-MAX_LATITUDE, Math.min(MAX_LATITUDE, latitude)) * Math.PI) / 180;
  return [
    Math.round(((longitude + 180) / 360) * SIZE),
    Math.round((0.5 - Math.log(Math.tan(Math.PI / 4 + lat / 2)) / (2 * Math.PI)) * SIZE),
  ];
}

/** A closed ring as a relative SVG path; "" when it is smaller than a unit. */
function ring(points) {
  const out = [];
  for (const p of points.map(project)) {
    const last = out.at(-1);
    if (last === undefined || last[0] !== p[0] || last[1] !== p[1]) {
      out.push(p);
    }
  }
  out.pop();
  if (out.length < 3) {
    return "";
  }
  const steps = out.slice(1).map((p, i) => `${p[0] - out[i][0]} ${p[1] - out[i][1]}`);
  return `M${out[0].join(" ")}l${steps.join(" ").replaceAll(" -", "-")}z`;
}

const land = JSON.parse(read("ne_50m_admin_0_countries.geojson"))
  .features.flatMap(({ geometry: g }) => (g.type === "MultiPolygon" ? g.coordinates : [g.coordinates]))
  .flatMap((polygon) => polygon.map(ring))
  .join("");

const round = (n) => Math.round(n * 100) / 100;
/** [name, latitude, longitude, rank], the largest first. */
const cities = JSON.parse(read("ne_10m_populated_places_simple.geojson"))
  .features.map((f) => f.properties)
  .filter((p) => p.scalerank <= MAX_RANK)
  .sort((a, b) => a.scalerank - b.scalerank || b.pop_max - a.pop_max)
  .map((p) => [p.name, round(p.latitude), round(p.longitude), p.scalerank]);

function csvLine(line) {
  return [...line.matchAll(/(?:^|,)(?:"((?:[^"]|"")*)"|([^,]*))/g)].map((m) => (m[1] ?? m[2] ?? "").replaceAll('""', '"'));
}
const [head, ...lines] = read("airports.csv").trim().split("\n");
const columns = csvLine(head.trim());
/** Code → [city, latitude, longitude]: Cloudflare names its sites so. */
const airports = Object.fromEntries(
  lines
    .map((l) => Object.fromEntries(csvLine(l.trim()).map((v, i) => [columns[i], v])))
    .filter((a) => /^[A-Z]{3}$/.test(a.iata_code) && (a.type === "large_airport" || (a.type === "medium_airport" && a.scheduled_service === "yes")))
    .map((a) => [a.iata_code, [a.municipality || a.name, round(Number(a.latitude_deg)), round(Number(a.longitude_deg))]])
    .sort(([a], [b]) => (a < b ? -1 : 1)),
);

const out = JSON.stringify({ size: SIZE, land, cities, airports });
writeFileSync(new URL("../src/assets/world-map.json", import.meta.url), out + "\n");
console.log(`${out.length} characters: land ${land.length}, ${cities.length} cities, ${Object.keys(airports).length} airports`);
