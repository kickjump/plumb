/**
 * Pure timing for reenactments: which instant of the event each video frame shows,
 * where the camera is, and where each actor is along its simulated path.
 */
import type { Actor, CameraKey, Grade, LngLat, SceneSpec } from "../contract.ts";

/** The title card shows over the first seconds of the story. */
export const TITLE_S = 3;

const METRES_PER_DEGREE = 111_320;

export function frameCount(spec: SceneSpec): number {
  return Math.round(spec.durationS * spec.fps);
}

export function videoSeconds(spec: SceneSpec, frame: number): number {
  return frame / spec.fps;
}

/** Seconds of video in which the event plays out: from the start until the verdict card. */
function storySpan(spec: SceneSpec): { from: number; to: number } {
  return { from: 0, to: Math.max(spec.verdict.fromS, 1) };
}

/** The event instant (epoch ms) shown at `seconds` of video; holds at the ends. */
export function sceneTime(spec: SceneSpec, seconds: number): number {
  const { from, to } = storySpan(spec);
  const t = Math.min(Math.max((seconds - from) / (to - from), 0), 1);
  return spec.window.start + t * (spec.window.end - spec.window.start);
}

/** Which part of the video a moment belongs to. */
export type Phase = "title" | "story" | "verdict";

export function phaseAt(spec: SceneSpec, seconds: number): Phase {
  if (seconds >= storySpan(spec).to) return "verdict";
  return seconds < Math.min(TITLE_S, spec.verdict.fromS / 3) ? "title" : "story";
}

function smooth(t: number): number {
  return t * t * (3 - 2 * t);
}

function lerpAngle(a: number, b: number, t: number): number {
  const delta = ((((b - a) % 360) + 540) % 360) - 180;
  return a + delta * t;
}

/** Camera pose at `seconds`, eased between keys. */
export function cameraAt(keys: readonly CameraKey[], seconds: number): CameraKey | null {
  const first = keys[0];
  if (!first) return null;
  if (seconds <= first.atS) return first;
  for (let i = 1; i < keys.length; i++) {
    const a = keys[i - 1]!;
    const b = keys[i]!;
    if (seconds <= b.atS) {
      const t = smooth((seconds - a.atS) / Math.max(b.atS - a.atS, 1e-9));
      return {
        atS: seconds,
        target: [a.target[0] + (b.target[0] - a.target[0]) * t, a.target[1] + (b.target[1] - a.target[1]) * t],
        distanceM: a.distanceM * (b.distanceM / a.distanceM) ** t,
        bearingDeg: lerpAngle(a.bearingDeg, b.bearingDeg, t),
        tiltDeg: a.tiltDeg + (b.tiltDeg - a.tiltDeg) * t,
      };
    }
  }
  return keys.at(-1) ?? null;
}

function metres(a: LngLat, b: LngLat): number {
  const cos = Math.cos((((a[1] + b[1]) / 2) * Math.PI) / 180);
  return Math.hypot((b[0] - a[0]) * METRES_PER_DEGREE * cos, (b[1] - a[1]) * METRES_PER_DEGREE);
}

function same(a: LngLat, b: LngLat): boolean {
  return Math.abs(a[0] - b[0]) < 1e-9 && Math.abs(a[1] - b[1]) < 1e-9;
}

/** One stretch of an actor's path between two keyframes. */
export interface Stretch {
  readonly from: number;
  readonly to: number;
  readonly points: readonly LngLat[];
  /** Cumulative distance along `points`, metres. */
  readonly along: readonly number[];
}

/**
 * Splits an actor's path at its keyframes. The engine writes the path as consecutive leg
 * paths, each starting and ending exactly at a keyframe position.
 */
export function stretches(actor: Actor): Stretch[] {
  const result: Stretch[] = [];
  const path = actor.path ?? [];
  let cursor = 0;
  for (let k = 1; k < actor.keyframes.length; k++) {
    const start = actor.keyframes[k - 1]!;
    const end = actor.keyframes[k]!;
    let i = cursor;
    while (i < path.length && !same(path[i]!, start.position)) i++;
    let j = i + 1;
    while (j < path.length && !same(path[j]!, end.position)) j++;
    const points = i < path.length && j < path.length ? path.slice(i, j + 1) : [start.position, end.position];
    cursor = Math.min(j + 1, path.length);
    const along = [0];
    for (let p = 1; p < points.length; p++) along.push(along[p - 1]! + metres(points[p - 1]!, points[p]!));
    result.push({ from: start.at, to: end.at, points, along });
  }
  return result;
}

/** Where the actor is at `time`, and the path it has covered so far, per stretch. */
export function actorAt(
  stretchList: readonly Stretch[],
  time: number,
): { position: LngLat | null; covered: LngLat[][] } {
  const covered: LngLat[][] = [];
  let position: LngLat | null = null;
  for (const stretch of stretchList) {
    if (time < stretch.from) break;
    const total = stretch.along.at(-1) ?? 0;
    const t = stretch.to > stretch.from ? Math.min((time - stretch.from) / (stretch.to - stretch.from), 1) : 1;
    const target = total * t;
    const points: LngLat[] = [stretch.points[0]!];
    for (let p = 1; p < stretch.points.length; p++) {
      const before = stretch.along[p - 1]!;
      const after = stretch.along[p]!;
      if (after <= target) {
        points.push(stretch.points[p]!);
        continue;
      }
      const f = after > before ? (target - before) / (after - before) : 0;
      const a = stretch.points[p - 1]!;
      const b = stretch.points[p]!;
      points.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
      break;
    }
    covered.push(points);
    position = points.at(-1) ?? null;
  }
  return { position, covered };
}

/** The grade each stretch is drawn in: the grade of the movement it shows. */
export function stretchGrades(actor: Actor): Grade[] {
  return actor.keyframes.slice(1).map((keyframe) => keyframe.grade ?? actor.grade);
}

export const GRADE_COLOUR: Record<Grade, string> = {
  holds: "#3fb27f",
  strained: "#f4a62a",
  breaks: "#ff4b3e",
  unverifiable: "#8d9198",
};
