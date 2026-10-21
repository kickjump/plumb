/** Longitude, latitude in degrees (GeoJSON order). */
export type LngLat = readonly [lng: number, lat: number];

/** Metres east and north of a local origin. */
export type LocalPoint = readonly [x: number, y: number];

const EARTH_RADIUS_M = 6_371_008.8;
const RAD = Math.PI / 180;

export function distance(a: LngLat, b: LngLat): number {
  const dLat = (b[1] - a[1]) * RAD;
  const dLng = (b[0] - a[0]) * RAD;
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(a[1] * RAD) * Math.cos(b[1] * RAD) * Math.sin(dLng / 2) ** 2;
  return 2 * EARTH_RADIUS_M * Math.asin(Math.min(1, Math.sqrt(h)));
}

/** Initial bearing from `a` to `b`, degrees clockwise from north in [0, 360). */
export function bearing(a: LngLat, b: LngLat): number {
  const φ1 = a[1] * RAD;
  const φ2 = b[1] * RAD;
  const Δλ = (b[0] - a[0]) * RAD;
  const y = Math.sin(Δλ) * Math.cos(φ2);
  const x = Math.cos(φ1) * Math.sin(φ2) - Math.sin(φ1) * Math.cos(φ2) * Math.cos(Δλ);
  return normaliseDegrees(Math.atan2(y, x) / RAD);
}

export function destination(origin: LngLat, bearingDegrees: number, distanceM: number): LngLat {
  const δ = distanceM / EARTH_RADIUS_M;
  const θ = bearingDegrees * RAD;
  const φ1 = origin[1] * RAD;
  const λ1 = origin[0] * RAD;
  const φ2 = Math.asin(Math.sin(φ1) * Math.cos(δ) + Math.cos(φ1) * Math.sin(δ) * Math.cos(θ));
  const λ2 = λ1 + Math.atan2(Math.sin(θ) * Math.sin(δ) * Math.cos(φ1), Math.cos(δ) - Math.sin(φ1) * Math.sin(φ2));
  return [λ2 / RAD, φ2 / RAD];
}

export function normaliseDegrees(degrees: number): number {
  return ((degrees % 360) + 360) % 360;
}

/** Smallest absolute difference between two bearings, in [0, 180]. */
export function angularDifference(a: number, b: number): number {
  const d = Math.abs(normaliseDegrees(a) - normaliseDegrees(b));
  return d > 180 ? 360 - d : d;
}

/** Closed ring approximating a circle of `radiusM` around `center`. */
export function circle(center: LngLat, radiusM: number, steps = 96): LngLat[] {
  const ring: LngLat[] = [];
  for (let i = 0; i <= steps; i++) ring.push(destination(center, (i / steps) * 360, radiusM));
  return ring;
}

/** Equirectangular projection around `origin`; accurate to well under a metre across a city. */
export function toLocal(origin: LngLat, point: LngLat): LocalPoint {
  const metresPerDegreeLat = EARTH_RADIUS_M * RAD;
  const metresPerDegreeLng = metresPerDegreeLat * Math.cos(origin[1] * RAD);
  return [(point[0] - origin[0]) * metresPerDegreeLng, (point[1] - origin[1]) * metresPerDegreeLat];
}

export function fromLocal(origin: LngLat, point: LocalPoint): LngLat {
  const metresPerDegreeLat = EARTH_RADIUS_M * RAD;
  const metresPerDegreeLng = metresPerDegreeLat * Math.cos(origin[1] * RAD);
  return [origin[0] + point[0] / metresPerDegreeLng, origin[1] + point[1] / metresPerDegreeLat];
}

/** Intersection points of two circles (0, 1 or 2 of them). */
export function circleIntersections(c1: LngLat, r1: number, c2: LngLat, r2: number): LngLat[] {
  const [x2, y2] = toLocal(c1, c2);
  const d = Math.hypot(x2, y2);
  if (d === 0 || d > r1 + r2 || d < Math.abs(r1 - r2)) return [];
  const a = (r1 * r1 - r2 * r2 + d * d) / (2 * d);
  const h = Math.sqrt(Math.max(0, r1 * r1 - a * a));
  const mx = (a * x2) / d;
  const my = (a * y2) / d;
  if (h === 0) return [fromLocal(c1, [mx, my])];
  return [fromLocal(c1, [mx - (h * y2) / d, my + (h * x2) / d]), fromLocal(c1, [mx + (h * y2) / d, my - (h * x2) / d])];
}

/** Area of a simple polygon ring in square metres. */
export function polygonArea(ring: readonly LngLat[]): number {
  const origin = ring[0];
  if (!origin || ring.length < 3) return 0;
  let sum = 0;
  for (let i = 0; i < ring.length; i++) {
    const [x1, y1] = toLocal(origin, ring[i]!);
    const [x2, y2] = toLocal(origin, ring[(i + 1) % ring.length]!);
    sum += x1 * y2 - x2 * y1;
  }
  return Math.abs(sum) / 2;
}

export function pointInPolygon(point: LngLat, ring: readonly LngLat[]): boolean {
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [xi, yi] = ring[i]!;
    const [xj, yj] = ring[j]!;
    if (yi > point[1] !== yj > point[1] && point[0] < ((xj - xi) * (point[1] - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}
