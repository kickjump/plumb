import { NEVER, rasterizeArrival } from "./arrival.ts";
import type { Bbox, BurnSeverityGrid, Polygon, Position } from "./data.ts";
import { LocalFrame } from "./geometry.ts";

/**
 * Burn severity from the differenced Normalized Burn Ratio (dNBR): healthy
 * plants reflect near-infrared and absorb shortwave infrared, and burnt ground
 * does the opposite, so the ratio drops where fire took the vegetation.
 */

/** NBR = (NIR − SWIR2) / (NIR + SWIR2), from surface reflectances. `NaN` when undefined. */
export function nbr(nir: number, swir2: number): number {
  const sum = nir + swir2;
  return sum > 0 && nir >= 0 && swir2 >= 0 ? (nir - swir2) / sum : Number.NaN;
}

export interface Reflectance {
  /** Sentinel-2 B08, near-infrared (842 nm). */
  readonly nir: number;
  /** Sentinel-2 B12, shortwave infrared (2190 nm). */
  readonly swir2: number;
}

/** dNBR = NBR before − NBR after. Positive where vegetation was lost. */
export function dnbr(before: Reflectance, after: Reflectance): number {
  return nbr(before.nir, before.swir2) - nbr(after.nir, after.swir2);
}

export type SeverityClass = "unburned" | "low" | "moderate-low" | "moderate-high" | "high";

/**
 * USGS FIREMON thresholds (Key and Benson 2006), lowest first. Each class
 * starts at `min`. Enhanced regrowth (below −0.1) counts as unburned here.
 */
export const SEVERITY_CLASSES = [
  { id: "unburned", name: "Unburned", min: -Infinity, colour: [0x6f, 0x9a, 0x5a] },
  { id: "low", name: "Low", min: 0.1, colour: [0xf2, 0xd3, 0x5b] },
  { id: "moderate-low", name: "Moderate-low", min: 0.27, colour: [0xf0, 0x92, 0x3a] },
  { id: "moderate-high", name: "Moderate-high", min: 0.44, colour: [0xd4, 0x43, 0x2c] },
  { id: "high", name: "High", min: 0.66, colour: [0x6e, 0x1f, 0x5c] },
] as const satisfies readonly {
  id: SeverityClass;
  name: string;
  min: number;
  colour: readonly [number, number, number];
}[];

export type SeverityClassInfo = (typeof SEVERITY_CLASSES)[number];

/** The USGS class for a dNBR value, or `null` for no data. */
export function severityClass(value: number): SeverityClassInfo | null {
  if (Number.isNaN(value)) return null;
  return SEVERITY_CLASSES.findLast((entry) => value >= entry.min) ?? SEVERITY_CLASSES[0];
}

// Resampling -----------------------------------------------------------------

/** A north-up raster in a projected CRS (metres), with `NaN` for no data. */
export interface ProjectedRaster {
  /** Projected x and y of the raster's top-left corner. */
  readonly originX: number;
  readonly originY: number;
  /** Pixel size, metres. */
  readonly pixel: number;
  readonly width: number;
  readonly height: number;
  readonly values: Float32Array;
}

/** Running per-cell means over a lng/lat grid, so overlapping rasters merge. */
export interface GridAccumulator {
  readonly bbox: Bbox;
  readonly width: number;
  readonly height: number;
  readonly sums: Float64Array;
  readonly counts: Uint32Array;
}

export function createAccumulator(bbox: Bbox, width: number, height: number): GridAccumulator {
  return { bbox, width, height, sums: new Float64Array(width * height), counts: new Uint32Array(width * height) };
}

/**
 * Box-resamples a projected raster onto the lng/lat grid (row 0 = north): each
 * cell averages the valid pixels whose centres fall inside the cell's ground
 * footprint, or takes the nearest pixel when the cell is smaller than one.
 *
 * The footprint is an axis-aligned square in the projected CRS around the cell
 * centre. UTM grid north differs from true north by under a degree here, which
 * shifts a 40 m footprint's corners by well under a pixel.
 */
export function accumulateRaster(
  target: GridAccumulator,
  raster: ProjectedRaster,
  project: (position: Position) => readonly [x: number, y: number],
): void {
  const { bbox, width, height, sums, counts } = target;
  const [west, south, east, north] = bbox;
  const frame = new LocalFrame(bbox);
  const halfX = frame.widthM / width / 2;
  const halfY = frame.heightM / height / 2;
  const { originX, originY, pixel } = raster;
  const add = (cell: number, col: number, row: number): boolean => {
    if (col < 0 || row < 0 || col >= raster.width || row >= raster.height) return false;
    const value = raster.values[row * raster.width + col]!;
    if (Number.isNaN(value)) return false;
    sums[cell] = sums[cell]! + value;
    counts[cell] = counts[cell]! + 1;
    return true;
  };
  for (let row = 0; row < height; row++) {
    const lat = north - ((row + 0.5) / height) * (north - south);
    for (let col = 0; col < width; col++) {
      const lng = west + ((col + 0.5) / width) * (east - west);
      const [x, y] = project([lng, lat]);
      // Pixel c's centre is originX + (c + 0.5) · pixel; keep those in [x − half, x + half).
      const c0 = Math.ceil((x - halfX - originX) / pixel - 0.5);
      const c1 = Math.ceil((x + halfX - originX) / pixel - 0.5) - 1;
      const r0 = Math.ceil((originY - (y + halfY)) / pixel - 0.5);
      const r1 = Math.ceil((originY - (y - halfY)) / pixel - 0.5) - 1;
      const cell = row * width + col;
      if (c1 < c0 || r1 < r0) {
        add(cell, Math.floor((x - originX) / pixel), Math.floor((originY - y) / pixel));
        continue;
      }
      for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) add(cell, c, r);
    }
  }
}

/** Per-cell means, `NaN` where no raster had valid data. */
export function accumulatedMeans(target: GridAccumulator): Float32Array {
  const means = new Float32Array(target.sums.length);
  for (let i = 0; i < means.length; i++) {
    const count = target.counts[i]!;
    means[i] = count === 0 ? Number.NaN : target.sums[i]! / count;
  }
  return means;
}

// Storage --------------------------------------------------------------------

/** Stored value meaning "no data" in the Int8 grid. */
export const SEVERITY_NO_DATA = -128;
/** dNBR per stored unit. ±1.27 spans every class; higher values are all "high". */
export const SEVERITY_SCALE = 0.01;

/** Quantises dNBR to Int8 at `SEVERITY_SCALE`, clamping into ±1.27. */
export function encodeDnbr(values: Float32Array): Int8Array {
  const encoded = new Int8Array(values.length);
  for (let i = 0; i < values.length; i++) {
    const value = values[i]!;
    encoded[i] = Number.isNaN(value)
      ? SEVERITY_NO_DATA
      : Math.min(Math.max(Math.round(value / SEVERITY_SCALE), -127), 127);
  }
  return encoded;
}

/** dNBR on the incident's lng/lat grid, row 0 at the north edge, `NaN` for no data. */
export class SeverityField {
  readonly bbox: Bbox;
  readonly width: number;
  readonly height: number;
  readonly dnbr: Float32Array;
  readonly frame: LocalFrame;

  // Plain fields, not parameter properties: the fetch script runs under Node's type stripping.
  constructor(bbox: Bbox, width: number, height: number, dnbr: Float32Array) {
    if (dnbr.length !== width * height) throw new Error("Severity grid size does not match its values");
    this.bbox = bbox;
    this.width = width;
    this.height = height;
    this.dnbr = dnbr;
    this.frame = new LocalFrame(bbox);
  }

  static decode(grid: BurnSeverityGrid, bytes: ArrayBufferLike): SeverityField {
    const raw = new Int8Array(bytes);
    if (raw.length !== grid.width * grid.height) {
      throw new Error(`Severity file holds ${raw.length} cells, expected ${grid.width * grid.height}`);
    }
    const values = new Float32Array(raw.length);
    for (let i = 0; i < raw.length; i++) {
      values[i] = raw[i] === grid.noData ? Number.NaN : raw[i]! * grid.scale;
    }
    return new SeverityField(grid.bbox, grid.width, grid.height, values);
  }

  /** dNBR of the cell under `u` (west→east), `v` (north→south), `NaN` outside or without data. */
  atUv(u: number, v: number): number {
    if (u < 0 || u >= 1 || v < 0 || v >= 1) return Number.NaN;
    return this.dnbr[Math.floor(v * this.height) * this.width + Math.floor(u * this.width)]!;
  }

  at(position: Position): number {
    const [u, v] = this.frame.toUv(position);
    return this.atUv(u, v);
  }
}

/**
 * Ground distance from each cell inside a mask to the nearest cell outside it,
 * metres (0 outside). A two-pass 8-neighbour chamfer transform: within about
 * 8% of the true Euclidean distance, which is plenty for a pixel-wide band.
 */
export function distanceFromOutside(
  inside: (i: number) => boolean,
  width: number,
  height: number,
  cellX: number,
  cellY: number,
): Float32Array {
  const distance = new Float32Array(width * height);
  for (let i = 0; i < distance.length; i++) distance[i] = inside(i) ? Infinity : 0;
  const diagonal = Math.hypot(cellX, cellY);
  const relax = (i: number, j: number, step: number): void => {
    if (distance[j]! + step < distance[i]!) distance[i] = distance[j]! + step;
  };
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x;
      if (x > 0) relax(i, i - 1, cellX);
      if (y === 0) continue;
      relax(i, i - width, cellY);
      if (x > 0) relax(i, i - width - 1, diagonal);
      if (x < width - 1) relax(i, i - width + 1, diagonal);
    }
  }
  for (let y = height - 1; y >= 0; y--) {
    for (let x = width - 1; x >= 0; x--) {
      const i = y * width + x;
      if (x < width - 1) relax(i, i + 1, cellX);
      if (y === height - 1) continue;
      relax(i, i + width, cellY);
      if (x < width - 1) relax(i, i + width + 1, diagonal);
      if (x > 0) relax(i, i + width - 1, diagonal);
    }
  }
  return distance;
}

export interface OutlineSeverity {
  /** Ground inside the outline, km², by cell count. */
  readonly insideKm2: number;
  readonly unburnedKm2: number;
  /** The unburned ground within `edgeBandM` of the outline's edge, km². */
  readonly edgeUnburnedKm2: number;
  readonly edgeBandM: number;
  /** Inside the outline but masked (cloud, shadow, water) in either scene. */
  readonly noDataKm2: number;
  readonly byClassKm2: Readonly<Record<SeverityClass, number>>;
}

/**
 * How the ground inside an outline splits across the severity classes, and how
 * much of the unburned part hugs the edge (where a coarse outline overshoots)
 * rather than forming islands deeper in.
 */
export function outlineSeverity(field: SeverityField, outline: readonly Polygon[], edgeBandM: number): OutlineSeverity {
  const inside = rasterizeArrival(field.bbox, field.width, field.height, [outline]);
  const cellX = field.frame.widthM / field.width;
  const cellY = field.frame.heightM / field.height;
  const cellKm2 = cellX * cellY * 1e-6;
  const fromEdge = distanceFromOutside((i) => inside.steps[i] !== NEVER, field.width, field.height, cellX, cellY);
  const byClassKm2: Record<SeverityClass, number> = {
    unburned: 0,
    low: 0,
    "moderate-low": 0,
    "moderate-high": 0,
    high: 0,
  };
  let cells = 0;
  let noData = 0;
  let edgeUnburned = 0;
  for (let i = 0; i < inside.steps.length; i++) {
    if (inside.steps[i] === NEVER) continue;
    cells++;
    const entry = severityClass(field.dnbr[i]!);
    if (!entry) {
      noData++;
      continue;
    }
    byClassKm2[entry.id] += cellKm2;
    if (entry.id === "unburned" && fromEdge[i]! <= edgeBandM) edgeUnburned++;
  }
  return {
    insideKm2: cells * cellKm2,
    unburnedKm2: byClassKm2.unburned,
    edgeUnburnedKm2: edgeUnburned * cellKm2,
    edgeBandM,
    noDataKm2: noData * cellKm2,
    byClassKm2,
  };
}
