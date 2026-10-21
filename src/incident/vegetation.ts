import { arrivalAt, NEVER, type ArrivalGrid } from "./arrival.ts";
import type { Heightfield } from "./heightfield.ts";

export const TreeKind = { Conifer: 0, Oak: 1, Shrub: 2 } as const;
export type TreeKind = (typeof TreeKind)[keyof typeof TreeKind];

/** Instance data for the stylised forest, in the heightfield's local frame. */
export interface TreePlan {
  readonly count: number;
  /** `[east, elevation, north]` metres per tree. */
  readonly positions: Float32Array;
  readonly scales: Float32Array;
  readonly rotations: Float32Array;
  readonly kinds: Uint8Array;
  /** Fire step that burned the ground under each tree, or `NEVER`. */
  readonly arrivals: Float32Array;
}

export interface VegetationOptions {
  /** Distance between candidate sites, metres. */
  readonly spacing: number;
  readonly seed: number;
  /** Ground with no trees: cities on the valley floor, lakes. */
  readonly bare?: (u: number, v: number) => boolean;
}

/** Small, fast, seedable PRNG (mulberry32). */
export function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

/** Smooth value noise in 0‥1, for clumping trees into groves. */
function valueNoise(x: number, y: number): number {
  const hash = (ix: number, iy: number): number => {
    let h = Math.imul(ix, 374_761_393) ^ Math.imul(iy, 668_265_263);
    h = Math.imul(h ^ (h >>> 13), 1_274_126_177);
    return ((h ^ (h >>> 16)) >>> 0) / 4_294_967_296;
  };
  const ix = Math.floor(x);
  const iy = Math.floor(y);
  const fx = x - ix;
  const fy = y - iy;
  const sx = fx * fx * (3 - 2 * fx);
  const sy = fy * fy * (3 - 2 * fy);
  const top = hash(ix, iy) * (1 - sx) + hash(ix + 1, iy) * sx;
  const bottom = hash(ix, iy + 1) * (1 - sx) + hash(ix + 1, iy + 1) * sx;
  return top * (1 - sy) + bottom * sy;
}

function smoothstep(edge0: number, edge1: number, x: number): number {
  const t = Math.min(Math.max((x - edge0) / (edge1 - edge0), 0), 1);
  return t * t * (3 - 2 * t);
}

/**
 * Scatters trees over the terrain the way the San Gabriels grow them: pine and
 * fir on high ground and north faces, oaks down shaded canyons, chaparral
 * clumps on dry south faces. Deterministic for a given seed.
 */
export function planVegetation(field: Heightfield, arrival: ArrivalGrid, options: VegetationOptions): TreePlan {
  const next = random(options.seed);
  const { widthM, heightM } = field.frame;
  const columns = Math.floor(widthM / options.spacing);
  const rows = Math.floor(heightM / options.spacing);
  const capacity = columns * rows;
  const positions = new Float32Array(capacity * 3);
  const scales = new Float32Array(capacity);
  const rotations = new Float32Array(capacity);
  const kinds = new Uint8Array(capacity);
  const arrivals = new Float32Array(capacity);
  let count = 0;

  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < columns; col++) {
      const u = (col + next()) / columns;
      const v = (row + next()) / rows;
      if (options.bare?.(u, v)) continue;
      const elevation = field.atUv(u, v);
      const { slope, aspect } = field.slopeAt(u, v);
      const east = (u - 0.5) * widthM;
      const north = (0.5 - v) * heightM;
      // +1 facing north (shaded, moist), −1 facing south (sun-baked).
      const northness = Math.cos((aspect * Math.PI) / 180) * smoothstep(3, 15, slope);
      const grove = valueNoise(east / 900, north / 900) * 0.7 + valueNoise(east / 260, north / 260) * 0.3;

      const conifer = smoothstep(1350, 2000, elevation) * (0.55 + 0.45 * northness);
      const oak =
        smoothstep(450, 800, elevation) * (1 - smoothstep(1500, 1900, elevation)) * smoothstep(-0.2, 0.7, northness);
      const shrub = smoothstep(350, 600, elevation) * (1 - smoothstep(1900, 2300, elevation)) * 0.45;
      const steepness = 1 - smoothstep(34, 48, slope);
      const density = Math.max(conifer, oak, shrub) * steepness * smoothstep(0.25, 0.6, grove);
      if (next() > density) continue;

      const kind = conifer >= oak && conifer >= shrub ? TreeKind.Conifer : oak >= shrub ? TreeKind.Oak : TreeKind.Shrub;
      const i = count++;
      positions[i * 3] = east;
      positions[i * 3 + 1] = elevation;
      positions[i * 3 + 2] = north;
      scales[i] = 0.75 + next() * 0.5;
      rotations[i] = next() * Math.PI * 2;
      kinds[i] = kind;
      const step = arrivalAt(arrival, u, v);
      arrivals[i] = step === NEVER ? NEVER : step;
    }
  }

  return {
    count,
    positions: positions.slice(0, count * 3),
    scales: scales.slice(0, count),
    rotations: rotations.slice(0, count),
    kinds: kinds.slice(0, count),
    arrivals: arrivals.slice(0, count),
  };
}
