import type { CaseFile, CrowdZone, ShadowClip, Sighting, SoundClip } from "./case.ts";
import { circleIntersections, distance, pointInPolygon, polygonArea, type LngLat } from "./geo.ts";
import {
  buildGraph,
  edgeMidpoint,
  nearestNode,
  nodePosition,
  routeTo,
  shortestPaths,
  type RawStreetGraph,
  type StreetGraph,
} from "./graph.ts";
import { crowdSpeedFactor, legPhysics, type LegPhysics, type Mode } from "./physics/movement.ts";
import { soundRange, type SoundRange } from "./physics/sound.ts";
import { shadowBearing, shadowTimeWindows, sunPosition, type TimeWindow } from "./physics/sun.ts";

/** Slowest a crowd can make someone, as a fraction of free speed. Avoids infinite costs at jam density. */
const MIN_CROWD_FACTOR = 0.05;

export interface CrowdAnalysis {
  readonly zone: CrowdZone;
  readonly area: number;
  readonly density: number;
  readonly speedFactor: number;
}

export interface LegAnalysis {
  readonly from: Sighting;
  readonly to: Sighting;
  readonly mode: Mode;
  /** The fastest street route, starting and ending exactly at the pins. */
  readonly path: readonly LngLat[];
  readonly physics: LegPhysics;
}

export interface SoundAnalysis {
  readonly clip: SoundClip;
  readonly range: SoundRange;
  /** Straight-line distance from camera to the claimed site. */
  readonly distanceToSite: number;
  /** Whether the claimed site sits inside the ring's band. */
  readonly consistent: boolean;
}

export interface RingFix {
  /** Where the rings cross: two places, unless they just touch. */
  readonly points: readonly LngLat[];
  /** The crossing closest to the claimed site. */
  readonly nearest: LngLat;
  /** Distance from the claimed site to the nearest ring intersection. */
  readonly missDistance: number;
}

export interface ShadowAnalysis {
  readonly clip: ShadowClip;
  readonly sighting: Sighting;
  /** Shadow bearing the sun would cast at the claimed time. */
  readonly expectedBearing: number;
  readonly windows: readonly TimeWindow[];
  /** Signed ms from the claimed time to the nearest matching window (0 when inside one). */
  readonly offset: number;
  readonly consistent: boolean;
}

export interface Analysis {
  readonly track: readonly Sighting[];
  readonly legs: readonly LegAnalysis[];
  readonly sounds: readonly SoundAnalysis[];
  readonly ringFix: RingFix | undefined;
  readonly shadows: readonly ShadowAnalysis[];
  readonly crowd: CrowdAnalysis;
}

/** Street routing with crowd-aware edge weights, cached for interactive dragging. */
export class Router {
  readonly graph: StreetGraph;
  private weightKey = "";
  private weights: Float64Array;
  /** Graph routes between snapped nodes, keyed `source:target`; `null` when unreachable. */
  private readonly routes = new Map<string, { nodes: LngLat[]; length: number; cost: number } | null>();

  constructor(raw: RawStreetGraph) {
    this.graph = buildGraph(raw);
    this.weights = this.graph.edgeLength;
  }

  /** Edge weights in metres of free-flow travel: physical length stretched inside the crowd. */
  weightsFor(crowd: CrowdAnalysis): Float64Array {
    const key = crowd.zone.included ? `${crowd.zone.people}:${crowd.zone.polygon.flat().join(",")}` : "none";
    if (key === this.weightKey) return this.weights;
    const { graph } = this;
    const weights = new Float64Array(graph.edgeLength);
    if (crowd.zone.included && crowd.speedFactor < 1) {
      const factor = Math.max(MIN_CROWD_FACTOR, crowd.speedFactor);
      for (let e = 0; e < graph.edgeCount; e++) {
        if (pointInPolygon(edgeMidpoint(graph, e), crowd.zone.polygon)) weights[e] = graph.edgeLength[e]! / factor;
      }
    }
    this.weightKey = key;
    this.weights = weights;
    this.routes.clear();
    return weights;
  }

  /**
   * Seconds to reach every node from `from` at `speed` m/s, slowed by the crowd.
   * Nodes beyond `limitS` stay infinite. Drives the reachability bloom.
   */
  arrivalTimes(from: LngLat, speed: number, crowd: CrowdAnalysis, limitS: number): Float64Array {
    const { graph } = this;
    const source = nearestNode(graph, from);
    const approach = distance(from, nodePosition(graph, source));
    const tree = shortestPaths(graph, source, this.weightsFor(crowd), { limit: limitS * speed });
    return tree.cost.map((metres) => (metres + approach) / speed);
  }

  route(from: LngLat, to: LngLat, crowd: CrowdAnalysis): { path: LngLat[]; length: number; effectiveLength: number } {
    const weights = this.weightsFor(crowd);
    const { graph } = this;
    const source = nearestNode(graph, from);
    const target = nearestNode(graph, to);
    const key = `${source}:${target}`;
    let core = this.routes.get(key);
    if (core === undefined) {
      const route = routeTo(graph, shortestPaths(graph, source, weights, { target }), target);
      core = route
        ? { nodes: route.nodes.map((n) => nodePosition(graph, n)), length: route.length, cost: route.cost }
        : null;
      this.routes.set(key, core);
    }
    if (!core) return { path: [from, to], length: distance(from, to), effectiveLength: distance(from, to) };
    const approach = distance(from, nodePosition(graph, source)) + distance(nodePosition(graph, target), to);
    return { path: [from, ...core.nodes, to], length: core.length + approach, effectiveLength: core.cost + approach };
  }
}

export function analyseCrowd(zone: CrowdZone): CrowdAnalysis {
  const area = polygonArea(zone.polygon);
  const density = zone.included && area > 0 ? zone.people / area : 0;
  return { zone, area, density, speedFactor: crowdSpeedFactor(density) };
}

export function analyse(file: CaseFile, router: Router): Analysis {
  const crowd = analyseCrowd(file.crowd);
  const track = file.sightings.filter((s) => s.included).toSorted((a, b) => a.time - b.time);

  const legs: LegAnalysis[] = [];
  for (let i = 1; i < track.length; i++) {
    const from = track[i - 1]!;
    const to = track[i]!;
    const route = router.route(from.position, to.position, crowd);
    const available = (to.time - from.time) / 1000;
    legs.push({
      from,
      to,
      mode: to.arrival,
      path: route.path,
      physics: legPhysics(route.length, route.effectiveLength, available, to.arrival),
    });
  }

  const site = file.sightings.find((s) => s.id === file.siteId);
  const sounds = file.sounds
    .filter((clip) => clip.included)
    .map((clip): SoundAnalysis => {
      const range = soundRange(clip.delayS, clip.delayUncertaintyS, file.temperatureC);
      const distanceToSite = site ? distance(clip.position, site.position) : Number.NaN;
      return { clip, range, distanceToSite, consistent: Math.abs(distanceToSite - range.radius) <= range.uncertainty };
    });

  return {
    track,
    legs,
    sounds,
    ringFix: site ? fixFromRings(sounds, site.position) : undefined,
    shadows: file.shadows.filter((c) => c.included).flatMap((clip) => analyseShadow(file, clip)),
    crowd,
  };
}

function fixFromRings(sounds: readonly SoundAnalysis[], site: LngLat): RingFix | undefined {
  const [first, second] = sounds;
  if (!first || !second) return undefined;
  const points = circleIntersections(
    first.clip.position,
    first.range.radius,
    second.clip.position,
    second.range.radius,
  );
  const [nearest] = points.toSorted((a, b) => distance(a, site) - distance(b, site));
  if (!nearest) return undefined;
  return { points, nearest, missDistance: distance(nearest, site) };
}

function analyseShadow(file: CaseFile, clip: ShadowClip): ShadowAnalysis[] {
  const sighting = file.sightings.find((s) => s.id === clip.sightingId);
  if (!sighting) return [];
  const expectedBearing = shadowBearing(sunPosition(sighting.time, sighting.position));
  const windows = shadowTimeWindows(file.dayStart, sighting.position, clip.measuredBearing, clip.toleranceDegrees);
  let offset = Number.POSITIVE_INFINITY;
  for (const window of windows) {
    const candidate =
      sighting.time < window.start
        ? window.start - sighting.time
        : sighting.time > window.end
          ? window.end - sighting.time
          : 0;
    if (Math.abs(candidate) < Math.abs(offset)) offset = candidate;
  }
  return [{ clip, sighting, expectedBearing, windows, offset, consistent: offset === 0 }];
}
