import type { Claim, IncidentFile, Place, Position } from "./data.ts";
import { centroid, distanceToPolygons, LocalFrame, perimeterLength } from "./geometry.ts";
import {
  outlineSeverity,
  severityClass,
  type OutlineSeverity,
  type SeverityClassInfo,
  type SeverityField,
} from "./severity.ts";
import { lastPassBefore } from "./time.ts";

export const ACRES_PER_KM2 = 247.105;

/**
 * VIIRS pixels are 375 m across, so any perimeter traced from them overshoots
 * the true edge by up to half a pixel all round.
 */
export const PIXEL_M = 375;

export interface KeyEvent {
  readonly id: string;
  readonly time: number;
  readonly title: string;
  readonly detail: string;
  readonly kind: "claim" | "observed";
  readonly position: Position | null;
}

/** Same vocabulary as the street cases: holds, holds only at a stretch, or breaks. */
export type Verdict = "consistent" | "strained" | "inconsistent" | "unverifiable";

export interface ClaimCheck {
  readonly claim: Claim;
  readonly verdict: Verdict;
  /** One plain sentence on what the satellites say about this claim. */
  readonly finding: string;
}

export interface Exposure {
  readonly place: Place;
  /** Step that first covered the place, or `null` if it never burned. */
  readonly burnedStep: number | null;
  /** Closest the perimeter came, metres, and the step it did. */
  readonly closestM: number;
  readonly closestStep: number;
  /** dNBR of the ground at the place, `NaN` where the scenes were masked. */
  readonly dnbr: number;
  readonly severity: SeverityClassInfo | null;
}

/** What the Sentinel-2 burn severity says about the satellite outline. */
export interface SeverityFindings {
  readonly outline: OutlineSeverity;
  /** Satellite outline minus the official final size, km², or `null` without an official size. */
  readonly gapKm2: number | null;
  readonly observatory: {
    readonly place: Place;
    readonly dnbr: number;
    readonly severity: SeverityClassInfo | null;
    /** Distance to the nearest cell dNBR calls burnt (low or worse), metres, or `null` beyond the search. */
    readonly nearestBurntM: number | null;
  } | null;
}

export interface Findings {
  readonly frame: LocalFrame;
  /** Area added at each step, km² (step 0 counts everything first seen). */
  readonly growthKm2: readonly number[];
  readonly events: readonly KeyEvent[];
  readonly checks: readonly ClaimCheck[];
  readonly exposures: readonly Exposure[];
  readonly firstSeenAt: Position | null;
  readonly severity: SeverityFindings;
}

export function acres(km2: number): number {
  return km2 * ACRES_PER_KM2;
}

export function formatAcres(km2: number): string {
  return `${Math.round(acres(km2)).toLocaleString("en-US")} acres`;
}

export function formatDistance(metres: number): string {
  return metres < 1000 ? `${Math.round(metres / 10) * 10} m` : `${(metres / 1000).toFixed(1)} km`;
}

/** Everything the panels and timeline show, derived once from the snapshot. */
export function analyseIncident(
  incident: IncidentFile,
  burnSeverity: SeverityField,
  describeTime: (time: number) => string,
): Findings {
  const frame = new LocalFrame(incident.bbox);
  const { steps } = incident;
  const growthKm2 = steps.map((step, k) => Math.max(0, step.areaKm2 - (steps[k - 1]?.areaKm2 ?? 0)));
  const firstSeenAt = centroid(steps[0]?.detections ?? []);
  const exposures = exposuresOf(incident, frame, burnSeverity);
  const severity = severityFindings(incident, burnSeverity);
  const checks = incident.claims
    .map((claim) => checkClaim(incident, frame, firstSeenAt, claim, describeTime))
    .sort((a, b) => a.claim.time - b.claim.time);

  const events: KeyEvent[] = [];
  const start = incident.claims.find((claim) => claim.id === "reported-start");
  if (start) {
    events.push({
      id: "reported-start",
      time: start.time,
      title: "Reported start",
      detail: start.text,
      kind: "claim",
      position: start.position,
    });
  }
  const first = steps[0];
  if (first) {
    events.push({
      id: "first-seen",
      time: first.pass,
      title: "First seen from orbit",
      detail: `${first.detections.length} fire pixels, ${formatAcres(first.areaKm2)} outlined`,
      kind: "observed",
      position: firstSeenAt,
    });
  }
  const biggest = indexOfMax(growthKm2.slice(1)) + 1;
  const biggestStep = steps[biggest];
  if (biggestStep) {
    events.push({
      id: "largest-run",
      time: biggestStep.pass,
      title: "Largest run",
      detail: `+${formatAcres(growthKm2[biggest] ?? 0)} since the previous pass`,
      kind: "observed",
      position: centroid(biggestStep.detections),
    });
  }
  const hottest = indexOfMax(steps.map((step) => step.meanFrpMw));
  const hottestStep = steps[hottest];
  if (hottestStep) {
    events.push({
      id: "peak-power",
      time: hottestStep.pass,
      title: "Hottest pass",
      detail: `Mean fire power ${Math.round(hottestStep.meanFrpMw)} MW per pixel`,
      kind: "observed",
      position: centroid(hottestStep.detections),
    });
  }
  const observatory = exposures.find((exposure) => exposure.place.name === "Mount Wilson Observatory");
  if (observatory) {
    const reached = observatory.burnedStep !== null;
    events.push({
      id: "observatory",
      time: steps[observatory.burnedStep ?? observatory.closestStep]!.pass,
      title: reached ? "Outline reaches Mount Wilson" : "Closest to Mount Wilson",
      detail: reached
        ? "The satellite outline covers the observatory, which survived"
        : `Satellite edge ${formatDistance(observatory.closestM)} from the observatory`,
      kind: "observed",
      position: observatory.place.position,
    });
  }
  const lastGrowth = growthKm2.reduce((last, growth, k) => (growth >= 1 ? k : last), 0);
  const lastGrowthStep = steps[lastGrowth];
  if (lastGrowthStep) {
    events.push({
      id: "growth-stops",
      time: lastGrowthStep.pass,
      title: "Growth stops",
      detail: "Last pass that added more than 1 km²",
      kind: "observed",
      position: null,
    });
  }
  events.sort((a, b) => a.time - b.time);

  return { frame, growthKm2, events, checks, exposures, firstSeenAt, severity };
}

/** How far to look for burnt ground around a place, metres. */
const BURNT_SEARCH_M = 2000;

function severityFindings(incident: IncidentFile, field: SeverityField): SeverityFindings {
  const last = incident.steps.at(-1);
  // One edge pixel wide: the same allowance the acreage checks give the outline.
  const outline = outlineSeverity(field, last?.perimeter ?? [], PIXEL_M);
  const official = incident.claims.find((claim) => claim.id === "final-size")?.areaKm2 ?? null;
  const place = incident.places.find((p) => p.name === "Mount Wilson Observatory");
  const observatory = place
    ? {
        place,
        dnbr: field.at(place.position),
        severity: severityClass(field.at(place.position)),
        nearestBurntM: nearestBurnt(field, place.position, BURNT_SEARCH_M),
      }
    : null;
  return { outline, gapKm2: official === null || !last ? null : last.areaKm2 - official, observatory };
}

/** Distance from `position` to the nearest cell centre classed low severity or worse, within `radiusM`. */
export function nearestBurnt(field: SeverityField, position: Position, radiusM: number): number | null {
  const { frame, width, height } = field;
  const cellX = frame.widthM / width;
  const cellY = frame.heightM / height;
  const [u, v] = frame.toUv(position);
  const col = Math.floor(u * width);
  const row = Math.floor(v * height);
  const reachX = Math.ceil(radiusM / cellX);
  const reachY = Math.ceil(radiusM / cellY);
  const [x, y] = frame.toMetres(position);
  const [west, south, east, north] = field.bbox;
  let nearest: number | null = null;
  for (let r = Math.max(0, row - reachY); r <= Math.min(height - 1, row + reachY); r++) {
    for (let c = Math.max(0, col - reachX); c <= Math.min(width - 1, col + reachX); c++) {
      const entry = severityClass(field.dnbr[r * width + c]!);
      if (!entry || entry.id === "unburned") continue;
      const [cx, cy] = frame.toMetres([
        west + ((c + 0.5) / width) * (east - west),
        north - ((r + 0.5) / height) * (north - south),
      ]);
      const d = Math.hypot(cx - x, cy - y);
      if (d <= radiusM && (nearest === null || d < nearest)) nearest = d;
    }
  }
  return nearest;
}

function indexOfMax(values: readonly number[]): number {
  let best = 0;
  values.forEach((value, i) => {
    if (value > (values[best] ?? -Infinity)) best = i;
  });
  return best;
}

function checkClaim(
  incident: IncidentFile,
  frame: LocalFrame,
  firstSeenAt: Position | null,
  claim: Claim,
  describeTime: (time: number) => string,
): ClaimCheck {
  const { steps } = incident;
  const before = lastPassBefore(steps, claim.time);
  const after = before === null ? 0 : before + 1;

  if (claim.areaKm2 !== null) {
    const seenBefore = before === null ? 0 : steps[before]!.areaKm2;
    const seenAfter = steps[after]?.areaKm2 ?? null;
    if (seenAfter !== null && claim.areaKm2 >= seenBefore && claim.areaKm2 <= seenAfter) {
      return {
        claim,
        verdict: "consistent",
        finding: `Falls between the passes either side: ${formatAcres(seenBefore)} before, ${formatAcres(seenAfter)} after.`,
      };
    }
    // Pixels straddling the edge make the outline overshoot by up to a pixel width all round.
    const edgeKm2 = (perimeterLength(frame, steps[before ?? 0]!.perimeter) * PIXEL_M) / 1e6;
    const gapKm2 = seenBefore - claim.areaKm2;
    const percent = Math.round((Math.abs(gapKm2) / seenBefore) * 100);
    if (gapKm2 > 0 && gapKm2 <= edgeKm2) {
      return {
        claim,
        verdict: "consistent",
        finding: `${percent}% under the satellite outline (${formatAcres(seenBefore)}), within what its 375 m edge pixels add.`,
      };
    }
    if (gapKm2 > 0 && gapKm2 <= edgeKm2 * 2) {
      return {
        claim,
        verdict: "strained",
        finding: `${percent}% under the satellite outline (${formatAcres(seenBefore)}). Edge pixels explain up to ${formatAcres(edgeKm2)} of the gap; the rest needs unburnt islands or a tighter ground map.`,
      };
    }
    return {
      claim,
      verdict: "inconsistent",
      finding: `Satellites outlined ${formatAcres(seenBefore)} by then; a ${percent}% gap is more than pixel size can explain.`,
    };
  }

  if (claim.distanceM !== null && claim.position !== null) {
    // Compare against the passes either side: the edge moved in between.
    const around = [before, before === null ? 0 : before + 1].filter(
      (k): k is number => k !== null && k < steps.length,
    );
    const gaps = around.map((k) => distanceToPolygons(frame, steps[k]!.perimeter, claim.position!));
    const nearest = Math.min(...gaps);
    if (Math.abs(nearest - claim.distanceM) <= PIXEL_M) {
      return {
        claim,
        verdict: "consistent",
        finding:
          nearest === 0
            ? `The satellite outline already covers this spot, but ${formatDistance(claim.distanceM)} is under one 375 m pixel: from orbit, "just short" and "on top" look the same.`
            : `Satellite edge ${formatDistance(nearest)} away at the nearest pass, within one pixel of the claim.`,
      };
    }
    return {
      claim,
      verdict: "inconsistent",
      finding: `Satellite edge ${formatDistance(nearest)} away at the nearest pass, more than a pixel from the claimed ${formatDistance(claim.distanceM)}.`,
    };
  }

  if (claim.position !== null) {
    const firstStep = steps[0];
    if (!firstStep || !firstSeenAt) {
      return { claim, verdict: "unverifiable", finding: "No satellite pass saw fire." };
    }
    const fromFirst = distanceToPolygons(frame, firstStep.perimeter, claim.position);
    const fromCentre = frame.distance(claim.position, firstSeenAt);
    const timeOk = firstStep.pass >= claim.time;
    const placeOk = fromFirst <= PIXEL_M * 2;
    return {
      claim,
      verdict: timeOk && placeOk ? "consistent" : "inconsistent",
      finding: timeOk
        ? `First pass after the report (≈${describeTime(firstStep.pass)}) saw fire ${formatDistance(fromCentre)} from the stated spot${placeOk ? "." : ", too far to be the same fire."}`
        : `Satellites saw fire before this time, so it started earlier than reported.`,
    };
  }
  return { claim, verdict: "unverifiable", finding: "The claim names no place or size to test." };
}

const EXPOSURE_KINDS = new Set(["town", "landmark", "water"]);
/** Places further than this from the final edge are not worth listing. */
const EXPOSURE_RADIUS_M = 3000;

function exposuresOf(incident: IncidentFile, frame: LocalFrame, burnSeverity: SeverityField): Exposure[] {
  const { steps } = incident;
  const final = steps.at(-1)?.perimeter ?? [];
  const results: Exposure[] = [];
  for (const place of incident.places) {
    if (!EXPOSURE_KINDS.has(place.kind)) continue;
    if (distanceToPolygons(frame, final, place.position) > EXPOSURE_RADIUS_M) continue;
    let burnedStep: number | null = null;
    let closestM = Infinity;
    let closestStep = 0;
    for (let k = 0; k < steps.length; k++) {
      const d = distanceToPolygons(frame, steps[k]!.perimeter, place.position);
      if (d < closestM - 1) {
        closestM = d;
        closestStep = k;
      }
      if (d === 0) {
        burnedStep = k;
        break;
      }
    }
    const dnbr = burnSeverity.at(place.position);
    results.push({ place, burnedStep, closestM, closestStep, dnbr, severity: severityClass(dnbr) });
  }
  return results.sort((a, b) => a.closestM - b.closestM || a.closestStep - b.closestStep);
}
