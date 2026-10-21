import { describe, expect, it } from "vitest";
import {
  angularDifference,
  bearing,
  circleIntersections,
  destination,
  distance,
  pointInPolygon,
  polygonArea,
  type LngLat,
} from "../src/geo.ts";

const LONDON: LngLat = [-0.1278, 51.5074];
const PARIS: LngLat = [2.3522, 48.8566];

describe("geo", () => {
  it("measures great-circle distance", () => {
    expect(distance(LONDON, PARIS) / 1000).toBeCloseTo(343.5, 0);
    expect(distance(PARIS, PARIS)).toBe(0);
  });

  it("measures bearings clockwise from north", () => {
    expect(bearing([0, 0], [0, 1])).toBeCloseTo(0, 6);
    expect(bearing([0, 0], [1, 0])).toBeCloseTo(90, 6);
    expect(bearing([0, 0], [0, -1])).toBeCloseTo(180, 6);
    expect(bearing([0, 0], [-1, 0])).toBeCloseTo(270, 6);
  });

  it("round-trips destination and distance", () => {
    const end = destination(LONDON, 37, 1250);
    expect(distance(LONDON, end)).toBeCloseTo(1250, 3);
    expect(bearing(LONDON, end)).toBeCloseTo(37, 3);
  });

  it("wraps angular differences", () => {
    expect(angularDifference(350, 10)).toBe(20);
    expect(angularDifference(10, 350)).toBe(20);
    expect(angularDifference(0, 180)).toBe(180);
  });

  it("intersects circles on both sides of the line between centres", () => {
    const a: LngLat = [4.48, 51.92];
    const b = destination(a, 90, 1000);
    const points = circleIntersections(a, 800, b, 800);
    expect(points).toHaveLength(2);
    for (const p of points) {
      expect(distance(a, p)).toBeCloseTo(800, 0);
      expect(distance(b, p)).toBeCloseTo(800, 0);
    }
    expect(circleIntersections(a, 100, b, 100)).toEqual([]);
    expect(circleIntersections(a, 2000, b, 100)).toEqual([]);
  });

  it("computes area and containment of a small square", () => {
    const sw: LngLat = [4.48, 51.92];
    const se = destination(sw, 90, 100);
    const ne = destination(se, 0, 100);
    const nw = destination(sw, 0, 100);
    const square = [sw, se, ne, nw];
    expect(polygonArea(square)).toBeCloseTo(10_000, -1);
    expect(pointInPolygon(destination(destination(sw, 90, 50), 0, 50), square)).toBe(true);
    expect(pointInPolygon(destination(sw, 270, 10), square)).toBe(false);
  });
});
