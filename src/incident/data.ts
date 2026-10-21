/**
 * The incident file: everything Plumb knows about one wildfire, snapshotted from
 * public sources by `scripts/fetch-incident.ts` so every finding is reproducible.
 *
 * Coordinates are `[lng, lat]` in WGS84 degrees. Times are epoch milliseconds (UTC).
 */

export type Position = readonly [lng: number, lat: number];
/** Outer ring first, then holes. Rings are closed (first point repeated last). */
export type Polygon = readonly (readonly Position[])[];
export type Line = readonly Position[];
export type Bbox = readonly [west: number, south: number, east: number, north: number];

/** One satellite observation step from NASA's Fire Event Data Suite (FEDS). */
export interface FireStep {
  /** FEDS label: a local *solar* half-day, `00:00` = night pass, `12:00` = day pass. */
  readonly label: string;
  /** Estimated satellite overpass for this step (±1 h; see `passTimeUtc`). */
  readonly pass: number;
  /** Area inside the cumulative satellite perimeter, km². */
  readonly areaKm2: number;
  /** Mean fire radiative power of this step's active pixels, MW. */
  readonly meanFrpMw: number;
  readonly perimeter: readonly Polygon[];
  /** The actively burning part of the perimeter. */
  readonly fireline: readonly Line[];
  /** Centres of VIIRS pixels that first detected fire in this step. */
  readonly detections: readonly Position[];
}

export type PlaceKind = "peak" | "town" | "landmark" | "water";

export interface Place {
  readonly name: string;
  readonly kind: PlaceKind;
  readonly position: Position;
  /** Metres above sea level, when OpenStreetMap records it. */
  readonly elevation: number | null;
}

/** Hourly reanalysis weather on a regular lng/lat grid. */
export interface WeatherGrid {
  readonly start: number;
  readonly hours: number;
  readonly lngs: readonly number[];
  readonly lats: readonly number[];
  /** Eastward wind, m/s, indexed `[hour][lat][lng]` flattened. */
  readonly u: readonly number[];
  /** Northward wind, m/s, same layout as `u`. */
  readonly v: readonly number[];
  /** At the grid centre, per hour. */
  readonly temperatureC: readonly number[];
  readonly humidityPct: readonly number[];
  readonly gustMs: readonly number[];
}

/** Something someone said happened, to test against the observations. */
export interface Claim {
  readonly id: string;
  readonly text: string;
  readonly time: number;
  readonly position: Position | null;
  /** Area claimed, km², for acreage statements. */
  readonly areaKm2: number | null;
  /** For "the fire came within X of here": the claimed gap, metres. */
  readonly distanceM: number | null;
  readonly source: Source;
}

export interface Source {
  readonly name: string;
  readonly url: string;
  readonly licence?: string;
}

export interface ElevationGrid {
  /** Path relative to the incident file. Little-endian Uint16, row 0 = north. */
  readonly file: string;
  readonly bbox: Bbox;
  readonly width: number;
  readonly height: number;
  /** Metres per stored unit. */
  readonly scale: number;
  /** Metres added after scaling, so the deepest point stores as 0. */
  readonly offset: number;
}

/** dNBR from a Sentinel-2 pair, on the same lng/lat grid as `elevation`. */
export interface BurnSeverityGrid {
  /** Path relative to the incident file. Int8, row 0 = north. */
  readonly file: string;
  readonly bbox: Bbox;
  readonly width: number;
  readonly height: number;
  /** dNBR per stored unit. */
  readonly scale: number;
  /** Stored value for cells masked in either scene. */
  readonly noData: number;
  /**
   * Sentinel-2 passes composited before and after the fire, nearest the fire
   * first. Each pixel comes from the first pass that saw clear ground there.
   */
  readonly before: readonly number[];
  readonly after: readonly number[];
  /** STAC item ids the grid was built from. */
  readonly scenes: readonly string[];
}

export interface IncidentFile {
  readonly id: string;
  readonly name: string;
  readonly place: string;
  readonly timeZone: string;
  readonly bbox: Bbox;
  readonly elevation: ElevationGrid;
  /** Coarser terrain around `bbox`, for the horizon. */
  readonly contextElevation: ElevationGrid;
  /** The fire's final outcome, independent of the playhead. */
  readonly burnSeverity: BurnSeverityGrid;
  readonly steps: readonly FireStep[];
  readonly claims: readonly Claim[];
  readonly places: readonly Place[];
  readonly roads: readonly Line[];
  readonly trails: readonly Line[];
  readonly rivers: readonly Line[];
  readonly lakes: readonly Polygon[];
  readonly weather: WeatherGrid;
  readonly sources: readonly Source[];
}

const HOUR_MS = 3_600_000;
/** VIIRS (Suomi NPP, NOAA-20) cross mid-latitudes near 01:30 and 13:30 local solar time. */
const PASS_OFFSET_H = 1.5;

/**
 * FEDS buckets detections by local *solar* hour (`longitude / 15` from UTC), not by
 * time zone, labelling night passes `00:00` and day passes `12:00`. This turns a
 * label back into an approximate overpass instant at the given longitude.
 */
export function passTimeUtc(label: string, lng: number): number {
  const solarMidnightAsUtc = Date.parse(`${label}Z`);
  if (Number.isNaN(solarMidnightAsUtc)) throw new Error(`Unreadable FEDS time step "${label}"`);
  return solarMidnightAsUtc + (PASS_OFFSET_H - lng / 15) * HOUR_MS;
}

// Validation -----------------------------------------------------------------

type Guard<T> = (value: unknown) => value is T;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const isNumber: Guard<number> = (value): value is number => typeof value === "number" && Number.isFinite(value);
const isString: Guard<string> = (value): value is string => typeof value === "string";

function arrayOf<T>(guard: Guard<T>): Guard<readonly T[]> {
  return (value): value is readonly T[] => Array.isArray(value) && value.every(guard);
}

const isPosition: Guard<Position> = (value): value is Position =>
  Array.isArray(value) && value.length === 2 && isNumber(value[0]) && isNumber(value[1]);
const isLine = arrayOf(isPosition);
const isPolygon = arrayOf(isLine);
const isNumbers = arrayOf(isNumber);

function isSource(value: unknown): value is Source {
  return (
    isRecord(value) &&
    isString(value.name) &&
    isString(value.url) &&
    (value.licence === undefined || isString(value.licence))
  );
}

function isStep(value: unknown): value is FireStep {
  return (
    isRecord(value) &&
    isString(value.label) &&
    isNumber(value.pass) &&
    isNumber(value.areaKm2) &&
    isNumber(value.meanFrpMw) &&
    arrayOf(isPolygon)(value.perimeter) &&
    arrayOf(isLine)(value.fireline) &&
    arrayOf(isPosition)(value.detections)
  );
}

const PLACE_KINDS: readonly string[] = ["peak", "town", "landmark", "water"] satisfies readonly PlaceKind[];

function isPlace(value: unknown): value is Place {
  return (
    isRecord(value) &&
    isString(value.name) &&
    isString(value.kind) &&
    PLACE_KINDS.includes(value.kind) &&
    isPosition(value.position) &&
    (value.elevation === null || isNumber(value.elevation))
  );
}

function isClaim(value: unknown): value is Claim {
  return (
    isRecord(value) &&
    isString(value.id) &&
    isString(value.text) &&
    isNumber(value.time) &&
    (value.position === null || isPosition(value.position)) &&
    (value.areaKm2 === null || isNumber(value.areaKm2)) &&
    (value.distanceM === null || isNumber(value.distanceM)) &&
    isSource(value.source)
  );
}

function isWeather(value: unknown): value is WeatherGrid {
  if (
    !isRecord(value) ||
    !isNumber(value.start) ||
    !isNumber(value.hours) ||
    !isNumbers(value.lngs) ||
    !isNumbers(value.lats) ||
    !isNumbers(value.u) ||
    !isNumbers(value.v) ||
    !isNumbers(value.temperatureC) ||
    !isNumbers(value.humidityPct) ||
    !isNumbers(value.gustMs)
  ) {
    return false;
  }
  const cells = value.hours * value.lngs.length * value.lats.length;
  return (
    value.u.length === cells &&
    value.v.length === cells &&
    value.temperatureC.length === value.hours &&
    value.humidityPct.length === value.hours &&
    value.gustMs.length === value.hours
  );
}

function isElevation(value: unknown): value is ElevationGrid {
  return (
    isRecord(value) &&
    isString(value.file) &&
    isBbox(value.bbox) &&
    isNumber(value.width) &&
    isNumber(value.height) &&
    isNumber(value.scale) &&
    isNumber(value.offset)
  );
}

function isBurnSeverity(value: unknown): value is BurnSeverityGrid {
  return (
    isRecord(value) &&
    isString(value.file) &&
    isBbox(value.bbox) &&
    isNumber(value.width) &&
    isNumber(value.height) &&
    isNumber(value.scale) &&
    isNumber(value.noData) &&
    isNumbers(value.before) &&
    isNumbers(value.after) &&
    value.before.length > 0 &&
    value.after.length > 0 &&
    Math.max(...value.before) < Math.min(...value.after) &&
    arrayOf(isString)(value.scenes)
  );
}

function isBbox(value: unknown): value is Bbox {
  return isNumbers(value) && value.length === 4;
}

/** Checks the shape of a parsed incident file, naming the first field that is wrong. */
export function parseIncident(value: unknown): IncidentFile {
  if (!isRecord(value)) throw new Error("Incident file is not an object");
  const field = <T>(name: string, guard: Guard<T>): T => {
    const entry = value[name];
    if (!guard(entry)) throw new Error(`Incident file has a malformed "${name}"`);
    return entry;
  };
  const steps = field("steps", arrayOf(isStep));
  if (steps.length === 0) throw new Error("Incident file has no fire steps");
  return {
    id: field("id", isString),
    name: field("name", isString),
    place: field("place", isString),
    timeZone: field("timeZone", isString),
    bbox: field("bbox", isBbox),
    elevation: field("elevation", isElevation),
    contextElevation: field("contextElevation", isElevation),
    burnSeverity: field("burnSeverity", isBurnSeverity),
    steps,
    claims: field("claims", arrayOf(isClaim)),
    places: field("places", arrayOf(isPlace)),
    roads: field("roads", arrayOf(isLine)),
    trails: field("trails", arrayOf(isLine)),
    rivers: field("rivers", arrayOf(isLine)),
    lakes: field("lakes", arrayOf(isPolygon)),
    weather: field("weather", isWeather),
    sources: field("sources", arrayOf(isSource)),
  };
}
