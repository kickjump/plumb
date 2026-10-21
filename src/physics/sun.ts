import { angularDifference, normaliseDegrees, type LngLat } from "../geo.ts";

/** Where the sun is in the sky. Azimuth is clockwise from north; altitude is above the horizon. */
export interface SunPosition {
  readonly azimuth: number;
  readonly altitude: number;
}

/** A span of instants (epoch ms) during which the observed shadow matches the sun. */
export interface TimeWindow {
  readonly start: number;
  readonly end: number;
}

const RAD = Math.PI / 180;
const MS_PER_DAY = 86_400_000;

/**
 * Solar position using the NOAA solar calculator equations (Meeus, simplified).
 * Accurate to roughly 0.1° between 1800 and 2100, which is far tighter than any
 * shadow measured from a video frame. Atmospheric refraction is ignored.
 */
export function sunPosition(epochMs: number, at: LngLat): SunPosition {
  const [lng, lat] = at;
  const julianDay = epochMs / MS_PER_DAY + 2_440_587.5;
  const t = (julianDay - 2_451_545) / 36_525;

  const meanLongitude = normaliseDegrees(280.46646 + t * (36_000.76983 + t * 0.0003032));
  const meanAnomaly = 357.52911 + t * (35_999.05029 - 0.0001537 * t);
  const eccentricity = 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
  const m = meanAnomaly * RAD;

  const equationOfCentre =
    Math.sin(m) * (1.914602 - t * (0.004817 + 0.000014 * t)) +
    Math.sin(2 * m) * (0.019993 - 0.000101 * t) +
    Math.sin(3 * m) * 0.000289;
  const omega = (125.04 - 1934.136 * t) * RAD;
  const apparentLongitude = (meanLongitude + equationOfCentre - 0.00569 - 0.00478 * Math.sin(omega)) * RAD;

  const meanObliquity = 23 + (26 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001813))) / 60) / 60;
  const obliquity = (meanObliquity + 0.00256 * Math.cos(omega)) * RAD;
  const declination = Math.asin(Math.sin(obliquity) * Math.sin(apparentLongitude));

  const y = Math.tan(obliquity / 2) ** 2;
  const l0 = meanLongitude * RAD;
  const equationOfTimeMinutes =
    (4 *
      (y * Math.sin(2 * l0) -
        2 * eccentricity * Math.sin(m) +
        4 * eccentricity * y * Math.sin(m) * Math.cos(2 * l0) -
        0.5 * y * y * Math.sin(4 * l0) -
        1.25 * eccentricity * eccentricity * Math.sin(2 * m))) /
    RAD;

  const minutesIntoUtcDay = (((epochMs % MS_PER_DAY) + MS_PER_DAY) % MS_PER_DAY) / 60_000;
  const trueSolarMinutes = (((minutesIntoUtcDay + equationOfTimeMinutes + 4 * lng) % 1440) + 1440) % 1440;
  const hourAngle = (trueSolarMinutes / 4 - 180) * RAD;

  const φ = lat * RAD;
  const cosZenith = Math.sin(φ) * Math.sin(declination) + Math.cos(φ) * Math.cos(declination) * Math.cos(hourAngle);
  const zenith = Math.acos(Math.max(-1, Math.min(1, cosZenith)));
  const azimuthFromSouth = Math.atan2(
    Math.sin(hourAngle),
    Math.cos(hourAngle) * Math.sin(φ) - Math.tan(declination) * Math.cos(φ),
  );

  return { azimuth: normaliseDegrees(azimuthFromSouth / RAD + 180), altitude: 90 - zenith / RAD };
}

/** Direction a vertical object's shadow points along the ground. */
export function shadowBearing(sun: SunPosition): number {
  return normaliseDegrees(sun.azimuth + 180);
}

/** Length of the shadow cast by a vertical object of height 1. */
export function shadowLengthRatio(sun: SunPosition): number {
  return sun.altitude <= 0 ? Number.POSITIVE_INFINITY : 1 / Math.tan(sun.altitude * RAD);
}

/**
 * Every daylight window on the day containing `dayStartMs` during which a vertical
 * object at `at` would cast a shadow within `toleranceDegrees` of `observedBearing`.
 * This is chronolocation: inverting the sun to recover when a frame was filmed.
 */
export function shadowTimeWindows(
  dayStartMs: number,
  at: LngLat,
  observedBearing: number,
  toleranceDegrees: number,
  stepMs = 30_000,
): TimeWindow[] {
  const windows: TimeWindow[] = [];
  let open: number | undefined;
  for (let time = dayStartMs; time <= dayStartMs + MS_PER_DAY; time += stepMs) {
    const sun = sunPosition(time, at);
    const matches = sun.altitude > 1 && angularDifference(shadowBearing(sun), observedBearing) <= toleranceDegrees;
    if (matches && open === undefined) open = time;
    if (!matches && open !== undefined) {
      windows.push({ start: open, end: time - stepMs });
      open = undefined;
    }
  }
  if (open !== undefined) windows.push({ start: open, end: dayStartMs + MS_PER_DAY });
  return windows;
}
