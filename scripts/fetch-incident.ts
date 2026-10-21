/**
 * Snapshots everything the Bobcat Fire view needs from public sources, so the
 * app never depends on these services being up and every finding can be
 * reproduced from the same files.
 *
 *   node scripts/fetch-incident.ts
 *
 * Writes `public/data/bobcat/incident.json` (see `src/incident/data.ts`) plus
 * two elevation grids (the fire area in detail, and a coarse ring around it)
 * and a burn-severity grid from a Sentinel-2 pair.
 */
import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { fromUrl } from "geotiff";
import { PNG } from "pngjs";
import proj4 from "proj4";
import type {
  Bbox,
  BurnSeverityGrid,
  Claim,
  ElevationGrid,
  FireStep,
  IncidentFile,
  Line,
  Place,
  Polygon,
  Position,
  Source,
  WeatherGrid,
} from "../src/incident/data.ts";
import { passTimeUtc } from "../src/incident/data.ts";
import { LocalFrame, quantise, simplifyLine } from "../src/incident/geometry.ts";
import {
  accumulatedMeans,
  accumulateRaster,
  createAccumulator,
  encodeDnbr,
  nbr,
  SEVERITY_NO_DATA,
  SEVERITY_SCALE,
  type GridAccumulator,
  type ProjectedRaster,
} from "../src/incident/severity.ts";

const FIRE_ID = "F12731";
const SEARCH_BBOX = "-118.2,34.1,-117.4,34.5";
const SEARCH_DATES = "2020-09-01T00:00:00Z/2020-10-31T00:00:00Z";
/** Degrees of terrain shown around the final perimeter. */
const MARGIN = 0.05;
const ELEVATION_CELL_M = 40;
/** Coarse terrain beyond the fire area, so the 3D view has a horizon. */
const CONTEXT_MARGIN = 0.3;
const CONTEXT_CELL_M = 150;
const CONTEXT_ZOOM = 10;
const MIN_ACTIVE_DETECTIONS = 3;
/** Smaller bodies of water are ponds and pools, noise at this scale. */
const MIN_LAKE_KM2 = 0.02;
const ELEVATION_ZOOM = 12;
const WEATHER_GRID = 4;
const OUTPUT = new URL("../public/data/bobcat/", import.meta.url);

const FEDS = "https://openveda.cloud/api/features/collections";
/** Set `OVERPASS` to use a mirror; the main server throttles repeated scripted queries. */
const OVERPASS = process.env.OVERPASS ?? "https://overpass-api.de/api/interpreter";
const OPEN_METEO = "https://archive-api.open-meteo.com/v1/archive";
const TERRARIUM = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium";
const EARTH_SEARCH = "https://earth-search.aws.element84.com/v1/search";

/**
 * Sentinel-2 passes either side of the fire. The "before" window ends the day
 * before ignition (6 September) and starts after the nearby Ranch 2 Fire of
 * mid-August, so its scar is in both scenes and cancels out. The "after" window
 * opens once growth stopped and closes before winter rain greens the slopes.
 */
const BEFORE_WINDOW = "2020-08-20T00:00:00Z/2020-09-05T23:59:59Z";
const AFTER_WINDOW = "2020-10-20T00:00:00Z/2020-11-10T23:59:59Z";
/**
 * Passes composited per side, nearest the fire first: a pixel clouded in one
 * pass is taken from the next. Each tile of a pass must be at least this clear.
 */
const PASSES_PER_SIDE = 2;
const MAX_SCENE_CLOUD_PCT = 35;
/**
 * Scene classification (SCL) classes that hide the ground: no data, saturated,
 * cloud shadow, water, cloud (medium, high), cirrus and snow. "Dark area" (2)
 * stays in: fresh burn scars are dark, and masking them would hide the fire.
 */
const SCL_MASKED: ReadonlySet<number> = new Set([0, 1, 3, 6, 8, 9, 10, 11]);

const SOURCES = {
  feds: {
    name: "NASA Fire Event Data Suite (FEDS), VIIRS 375 m",
    url: "https://openveda.cloud/api/features/collections/public.eis_fire_lf_perimeter_archive",
    licence: "NASA open data",
  },
  terrain: {
    name: "Mapzen Terrain Tiles (USGS 3DEP / SRTM)",
    url: "https://registry.opendata.aws/terrain-tiles/",
    licence: "Public domain and attribution notices",
  },
  osm: {
    name: "OpenStreetMap contributors",
    url: "https://www.openstreetmap.org/copyright",
    licence: "ODbL",
  },
  weather: {
    name: "Open-Meteo historical weather (ERA5 reanalysis)",
    url: "https://open-meteo.com/en/docs/historical-weather-api",
    licence: "CC BY 4.0",
  },
  sentinel2: {
    name: "Copernicus Sentinel-2 L2A (B08, B12, SCL), via Element 84 Earth Search",
    url: "https://registry.opendata.aws/sentinel-2-l2a-cogs/",
    licence: "Contains modified Copernicus Sentinel data 2020, free and open",
  },
  severityClasses: {
    name: "dNBR severity classes, USGS FIREMON (Key and Benson 2006)",
    url: "https://www.fs.usda.gov/rm/pubs_series/rmrs/gtr/rmrs_gtr164.pdf",
    licence: "US government work, public domain",
  },
  imagery: {
    name: "Sentinel-2 cloudless 2016 by EOX IT Services",
    url: "https://s2maps.eu",
    licence: "CC BY 4.0, contains modified Copernicus Sentinel data 2016",
  },
} as const satisfies Record<string, Source>;

const SCE_START: Source = {
  name: "Southern California Edison, via ABC7",
  url: "https://abc7.com/post/bobcat-fire-cause-how-did-the-get-started-california-fires-los-angeles/6431152/",
};
const CNS_DAY_ONE: Source = {
  name: "City News Service, via KFI AM 640",
  url: "https://kfiam640.iheart.com/content/2020-09-06-fast-moving-fire-consumes-at-least-1800-acres-in-angeles-national-forest/",
};
const CNS_SEP_23: Source = {
  name: "City News Service, via KFI AM 640",
  url: "https://kfiam640.iheart.com/content/2020-09-23-bobcat-fire-grows-to-over-112000-acres-17-contained/",
};
const NBC_OBSERVATORY: Source = {
  name: "Angeles National Forest, via NBC Los Angeles",
  url: "https://nbclosangeles.com/news/california-wildfires/mount-wilson-observatory-bobcat-fire/2428412",
};
const CBS_FINAL: Source = {
  name: "CBS Los Angeles",
  url: "https://www.cbsnews.com/losangeles/news/bobcat-fire-angeles-national-forest-possible-cause-sce-conductor/",
};

const KM2_PER_ACRE = 0.004_046_856;
/** Pacific Daylight Time, UTC−7, as an ISO offset. */
const PDT = "-07:00";

// Fetching -------------------------------------------------------------------

const CACHE = new URL(".cache/", import.meta.url);

/**
 * Fetches JSON once and reuses the stored response on later runs, so tweaking
 * the output never re-queries rate-limited services. Delete `scripts/.cache`
 * to refresh.
 */
async function json(url: string, init?: RequestInit): Promise<unknown> {
  const key = createHash("sha256")
    .update(url)
    .update(String(init?.body ?? ""))
    .digest("hex")
    .slice(0, 24);
  const cached = new URL(`${key}.json`, CACHE);
  try {
    return JSON.parse(await readFile(cached, "utf8"));
  } catch (error) {
    if (!(error instanceof Error && "code" in error && error.code === "ENOENT")) throw error;
  }
  const response = await fetch(url, init);
  if (!response.ok) throw new Error(`${url} → HTTP ${response.status}: ${await response.text()}`);
  const text = await response.text();
  await mkdir(CACHE, { recursive: true });
  await writeFile(cached, text);
  return JSON.parse(text);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isPositionLike(value: unknown): value is Position {
  return Array.isArray(value) && typeof value[0] === "number" && typeof value[1] === "number";
}

interface FedsFeature {
  readonly t: string;
  readonly properties: Record<string, unknown>;
  readonly type: string;
  readonly coordinates: unknown;
}

async function fedsFeatures(collection: string): Promise<FedsFeature[]> {
  const url = `${FEDS}/public.eis_fire_lf_${collection}_archive/items?f=geojson&limit=10000&bbox=${SEARCH_BBOX}&datetime=${SEARCH_DATES}`;
  const body = await json(url);
  if (!isRecord(body) || !Array.isArray(body.features)) throw new Error(`FEDS ${collection}: no features`);
  const features: FedsFeature[] = [];
  for (const feature of body.features) {
    if (!isRecord(feature) || !isRecord(feature.properties) || !isRecord(feature.geometry)) continue;
    const { properties, geometry } = feature;
    if (properties.fireid !== FIRE_ID || typeof properties.t !== "string" || typeof geometry.type !== "string")
      continue;
    features.push({ t: properties.t, properties, type: geometry.type, coordinates: geometry.coordinates });
  }
  if (features.length === 0) throw new Error(`FEDS ${collection}: fire ${FIRE_ID} not found`);
  return features;
}

function polygonsOf(feature: FedsFeature): Polygon[] {
  const asPolygon = (rings: unknown): Polygon => {
    if (!Array.isArray(rings)) throw new Error(`Bad polygon at ${feature.t}`);
    return rings.map((ring: unknown) => {
      if (!Array.isArray(ring) || !ring.every(isPositionLike)) throw new Error(`Bad ring at ${feature.t}`);
      const simplified = simplifyLine(ring, 25).map(quantise);
      return simplified;
    });
  };
  if (feature.type === "Polygon") return [asPolygon(feature.coordinates)];
  if (feature.type === "MultiPolygon" && Array.isArray(feature.coordinates)) return feature.coordinates.map(asPolygon);
  throw new Error(`Unexpected perimeter geometry ${feature.type}`);
}

function linesOf(feature: FedsFeature): Line[] {
  const asLine = (points: unknown): Line => {
    if (!Array.isArray(points) || !points.every(isPositionLike)) throw new Error(`Bad line at ${feature.t}`);
    return simplifyLine(points, 25).map(quantise);
  };
  if (feature.type === "LineString") return [asLine(feature.coordinates)];
  if (feature.type === "MultiLineString" && Array.isArray(feature.coordinates)) return feature.coordinates.map(asLine);
  return [];
}

function pointsOf(feature: FedsFeature): Position[] {
  if (feature.type === "Point" && isPositionLike(feature.coordinates)) return [quantise(feature.coordinates)];
  if (feature.type === "MultiPoint" && Array.isArray(feature.coordinates)) {
    return feature.coordinates.filter(isPositionLike).map(quantise);
  }
  return [];
}

function numberOr(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

async function fireSteps(): Promise<FireStep[]> {
  const [perimeters, firelines, pixels] = await Promise.all([
    fedsFeatures("perimeter"),
    fedsFeatures("fireline"),
    fedsFeatures("newfirepix"),
  ]);
  const byLabel = <T>(features: FedsFeature[], read: (f: FedsFeature) => T[]): Map<string, T[]> => {
    const map = new Map<string, T[]>();
    for (const feature of features) map.set(feature.t, [...(map.get(feature.t) ?? []), ...read(feature)]);
    return map;
  };
  const lines = byLabel(firelines, linesOf);
  const detections = byLabel(pixels, pointsOf);

  perimeters.sort((a, b) => a.t.localeCompare(b.t));
  // One longitude for the whole fire, so passes stay exactly 12 hours apart.
  const finalRing = polygonsOf(perimeters.at(-1)!)[0]?.[0] ?? [];
  const lng = finalRing.reduce((sum, [x]) => sum + x, 0) / Math.max(finalRing.length, 1);
  const steps = perimeters.map((feature): FireStep => {
    const polygons = polygonsOf(feature);
    return {
      label: feature.t.slice(0, 16),
      pass: passTimeUtc(feature.t.slice(0, 16), lng),
      areaKm2: Math.round(numberOr(feature.properties.farea, 0) * 100) / 100,
      meanFrpMw: Math.round(numberOr(feature.properties.meanfrp, 0) * 10) / 10,
      perimeter: polygons,
      fireline: lines.get(feature.t) ?? [],
      detections: detections.get(feature.t) ?? [],
    };
  });
  // Drop the long tail once activity dies down. A single pixel that recurs for
  // weeks is a persistent hot surface, not fire spread.
  let last = steps.length - 1;
  while (last > 0 && steps[last]!.detections.length < MIN_ACTIVE_DETECTIONS) last--;
  return steps.slice(0, Math.min(steps.length, last + 2));
}

function extentOf(steps: readonly FireStep[]): Bbox {
  let west = Infinity;
  let south = Infinity;
  let east = -Infinity;
  let north = -Infinity;
  for (const polygon of steps.at(-1)?.perimeter ?? []) {
    for (const [lng, lat] of polygon[0] ?? []) {
      west = Math.min(west, lng);
      east = Math.max(east, lng);
      south = Math.min(south, lat);
      north = Math.max(north, lat);
    }
  }
  const round = (value: number): number => Math.round(value * 1000) / 1000;
  return [round(west - MARGIN), round(south - MARGIN), round(east + MARGIN), round(north + MARGIN)];
}

// Elevation ------------------------------------------------------------------

interface EncodedElevation {
  readonly data: Uint16Array;
  readonly width: number;
  readonly height: number;
  readonly offset: number;
}

async function elevationGrid(bbox: Bbox, zoom: number, cellM: number): Promise<EncodedElevation> {
  const n = 2 ** zoom;
  const tileX = (lng: number): number => ((lng + 180) / 360) * n;
  const tileY = (lat: number): number => {
    const r = (lat * Math.PI) / 180;
    return ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n;
  };
  const [west, south, east, north] = bbox;
  const x0 = Math.floor(tileX(west));
  const x1 = Math.floor(tileX(east));
  const y0 = Math.floor(tileY(north));
  const y1 = Math.floor(tileY(south));
  const tiles = new Map<string, PNG>();
  const jobs: Promise<void>[] = [];
  for (let x = x0; x <= x1; x++) {
    for (let y = y0; y <= y1; y++) {
      jobs.push(
        fetch(`${TERRARIUM}/${zoom}/${x}/${y}.png`).then(async (response) => {
          if (!response.ok) throw new Error(`Terrain tile ${x}/${y}: HTTP ${response.status}`);
          tiles.set(`${x}/${y}`, PNG.sync.read(Buffer.from(await response.arrayBuffer())));
        }),
      );
    }
  }
  await Promise.all(jobs);
  console.log(`  ${tiles.size} terrain tiles`);

  const sample = (gx: number, gy: number): number => {
    const tx = Math.floor(gx / 256);
    const ty = Math.floor(gy / 256);
    const tile = tiles.get(`${tx}/${ty}`);
    if (!tile) throw new Error(`Missing terrain tile ${tx}/${ty}`);
    const i = ((Math.floor(gy) - ty * 256) * 256 + (Math.floor(gx) - tx * 256)) * 4;
    return tile.data[i]! * 256 + tile.data[i + 1]! + tile.data[i + 2]! / 256 - 32768;
  };
  const bilinear = (gx: number, gy: number): number => {
    const fx = Math.floor(gx - 0.5);
    const fy = Math.floor(gy - 0.5);
    const tx = gx - 0.5 - fx;
    const ty = gy - 0.5 - fy;
    const top = sample(fx, fy) * (1 - tx) + sample(fx + 1, fy) * tx;
    const bottom = sample(fx, fy + 1) * (1 - tx) + sample(fx + 1, fy + 1) * tx;
    return top * (1 - ty) + bottom * ty;
  };

  const frame = new LocalFrame(bbox);
  const width = Math.round(frame.widthM / cellM);
  const height = Math.round(frame.heightM / cellM);
  const metres = new Float64Array(width * height);
  for (let row = 0; row < height; row++) {
    const lat = north - ((row + 0.5) / height) * (north - south);
    for (let col = 0; col < width; col++) {
      const lng = west + ((col + 0.5) / width) * (east - west);
      metres[row * width + col] = bilinear(tileX(lng) * 256, tileY(lat) * 256);
    }
  }
  const offset = Math.floor(metres.reduce((low, m) => Math.min(low, m), Infinity));
  const data = new Uint16Array(width * height);
  metres.forEach((m, i) => (data[i] = Math.round((m - offset) * 10)));
  return { data, width, height, offset };
}

// OpenStreetMap --------------------------------------------------------------

interface OsmElement {
  readonly type: string;
  readonly tags: Record<string, string>;
  readonly position: Position | null;
  readonly geometry: Position[];
  readonly members: Position[][];
}

function toOsmElement(value: unknown): OsmElement | null {
  if (!isRecord(value) || typeof value.type !== "string") return null;
  const tags: Record<string, string> = {};
  if (isRecord(value.tags)) {
    for (const [key, tag] of Object.entries(value.tags)) if (typeof tag === "string") tags[key] = tag;
  }
  const point = (p: unknown): Position | null =>
    isRecord(p) && typeof p.lon === "number" && typeof p.lat === "number" ? [p.lon, p.lat] : null;
  const pointsOf = (list: unknown): Position[] =>
    Array.isArray(list) ? list.map(point).filter((p): p is Position => p !== null) : [];
  const members = Array.isArray(value.members)
    ? value.members.filter((m) => isRecord(m) && m.role === "outer").map((m) => pointsOf(isRecord(m) ? m.geometry : []))
    : [];
  return {
    type: value.type,
    tags,
    position: point(value) ?? point(value.center),
    geometry: pointsOf(value.geometry),
    members,
  };
}

async function openStreetMap(bbox: Bbox): Promise<{
  places: Place[];
  roads: Line[];
  trails: Line[];
  rivers: Line[];
  lakes: Polygon[];
}> {
  const [west, south, east, north] = bbox;
  const b = `${south},${west},${north},${east}`;
  const query = `
[out:json][timeout:180];
(
  way["highway"~"^(motorway|trunk|primary|secondary)$"](${b});
  way["highway"~"^(track|path)$"]["name"](${b});
  way["waterway"~"^(river|stream)$"]["name"](${b});
  way["natural"="water"](${b});
  relation["natural"="water"](${b});
);
out tags geom;
(
  node["natural"="peak"]["name"](${b});
  node["place"~"^(town|village|hamlet)$"]["name"](${b});
  nwr["man_made"~"^(observatory|dam)$"]["name"](${b});
  nwr["waterway"="dam"]["name"](${b});
  nwr["water"="reservoir"]["name"](${b});
);
out tags center;`;
  const body = await json(OVERPASS, {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded", "User-Agent": "plumb/0.1 (snapshot script)" },
    body: `data=${encodeURIComponent(query)}`,
  });
  if (!isRecord(body) || !Array.isArray(body.elements)) throw new Error("Overpass returned no elements");
  const elements = body.elements.map(toOsmElement).filter((e): e is OsmElement => e !== null);

  const frame = new LocalFrame(bbox);
  const simplify = (line: Position[], tolerance: number): Line => simplifyLine(line, tolerance).map(quantise);
  const roads: Line[] = [];
  const trails: Line[] = [];
  const rivers: Line[] = [];
  const lakes: Polygon[] = [];
  const places = new Map<string, Place>();
  const addPlace = (place: Place): void => {
    if (frame.contains(place.position) && !places.has(place.name)) places.set(place.name, place);
  };

  for (const element of elements) {
    const { tags } = element;
    const name = tags.name;
    const elevation = Number.parseFloat(tags.ele ?? "");
    if (element.type === "way" && tags.highway && element.geometry.length > 1) {
      const major = /^(motorway|trunk|primary|secondary)$/.test(tags.highway);
      (major ? roads : trails).push(simplify(element.geometry, major ? 12 : 20));
    } else if (element.type === "way" && tags.waterway && element.geometry.length > 1) {
      rivers.push(simplify(element.geometry, 20));
    } else if (tags.natural === "water") {
      const rings = element.geometry.length > 3 ? [element.geometry] : element.members;
      for (const ring of rings) if (ringAreaKm2(frame, ring) >= MIN_LAKE_KM2) lakes.push([simplify(ring, 10)]);
    }
    if (!name || !element.position) continue;
    if (tags.natural === "peak") {
      addPlace({
        name,
        kind: "peak",
        position: quantise(element.position),
        elevation: Number.isFinite(elevation) ? elevation : null,
      });
    } else if (tags.place) {
      addPlace({ name, kind: "town", position: quantise(element.position), elevation: null });
    } else if (tags.man_made || tags.waterway === "dam") {
      addPlace({ name, kind: "landmark", position: quantise(element.position), elevation: null });
    } else if (tags.water === "reservoir") {
      addPlace({ name, kind: "water", position: quantise(element.position), elevation: null });
    }
  }
  return { places: [...places.values()], roads, trails, rivers, lakes };
}

/** Shoelace area of a ring, km². */
function ringAreaKm2(frame: LocalFrame, ring: readonly Position[]): number {
  let twice = 0;
  for (let i = 1; i < ring.length; i++) {
    const [ax, ay] = frame.toMetres(ring[i - 1]!);
    const [bx, by] = frame.toMetres(ring[i]!);
    twice += ax * by - bx * ay;
  }
  return Math.abs(twice) / 2 / 1e6;
}

// Weather --------------------------------------------------------------------

async function weatherGrid(bbox: Bbox, startMs: number, endMs: number): Promise<WeatherGrid> {
  const [west, south, east, north] = bbox;
  const step = (from: number, to: number, i: number): number =>
    Math.round((from + ((i + 0.5) / WEATHER_GRID) * (to - from)) * 1000) / 1000;
  const lngs = Array.from({ length: WEATHER_GRID }, (_, i) => step(west, east, i));
  // North first, matching the elevation and arrival grids.
  const lats = Array.from({ length: WEATHER_GRID }, (_, i) => step(north, south, i));
  const points = lats.flatMap((lat) => lngs.map((lng) => [lat, lng] as const));
  const centre = [(south + north) / 2, (west + east) / 2] as const;
  const day = (ms: number): string => new Date(ms).toISOString().slice(0, 10);
  const params = new URLSearchParams({
    latitude: [...points.map(([lat]) => lat), centre[0]].join(","),
    longitude: [...points.map(([, lng]) => lng), centre[1]].join(","),
    start_date: day(startMs),
    end_date: day(endMs),
    hourly: "wind_speed_10m,wind_direction_10m,wind_gusts_10m,temperature_2m,relative_humidity_2m",
    wind_speed_unit: "ms",
    timezone: "GMT",
  });
  const body = await json(`${OPEN_METEO}?${params}`);
  if (!Array.isArray(body) || body.length !== points.length + 1) throw new Error("Open-Meteo: unexpected response");

  const series = (location: unknown, key: string): number[] => {
    if (!isRecord(location) || !isRecord(location.hourly)) throw new Error("Open-Meteo: missing hourly data");
    const values = location.hourly[key];
    if (!Array.isArray(values)) throw new Error(`Open-Meteo: missing ${key}`);
    return values.map((v) => (typeof v === "number" ? v : Number.NaN));
  };
  const first = body[0];
  const times = isRecord(first) && isRecord(first.hourly) && Array.isArray(first.hourly.time) ? first.hourly.time : [];
  const start = Date.parse(`${String(times[0])}Z`);
  const hours = times.length;
  const u = new Array<number>(hours * points.length);
  const v = new Array<number>(hours * points.length);
  points.forEach((_, p) => {
    const speed = series(body[p], "wind_speed_10m");
    const direction = series(body[p], "wind_direction_10m");
    for (let h = 0; h < hours; h++) {
      // Meteorological direction is where the wind comes *from*.
      const rad = ((direction[h] ?? 0) * Math.PI) / 180;
      const s = speed[h] ?? 0;
      u[h * points.length + p] = Math.round(-s * Math.sin(rad) * 10) / 10;
      v[h * points.length + p] = Math.round(-s * Math.cos(rad) * 10) / 10;
    }
  });
  const round = (values: number[]): number[] => values.map((x) => Math.round(x * 10) / 10);
  const centreData = body[points.length];
  return {
    start,
    hours,
    lngs,
    lats,
    u,
    v,
    temperatureC: round(series(centreData, "temperature_2m")),
    humidityPct: round(series(centreData, "relative_humidity_2m")),
    gustMs: round(series(centreData, "wind_gusts_10m")),
  };
}

// Burn severity --------------------------------------------------------------

interface BandAsset {
  readonly href: string;
  /**
   * Reflectance per stored unit. The STAC record also lists an offset of −0.1,
   * but these harmonised items already have it applied to the pixels (their
   * values match the baseline 02.14 processing), so it is not applied again.
   */
  readonly scale: number;
  readonly pixel: number;
  readonly originX: number;
  readonly originY: number;
  readonly width: number;
  readonly height: number;
}

interface Scene {
  readonly id: string;
  /** MGRS tile, such as `MGRS-11SLT`. */
  readonly tile: string;
  readonly time: number;
  readonly cloudPct: number;
  readonly epsg: number;
  readonly nir: BandAsset;
  readonly swir2: BandAsset;
  readonly scl: BandAsset;
}

/** One satellite overpass: a scene for every MGRS tile over the box. */
interface Pass {
  readonly day: string;
  readonly scenes: readonly Scene[];
}

function bandAsset(assets: Record<string, unknown>, key: string, id: string): BandAsset {
  const asset = assets[key];
  if (!isRecord(asset) || typeof asset.href !== "string") throw new Error(`${id}: no ${key} asset`);
  const transform = asset["proj:transform"];
  const shape = asset["proj:shape"];
  const bands = asset["raster:bands"];
  const band = Array.isArray(bands) && isRecord(bands[0]) ? bands[0] : {};
  if (!Array.isArray(transform) || !transform.every((n) => typeof n === "number") || transform.length < 6) {
    throw new Error(`${id}: ${key} has no projection transform`);
  }
  if (!Array.isArray(shape) || typeof shape[0] !== "number" || typeof shape[1] !== "number") {
    throw new Error(`${id}: ${key} has no shape`);
  }
  const [pixel, , originX, , negativePixel, originY] = transform;
  if (pixel === undefined || originX === undefined || originY === undefined || negativePixel !== -pixel) {
    throw new Error(`${id}: ${key} is not a north-up square grid`);
  }
  return {
    href: asset.href,
    scale: numberOr(band.scale, 1),
    pixel,
    originX,
    originY,
    width: shape[1],
    height: shape[0],
  };
}

function toScene(feature: unknown): Scene | null {
  if (!isRecord(feature) || typeof feature.id !== "string" || !isRecord(feature.properties)) return null;
  const { id, properties } = feature;
  // Earth Search holds two processings of 2020; only the reprocessed one is
  // harmonised (baseline 05.00, reflectance offset applied), so dates compare.
  if (properties["earthsearch:boa_offset_applied"] !== true) return null;
  const { datetime } = properties;
  const tile = properties["grid:code"];
  const cloud = properties["eo:cloud_cover"];
  const epsg = properties["proj:epsg"];
  if (typeof datetime !== "string" || typeof tile !== "string" || typeof cloud !== "number") return null;
  if (typeof epsg !== "number" || !isRecord(feature.assets)) return null;
  return {
    id,
    tile,
    time: Date.parse(datetime),
    cloudPct: cloud,
    epsg,
    nir: bandAsset(feature.assets, "nir", id),
    swir2: bandAsset(feature.assets, "swir22", id),
    scl: bandAsset(feature.assets, "scl", id),
  };
}

/**
 * Up to `PASSES_PER_SIDE` passes in `window` that cover every tile seen there,
 * each tile under `MAX_SCENE_CLOUD_PCT`, nearest the fire first: the latest
 * before it, or the earliest after.
 */
async function choosePasses(bbox: Bbox, window: string, prefer: "latest" | "earliest"): Promise<Pass[]> {
  const body = await json(EARTH_SEARCH, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ collections: ["sentinel-2-l2a"], bbox, datetime: window, limit: 500 }),
  });
  if (!isRecord(body) || !Array.isArray(body.features)) throw new Error("Earth Search returned no features");
  // Earth Search always links a next page, so compare counts instead.
  if (typeof body.numberMatched !== "number" || body.numberMatched > body.features.length) {
    throw new Error(`Earth Search has more than one page for ${window}; narrow the window`);
  }
  const scenes = body.features.map(toScene).filter((scene): scene is Scene => scene !== null);
  const tiles = new Set(scenes.map((scene) => scene.tile));
  const byDay = new Map<string, Scene[]>();
  for (const scene of scenes) {
    const day = new Date(scene.time).toISOString().slice(0, 10);
    byDay.set(day, [...(byDay.get(day) ?? []), scene]);
  }
  const days = [...byDay.keys()].sort();
  if (prefer === "latest") days.reverse();
  const passes = days
    .map((day): Pass => ({ day, scenes: byDay.get(day)!.sort((a, b) => a.tile.localeCompare(b.tile)) }))
    .filter(
      (pass) =>
        [...tiles].every((tile) => pass.scenes.some((scene) => scene.tile === tile)) &&
        pass.scenes.every((scene) => scene.cloudPct <= MAX_SCENE_CLOUD_PCT),
    )
    .slice(0, PASSES_PER_SIDE);
  if (passes.length === 0) throw new Error(`No clear Sentinel-2 pass covers the fire in ${window}`);
  return passes;
}

interface PixelWindow {
  readonly x0: number;
  readonly y0: number;
  readonly x1: number;
  readonly y1: number;
}

/** The pixels of `asset` covering `bbox`, padded by two pixels and clipped to the tile. */
function windowOver(
  asset: BandAsset,
  bbox: Bbox,
  project: (position: Position) => [number, number],
): PixelWindow | null {
  const [west, south, east, north] = bbox;
  const edge = Array.from({ length: 9 }, (_, i) => i / 8);
  const corners = edge.flatMap((t): Position[] => {
    const lng = west + t * (east - west);
    const lat = south + t * (north - south);
    return [
      [lng, south],
      [lng, north],
      [west, lat],
      [east, lat],
    ];
  });
  const xs = corners.map((corner) => project(corner)[0]);
  const ys = corners.map((corner) => project(corner)[1]);
  const clip = (value: number, max: number): number => Math.min(Math.max(value, 0), max);
  const window = {
    x0: clip(Math.floor((Math.min(...xs) - asset.originX) / asset.pixel) - 2, asset.width),
    x1: clip(Math.ceil((Math.max(...xs) - asset.originX) / asset.pixel) + 2, asset.width),
    y0: clip(Math.floor((asset.originY - Math.max(...ys)) / asset.pixel) - 2, asset.height),
    y1: clip(Math.ceil((asset.originY - Math.min(...ys)) / asset.pixel) + 2, asset.height),
  };
  return window.x1 > window.x0 && window.y1 > window.y0 ? window : null;
}

/** Reads one band window from a COG, cached like `json` so reruns stay offline. */
async function readBand(asset: BandAsset, window: PixelWindow): Promise<Uint16Array> {
  const key = createHash("sha256")
    .update(`${asset.href}#${window.x0},${window.y0},${window.x1},${window.y1}`)
    .digest("hex")
    .slice(0, 24);
  const cached = new URL(`${key}.u16`, CACHE);
  try {
    const bytes = await readFile(cached);
    return new Uint16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 2);
  } catch (error) {
    if (!(error instanceof Error && "code" in error && error.code === "ENOENT")) throw error;
  }
  const image = await (await fromUrl(asset.href)).getImage(0);
  if (image.getWidth() !== asset.width) throw new Error(`${asset.href}: size differs from its STAC record`);
  const raster = await image.readRasters({
    window: [window.x0, window.y0, window.x1, window.y1],
    samples: [0],
    interleave: true,
  });
  const values = raster instanceof Uint16Array ? raster : Uint16Array.from(raster);
  await mkdir(CACHE, { recursive: true });
  await writeFile(cached, new Uint8Array(values.buffer, values.byteOffset, values.byteLength));
  return values;
}

/**
 * NBR per 20 m pixel over `window`, taking each pixel from the first scene in
 * `scenes` that sees clear ground there. B08 (10 m) is averaged 2×2 onto the
 * B12 grid. Pixels no scene sees clearly stay `NaN`. Scenes that contribute
 * are added to `used`.
 */
async function compositeNbr(scenes: readonly Scene[], window: PixelWindow, used: Set<Scene>): Promise<Float32Array> {
  const width = window.x1 - window.x0;
  const height = window.y1 - window.y0;
  const composite = new Float32Array(width * height).fill(Number.NaN);
  const nirWindow = { x0: window.x0 * 2, y0: window.y0 * 2, x1: window.x1 * 2, y1: window.y1 * 2 };
  const stride = width * 2;
  for (const scene of scenes) {
    if (!composite.some(Number.isNaN)) break;
    // One band at a time: each COG read already fans out into many range requests.
    const scl = await readBand(scene.scl, window);
    const swir2 = await readBand(scene.swir2, window);
    const nir = await readBand(scene.nir, nirWindow);
    let filled = 0;
    for (let row = 0; row < height; row++) {
      for (let col = 0; col < width; col++) {
        const i = row * width + col;
        if (!Number.isNaN(composite[i]!) || SCL_MASKED.has(scl[i]!) || swir2[i] === 0) continue;
        const n = row * 2 * stride + col * 2;
        const parts = [nir[n]!, nir[n + 1]!, nir[n + stride]!, nir[n + stride + 1]!];
        if (parts.includes(0)) continue;
        const value = nbr(
          ((parts[0]! + parts[1]! + parts[2]! + parts[3]!) / 4) * scene.nir.scale,
          swir2[i]! * scene.swir2.scale,
        );
        if (Number.isNaN(value)) continue;
        composite[i] = value;
        filled++;
      }
    }
    console.log(`    ${scene.id}: ${((filled / composite.length) * 100).toFixed(1)}% of the tile window`);
    if (filled > 0) used.add(scene);
  }
  return composite;
}

/** Adds one MGRS tile's dNBR, at 20 m, to the grid. */
async function accumulateTile(
  target: GridAccumulator,
  before: readonly Scene[],
  after: readonly Scene[],
  used: Set<Scene>,
): Promise<void> {
  const all = [...before, ...after];
  const first = all[0]!;
  if (all.some((scene) => scene.epsg !== first.epsg) || first.epsg < 32601 || first.epsg > 32660) {
    throw new Error(`${first.tile}: expected one northern UTM zone`);
  }
  const grid = first.swir2;
  for (const scene of all) {
    for (const asset of [scene.swir2, scene.scl]) {
      if (asset.pixel !== grid.pixel || asset.originX !== grid.originX || asset.originY !== grid.originY) {
        throw new Error(`${scene.id}: 20 m bands do not share one grid`);
      }
    }
    if (scene.nir.pixel * 2 !== grid.pixel) throw new Error(`${scene.id}: NIR is not at twice the SWIR resolution`);
  }
  const toUtm = proj4("EPSG:4326", `+proj=utm +zone=${first.epsg - 32600} +datum=WGS84 +units=m +no_defs`);
  const project = ([lng, lat]: Position): [number, number] => {
    const [x, y] = toUtm.forward([lng, lat]);
    return [x!, y!];
  };
  const window = windowOver(grid, target.bbox, project);
  if (!window) return;
  const nbrBefore = await compositeNbr(before, window, used);
  const nbrAfter = await compositeNbr(after, window, used);
  const values = new Float32Array(nbrBefore.length);
  for (let i = 0; i < values.length; i++) values[i] = nbrBefore[i]! - nbrAfter[i]!;
  const raster: ProjectedRaster = {
    originX: grid.originX + window.x0 * grid.pixel,
    originY: grid.originY - window.y0 * grid.pixel,
    pixel: grid.pixel,
    width: window.x1 - window.x0,
    height: window.y1 - window.y0,
    values,
  };
  accumulateRaster(target, raster, project);
}

interface SeverityResult {
  readonly grid: Omit<BurnSeverityGrid, "file">;
  readonly data: Int8Array;
}

async function burnSeverity(bbox: Bbox, width: number, height: number): Promise<SeverityResult> {
  const [before, after] = await Promise.all([
    choosePasses(bbox, BEFORE_WINDOW, "latest"),
    choosePasses(bbox, AFTER_WINDOW, "earliest"),
  ]);
  console.log(
    `  before ${before.map((pass) => pass.day).join(", ")}; after ${after.map((pass) => pass.day).join(", ")}`,
  );
  const target = createAccumulator(bbox, width, height);
  const used = new Set<Scene>();
  for (const scene of before[0]!.scenes) {
    const ofTile = (passes: readonly Pass[]): Scene[] =>
      passes.flatMap((pass) => pass.scenes.filter((other) => other.tile === scene.tile));
    console.log(`  ${scene.tile}`);
    await accumulateTile(target, ofTile(before), ofTile(after), used);
  }
  const means = accumulatedMeans(target);
  const missing = means.reduce((sum, value) => sum + (Number.isNaN(value) ? 1 : 0), 0);
  console.log(`  ${((missing / means.length) * 100).toFixed(2)}% of cells have no clear pair`);
  const contributing = (passes: readonly Pass[]): Pass[] =>
    passes.filter((pass) => pass.scenes.some((scene) => used.has(scene)));
  const instants = (passes: readonly Pass[]): number[] =>
    contributing(passes).map((pass) => Math.min(...pass.scenes.map((scene) => scene.time)));
  return {
    grid: {
      bbox,
      width,
      height,
      scale: SEVERITY_SCALE,
      noData: SEVERITY_NO_DATA,
      before: instants(before),
      after: instants(after),
      scenes: [...before, ...after].flatMap((pass) =>
        pass.scenes.filter((scene) => used.has(scene)).map((scene) => scene.id),
      ),
    },
    data: encodeDnbr(means),
  };
}

// Claims ---------------------------------------------------------------------

function claims(places: readonly Place[], lastPass: number): Claim[] {
  const dam = places.find((p) => p.name === "Cogswell Dam") ?? places.find((p) => /cogswell/i.test(p.name));
  if (!dam) throw new Error("Cogswell Dam missing from OpenStreetMap results");
  const observatory = places.find((p) => p.name === "Mount Wilson Observatory");
  if (!observatory) throw new Error("Mount Wilson Observatory missing from OpenStreetMap results");
  const acres = (value: number): number => Math.round(value * KM2_PER_ACRE * 100) / 100;
  return [
    {
      id: "reported-start",
      text: "Fire reported at 12:21 p.m. near Cogswell Reservoir and Dam",
      time: Date.parse(`2020-09-06T12:21:00${PDT}`),
      position: dam.position,
      areaKm2: null,
      distanceM: null,
      source: SCE_START,
    },
    {
      id: "day-one-size",
      text: "At least 1,800 acres burned as of 6:30 p.m.",
      time: Date.parse(`2020-09-06T18:30:00${PDT}`),
      position: null,
      areaKm2: acres(1_800),
      distanceM: null,
      source: CNS_DAY_ONE,
    },
    {
      id: "sep-22-size",
      text: "Size listed at 112,053 acres on Tuesday",
      time: Date.parse(`2020-09-22T12:00:00${PDT}`),
      position: null,
      areaKm2: acres(112_053),
      distanceM: null,
      source: CNS_SEP_23,
    },
    {
      id: "sep-23-size",
      text: "Size increased to 113,307 acres",
      time: Date.parse(`2020-09-23T12:00:00${PDT}`),
      position: null,
      areaKm2: acres(113_307),
      distanceM: null,
      source: CNS_SEP_23,
    },
    {
      id: "final-size",
      text: "The Bobcat Fire burned 115,796 acres",
      time: lastPass,
      position: null,
      areaKm2: acres(115_796),
      distanceM: null,
      source: CBS_FINAL,
    },
    {
      id: "observatory-500ft",
      text: "Fire within 500 feet of Mount Wilson Observatory",
      // "Shortly after noon" on Tuesday 15 September.
      time: Date.parse(`2020-09-15T12:15:00${PDT}`),
      position: observatory.position,
      areaKm2: null,
      distanceM: Math.round(500 * 0.3048),
      source: NBC_OBSERVATORY,
    },
  ];
}

// Main -----------------------------------------------------------------------

console.log("FEDS fire steps…");
const steps = await fireSteps();
const bbox = extentOf(steps);
console.log(`  ${steps.length} steps, ${steps[0]?.label} → ${steps.at(-1)?.label}, bbox ${bbox.join(", ")}`);

console.log("Elevation…");
const contextBbox: Bbox = [
  bbox[0] - CONTEXT_MARGIN,
  bbox[1] - CONTEXT_MARGIN,
  bbox[2] + CONTEXT_MARGIN,
  bbox[3] + CONTEXT_MARGIN,
];
const elevation = await elevationGrid(bbox, ELEVATION_ZOOM, ELEVATION_CELL_M);
const context = await elevationGrid(contextBbox, CONTEXT_ZOOM, CONTEXT_CELL_M);
console.log(`  ${elevation.width}×${elevation.height} cells, context ${context.width}×${context.height}`);
const gridOf = (file: string, grid: EncodedElevation, extent: Bbox): ElevationGrid => ({
  file,
  bbox: extent,
  width: grid.width,
  height: grid.height,
  scale: 0.1,
  offset: grid.offset,
});

console.log("Burn severity…");
const severity = await burnSeverity(bbox, elevation.width, elevation.height);

console.log("OpenStreetMap…");
const osm = await openStreetMap(bbox);
console.log(
  `  ${osm.places.length} places, ${osm.roads.length} roads, ${osm.trails.length} trails, ${osm.rivers.length} rivers, ${osm.lakes.length} lakes`,
);

console.log("Weather…");
const firstPass = steps[0]!.pass;
const lastPass = steps.at(-1)!.pass;
const weather = await weatherGrid(bbox, firstPass - 86_400_000, lastPass + 86_400_000);
console.log(`  ${weather.hours} hours × ${weather.lngs.length * weather.lats.length} points`);

const incident: IncidentFile = {
  id: "bobcat-2020",
  name: "Bobcat Fire",
  place: "Angeles National Forest, California",
  timeZone: "America/Los_Angeles",
  bbox,
  elevation: gridOf("elevation.bin", elevation, bbox),
  contextElevation: gridOf("elevation-context.bin", context, contextBbox),
  burnSeverity: { file: "burn-severity.bin", ...severity.grid },
  steps,
  claims: claims(osm.places, lastPass),
  ...osm,
  weather,
  sources: Object.values(SOURCES),
};

await mkdir(OUTPUT, { recursive: true });
await writeFile(new URL("incident.json", OUTPUT), JSON.stringify(incident));
// Typed arrays are little-endian on every platform browsers run on.
await writeFile(new URL("elevation.bin", OUTPUT), new Uint8Array(elevation.data.buffer));
await writeFile(new URL("elevation-context.bin", OUTPUT), new Uint8Array(context.data.buffer));
await writeFile(new URL("burn-severity.bin", OUTPUT), new Uint8Array(severity.data.buffer));
console.log(`Wrote ${new URL("incident.json", OUTPUT).pathname}`);
