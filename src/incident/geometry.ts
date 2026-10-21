import type { Bbox, Line, Polygon, Position } from "./data.ts";

const METRES_PER_DEGREE = 111_320;

/**
 * A flat local frame over a small bounding box: metres east and north of its
 * centre. Across ~50 km the error against a proper projection is under 0.1 %.
 */
export class LocalFrame {
  readonly bbox: Bbox;
  readonly origin: Position;
  readonly widthM: number;
  readonly heightM: number;
  private readonly cosLat: number;

  constructor(bbox: Bbox) {
    this.bbox = bbox;
    const [west, south, east, north] = bbox;
    this.origin = [(west + east) / 2, (south + north) / 2];
    this.cosLat = Math.cos((this.origin[1] * Math.PI) / 180);
    this.widthM = (east - west) * METRES_PER_DEGREE * this.cosLat;
    this.heightM = (north - south) * METRES_PER_DEGREE;
  }

  /** `[east, north]` metres from the frame centre. */
  toMetres([lng, lat]: Position): [number, number] {
    return [(lng - this.origin[0]) * METRES_PER_DEGREE * this.cosLat, (lat - this.origin[1]) * METRES_PER_DEGREE];
  }

  toLngLat(east: number, north: number): Position {
    return [this.origin[0] + east / (METRES_PER_DEGREE * this.cosLat), this.origin[1] + north / METRES_PER_DEGREE];
  }

  /** Fraction across the box, `u` west→east and `v` north→south, both 0‥1 inside. */
  toUv([lng, lat]: Position): [number, number] {
    const [west, south, east, north] = this.bbox;
    return [(lng - west) / (east - west), (north - lat) / (north - south)];
  }

  contains([lng, lat]: Position): boolean {
    const [west, south, east, north] = this.bbox;
    return lng >= west && lng <= east && lat >= south && lat <= north;
  }

  /** Straight-line ground distance in metres. */
  distance(a: Position, b: Position): number {
    const [ax, ay] = this.toMetres(a);
    const [bx, by] = this.toMetres(b);
    return Math.hypot(ax - bx, ay - by);
  }
}

/** Douglas–Peucker simplification with a tolerance in metres. Keeps both ends. */
export function simplifyLine(line: Line, toleranceM: number): Position[] {
  if (line.length <= 2) return [...line];
  const cosLat = Math.cos(((line[0]?.[1] ?? 0) * Math.PI) / 180);
  const tolerance = toleranceM / METRES_PER_DEGREE;
  const keep = new Uint8Array(line.length);
  keep[0] = 1;
  keep[line.length - 1] = 1;
  const stack: [number, number][] = [[0, line.length - 1]];
  while (stack.length > 0) {
    const [first, last] = stack.pop()!;
    const a = line[first]!;
    const b = line[last]!;
    let worst = -1;
    let worstDistance = tolerance;
    for (let i = first + 1; i < last; i++) {
      const d = segmentDistanceDegrees(line[i]!, a, b, cosLat);
      if (d > worstDistance) {
        worst = i;
        worstDistance = d;
      }
    }
    if (worst >= 0) {
      keep[worst] = 1;
      stack.push([first, worst], [worst, last]);
    }
  }
  return line.filter((_, i) => keep[i] === 1);
}

function segmentDistanceDegrees(p: Position, a: Position, b: Position, cosLat: number): number {
  const ax = a[0] * cosLat;
  const bx = b[0] * cosLat;
  const px = p[0] * cosLat;
  const dx = bx - ax;
  const dy = b[1] - a[1];
  const lengthSq = dx * dx + dy * dy;
  const t = lengthSq === 0 ? 0 : Math.max(0, Math.min(1, ((px - ax) * dx + (p[1] - a[1]) * dy) / lengthSq));
  return Math.hypot(px - (ax + t * dx), p[1] - (a[1] + t * dy));
}

/** Even–odd point-in-polygon across all rings, so holes are respected. */
export function polygonContains(polygon: Polygon, [x, y]: Position): boolean {
  let inside = false;
  for (const ring of polygon) {
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
      const [xi, yi] = ring[i]!;
      const [xj, yj] = ring[j]!;
      if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
    }
  }
  return inside;
}

/** Shortest ground distance, metres, from a point to any ring edge; 0 if inside. */
export function distanceToPolygons(frame: LocalFrame, polygons: readonly Polygon[], point: Position): number {
  let best = Number.POSITIVE_INFINITY;
  const [px, py] = frame.toMetres(point);
  for (const polygon of polygons) {
    if (polygonContains(polygon, point)) return 0;
    for (const ring of polygon) {
      for (let i = 1; i < ring.length; i++) {
        const [ax, ay] = frame.toMetres(ring[i - 1]!);
        const [bx, by] = frame.toMetres(ring[i]!);
        const dx = bx - ax;
        const dy = by - ay;
        const lengthSq = dx * dx + dy * dy;
        const t = lengthSq === 0 ? 0 : Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lengthSq));
        best = Math.min(best, Math.hypot(px - (ax + t * dx), py - (ay + t * dy)));
      }
    }
  }
  return best;
}

/** Total length of every ring edge, metres. */
export function perimeterLength(frame: LocalFrame, polygons: readonly Polygon[]): number {
  let total = 0;
  for (const polygon of polygons) {
    for (const ring of polygon) {
      for (let i = 1; i < ring.length; i++) total += frame.distance(ring[i - 1]!, ring[i]!);
    }
  }
  return total;
}

export function centroid(points: readonly Position[]): Position | null {
  if (points.length === 0) return null;
  let lng = 0;
  let lat = 0;
  for (const [x, y] of points) {
    lng += x;
    lat += y;
  }
  return [lng / points.length, lat / points.length];
}

/** Rounds to 1e-5° (about a metre), which keeps the snapshot small. */
export function quantise([lng, lat]: Position): Position {
  return [Math.round(lng * 1e5) / 1e5, Math.round(lat * 1e5) / 1e5];
}
