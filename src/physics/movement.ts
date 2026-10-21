/** How someone travelled between two sightings. */
export type Mode = "foot" | "bicycle" | "transit";

export const MODES: readonly Mode[] = ["foot", "bicycle", "transit"];

export const MODE_LABEL: Record<Mode, string> = {
  foot: "On foot",
  bicycle: "Bicycle",
  transit: "Metro / car",
};

/** Fixed paces used to grow a reachability bloom. Metres per second. */
export type Pace = "walk" | "jog" | "run";

export const PACE_SPEED: Record<Pace, number> = { walk: 1.4, jog: 2.8, run: 4.2 };

/**
 * Fastest plausible average speed over `distanceM` for `mode`.
 *
 * On foot this is an all-out effort by a fit, untrained adult: 6.5 m/s over 100 m,
 * decaying with a Riegel-style power law (≈5.5 m/s over 400 m, ≈4.7 m/s over 1.5 km).
 * Wheeled modes use urban averages that already include junctions and stops.
 */
export function maxSpeed(mode: Mode, distanceM: number): number {
  switch (mode) {
    case "foot":
      return 6.5 * (Math.max(distanceM, 100) / 100) ** -0.12;
    case "bicycle":
      return 8;
    case "transit":
      return 13;
  }
}

/** How hard a claimed movement pulls on the physics: relaxed, tight, at the limit, or impossible. */
export type Tension = "slack" | "taut" | "strained" | "broken";

export function tensionOf(ratio: number): Tension {
  if (ratio > 1) return "broken";
  if (ratio > 0.85) return "strained";
  if (ratio > 0.6) return "taut";
  return "slack";
}

export interface LegPhysics {
  /** Length of the fastest street route, metres. */
  readonly routeLength: number;
  /** Route length stretched by crowd slow-downs, metres of free-flow travel. */
  readonly effectiveLength: number;
  /** Seconds between the two claimed sightings. */
  readonly available: number;
  /** Seconds the route takes at the fastest plausible speed for the mode. */
  readonly minimumTime: number;
  /** `minimumTime / available`. Above 1 the claim cannot be true for this mode. */
  readonly ratio: number;
  /** Average speed the claim demands, metres per second. */
  readonly requiredSpeed: number;
  readonly tension: Tension;
}

export function legPhysics(routeLength: number, effectiveLength: number, availableS: number, mode: Mode): LegPhysics {
  const minimumTime = effectiveLength / maxSpeed(mode, routeLength);
  const ratio = availableS > 0 ? minimumTime / availableS : Number.POSITIVE_INFINITY;
  const requiredSpeed = availableS > 0 ? effectiveLength / availableS : Number.POSITIVE_INFINITY;
  return {
    routeLength,
    effectiveLength,
    available: availableS,
    minimumTime,
    ratio,
    requiredSpeed,
    tension: tensionOf(ratio),
  };
}

/** Plain-language gait for a sustained average speed on foot. */
export function gaitFor(speed: number): string {
  if (speed <= 1.6) return "a walk";
  if (speed <= 2.4) return "a brisk walk";
  if (speed <= 3.6) return "a jog";
  if (speed <= 5) return "a hard run";
  if (speed <= 7) return "a flat-out sprint";
  return "nothing human";
}

const WEIDMANN_GAMMA = 1.913;
const JAM_DENSITY = 5.4;

/**
 * Fraction of free walking speed possible at a crowd density (people per m²),
 * from Weidmann's (1993) fundamental diagram for pedestrian flow. It is
 * calibrated on walkers, so it is optimistic for someone trying to run.
 */
export function crowdSpeedFactor(densityPerM2: number): number {
  if (densityPerM2 <= 0) return 1;
  if (densityPerM2 >= JAM_DENSITY) return 0;
  return 1 - Math.exp(-WEIDMANN_GAMMA * (1 / densityPerM2 - 1 / JAM_DENSITY));
}
