/**
 * Fetches the walkable street network for a bounding box from the Overpass API
 * and writes it as a compact graph that the app loads at runtime.
 *
 *   node scripts/fetch-streets.ts
 *
 * Output format (see `src/graph.ts`):
 *   { bbox: [w, s, e, n], nodes: [lonE6, latE6, ...], edges: [a, b, ...] }
 */
import { writeFile } from "node:fs/promises";

const BBOX = { south: 51.904, west: 4.458, north: 51.928, east: 4.497 } as const;
const OUTPUT = new URL("../public/data/rotterdam-centre.streets.json", import.meta.url);
const ENDPOINT = "https://overpass-api.de/api/interpreter";

const WALKABLE =
  "footway|pedestrian|path|steps|living_street|residential|service|unclassified|" +
  "tertiary|tertiary_link|secondary|secondary_link|primary|primary_link|cycleway|track|corridor";

interface OverpassNode {
  type: "node";
  id: number;
  lat: number;
  lon: number;
}

interface OverpassWay {
  type: "way";
  id: number;
  nodes: number[];
}

type OverpassElement = OverpassNode | OverpassWay;

const { south, west, north, east } = BBOX;
const query = `
[out:json][timeout:90];
way["highway"~"^(${WALKABLE})$"]["foot"!="no"]["access"!="private"](${south},${west},${north},${east});
(._;>;);
out skel qt;
`;

const response = await fetch(ENDPOINT, {
  method: "POST",
  headers: { "content-type": "application/x-www-form-urlencoded", "user-agent": "plumb/0.1 (street graph fixture)" },
  body: new URLSearchParams({ data: query }),
});
if (!response.ok) {
  throw new Error(`Overpass responded ${response.status}: ${await response.text()}`);
}
const { elements } = (await response.json()) as { elements: OverpassElement[] };

const coordinates = new Map<number, [number, number]>();
for (const element of elements) {
  if (element.type === "node") coordinates.set(element.id, [element.lon, element.lat]);
}

const indexOf = new Map<number, number>();
const nodes: number[] = [];
const edges: number[] = [];
const seen = new Set<string>();

function index(osmId: number): number | undefined {
  const existing = indexOf.get(osmId);
  if (existing !== undefined) return existing;
  const coordinate = coordinates.get(osmId);
  if (!coordinate) return undefined;
  const next = nodes.length / 2;
  nodes.push(Math.round(coordinate[0] * 1e6), Math.round(coordinate[1] * 1e6));
  indexOf.set(osmId, next);
  return next;
}

for (const element of elements) {
  if (element.type !== "way") continue;
  for (let i = 1; i < element.nodes.length; i++) {
    const a = index(element.nodes[i - 1]!);
    const b = index(element.nodes[i]!);
    if (a === undefined || b === undefined || a === b) continue;
    const key = a < b ? `${a}:${b}` : `${b}:${a}`;
    if (seen.has(key)) continue;
    seen.add(key);
    edges.push(a, b);
  }
}

await writeFile(OUTPUT, JSON.stringify({ bbox: [west, south, east, north], nodes, edges }));
console.log(`wrote ${nodes.length / 2} nodes and ${edges.length / 2} edges to ${OUTPUT.pathname}`);
