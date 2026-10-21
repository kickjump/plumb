import type { Bbox, ElevationGrid, Position } from "./data.ts";
import { LocalFrame } from "./geometry.ts";

/** Elevation in metres on a regular lng/lat grid, row 0 at the north edge. */
export class Heightfield {
  readonly frame: LocalFrame;
  readonly min: number;
  readonly max: number;
  /** Ground distance between neighbouring cells, metres. */
  readonly cellX: number;
  readonly cellY: number;

  constructor(
    readonly bbox: Bbox,
    readonly width: number,
    readonly height: number,
    readonly metres: Float32Array,
  ) {
    if (metres.length !== width * height) throw new Error("Heightfield size does not match its grid");
    this.frame = new LocalFrame(bbox);
    this.cellX = this.frame.widthM / width;
    this.cellY = this.frame.heightM / height;
    let min = Infinity;
    let max = -Infinity;
    for (const m of metres) {
      min = Math.min(min, m);
      max = Math.max(max, m);
    }
    this.min = min;
    this.max = max;
  }

  /** Decodes the snapshot's little-endian Uint16 grid. */
  static decode(grid: ElevationGrid, bytes: ArrayBuffer): Heightfield {
    const raw = new Uint16Array(bytes);
    if (raw.length !== grid.width * grid.height) {
      throw new Error(`Elevation file holds ${raw.length} cells, expected ${grid.width * grid.height}`);
    }
    const metres = new Float32Array(raw.length);
    for (let i = 0; i < raw.length; i++) metres[i] = raw[i]! * grid.scale + grid.offset;
    return new Heightfield(grid.bbox, grid.width, grid.height, metres);
  }

  /** Bilinear elevation at `u` (west→east) and `v` (north→south), clamped to the edges. */
  atUv(u: number, v: number): number {
    const x = Math.min(Math.max(u * this.width - 0.5, 0), this.width - 1);
    const y = Math.min(Math.max(v * this.height - 0.5, 0), this.height - 1);
    const x0 = Math.floor(x);
    const y0 = Math.floor(y);
    const x1 = Math.min(x0 + 1, this.width - 1);
    const y1 = Math.min(y0 + 1, this.height - 1);
    const tx = x - x0;
    const ty = y - y0;
    const m = this.metres;
    const top = m[y0 * this.width + x0]! * (1 - tx) + m[y0 * this.width + x1]! * tx;
    const bottom = m[y1 * this.width + x0]! * (1 - tx) + m[y1 * this.width + x1]! * tx;
    return top * (1 - ty) + bottom * ty;
  }

  at(position: Position): number {
    const [u, v] = this.frame.toUv(position);
    return this.atUv(u, v);
  }

  /**
   * Slope in degrees and the compass bearing the slope faces (downhill),
   * from central differences one cell apart.
   */
  slopeAt(u: number, v: number): { slope: number; aspect: number } {
    const du = 1 / this.width;
    const dv = 1 / this.height;
    const east = (this.atUv(u + du, v) - this.atUv(u - du, v)) / (2 * this.cellX);
    const north = (this.atUv(u, v - dv) - this.atUv(u, v + dv)) / (2 * this.cellY);
    const slope = (Math.atan(Math.hypot(east, north)) * 180) / Math.PI;
    const aspect = ((Math.atan2(-east, -north) * 180) / Math.PI + 360) % 360;
    return { slope, aspect };
  }
}

const COMPASS = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"] as const;

export function compassPoint(bearing: number): (typeof COMPASS)[number] {
  return COMPASS[Math.round((((bearing % 360) + 360) % 360) / 45) % 8]!;
}
