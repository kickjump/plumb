import { describe, expect, it } from "vitest";
import { angularDifference } from "../src/geo.ts";
import { shadowBearing, shadowLengthRatio, shadowTimeWindows, sunPosition } from "../src/physics/sun.ts";

const GREENWICH = [0, 51.4779] as const;

/** Find the instant of maximum altitude on a UTC day by scanning minutes. */
function solarNoon(dayUtc: number): number {
  let best = dayUtc;
  for (let t = dayUtc; t < dayUtc + 86_400_000; t += 60_000) {
    if (sunPosition(t, GREENWICH).altitude > sunPosition(best, GREENWICH).altitude) best = t;
  }
  return best;
}

describe("sunPosition", () => {
  it("puts the equinox noon sun due south at 90° minus latitude", () => {
    const noon = solarNoon(Date.UTC(2024, 2, 20));
    const sun = sunPosition(noon, GREENWICH);
    expect(angularDifference(sun.azimuth, 180)).toBeLessThan(1);
    expect(sun.altitude).toBeCloseTo(90 - GREENWICH[1], 0);
  });

  it("raises the solstice noon sun by the obliquity", () => {
    const sun = sunPosition(solarNoon(Date.UTC(2024, 5, 20)), GREENWICH);
    expect(sun.altitude).toBeCloseTo(90 - GREENWICH[1] + 23.44, 0);
  });

  it("applies the equation of time to solar noon", () => {
    // Early November the sun runs ~16 minutes fast at Greenwich.
    const noon = solarNoon(Date.UTC(2024, 10, 3));
    const minutes = (noon - Date.UTC(2024, 10, 3, 12)) / 60_000;
    expect(minutes).toBeGreaterThan(-18);
    expect(minutes).toBeLessThan(-14);
  });

  it("rises in the east and sets in the west", () => {
    expect(sunPosition(Date.UTC(2024, 2, 20, 7), GREENWICH).azimuth).toBeLessThan(180);
    expect(sunPosition(Date.UTC(2024, 2, 20, 17), GREENWICH).azimuth).toBeGreaterThan(180);
    expect(sunPosition(Date.UTC(2024, 2, 20, 0), GREENWICH).altitude).toBeLessThan(0);
  });
});

describe("shadows", () => {
  it("points shadows away from the sun", () => {
    expect(shadowBearing({ azimuth: 200, altitude: 30 })).toBe(20);
    expect(shadowBearing({ azimuth: 90, altitude: 10 })).toBe(270);
  });

  it("lengthens shadows as the sun drops", () => {
    expect(shadowLengthRatio({ azimuth: 180, altitude: 45 })).toBeCloseTo(1, 6);
    expect(shadowLengthRatio({ azimuth: 180, altitude: 0 })).toBe(Number.POSITIVE_INFINITY);
  });

  it("recovers the time a shadow was cast (chronolocation)", () => {
    const filmed = Date.UTC(2026, 2, 14, 14, 40);
    const observed = shadowBearing(sunPosition(filmed, GREENWICH));
    const windows = shadowTimeWindows(Date.UTC(2026, 2, 14), GREENWICH, observed, 2);
    expect(windows).toHaveLength(1);
    expect(windows[0]!.start).toBeLessThanOrEqual(filmed);
    expect(windows[0]!.end).toBeGreaterThanOrEqual(filmed);
    expect(windows[0]!.end - windows[0]!.start).toBeLessThan(40 * 60_000);
  });

  it("finds no window for a shadow the sun never casts", () => {
    // In mid-March at 51°N, shadows never point due south.
    expect(shadowTimeWindows(Date.UTC(2026, 2, 14), GREENWICH, 180, 3)).toEqual([]);
  });
});
