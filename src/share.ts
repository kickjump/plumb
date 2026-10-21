import type { CaseFile } from "./case.ts";
import { MODES, type Mode } from "./physics/movement.ts";

/**
 * Compact, URL-safe snapshot of an investigator's edits to a case: where pins
 * were moved, how claims were re-timed, which evidence is switched off. Anyone
 * opening the link sees the same threads.
 */
interface Snapshot {
  /** `[id, lng, lat, seconds after window start, mode, included]` per sighting. */
  readonly s: readonly (readonly [string, number, number, number, Mode, 0 | 1])[];
  /** Excluded sound, shadow and crowd ids. */
  readonly x: readonly string[];
  readonly people: number;
}

const PREFIX = "#case=";

export function encodeCase(file: CaseFile): string {
  const snapshot: Snapshot = {
    s: file.sightings.map((s) => [
      s.id,
      round(s.position[0]),
      round(s.position[1]),
      Math.round((s.time - file.window.start) / 1000),
      s.arrival,
      s.included ? 1 : 0,
    ]),
    x: [...file.sounds, ...file.shadows, file.crowd].filter((e) => !e.included).map((e) => e.id),
    people: file.crowd.people,
  };
  const bytes = new TextEncoder().encode(JSON.stringify(snapshot));
  const base64 = btoa(String.fromCharCode(...bytes));
  return PREFIX + base64.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** Apply a snapshot from `hash` to `file`. Returns `file` unchanged when the hash is absent or invalid. */
export function decodeCase(file: CaseFile, hash: string): CaseFile {
  if (!hash.startsWith(PREFIX)) return file;
  let snapshot: unknown;
  try {
    const base64 = hash.slice(PREFIX.length).replace(/-/g, "+").replace(/_/g, "/");
    const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
    snapshot = JSON.parse(new TextDecoder().decode(bytes));
  } catch {
    // A mangled link should open the original case rather than fail to load.
    return file;
  }
  if (!isSnapshot(snapshot)) return file;

  const excluded = new Set(snapshot.x);
  const bySighting = new Map(snapshot.s.map((entry) => [entry[0], entry]));
  return {
    ...file,
    sightings: file.sightings.map((s) => {
      const entry = bySighting.get(s.id);
      if (!entry) return s;
      const [, lng, lat, seconds, arrival, included] = entry;
      return {
        ...s,
        position: [lng, lat],
        time: file.window.start + seconds * 1000,
        arrival,
        included: included === 1,
      };
    }),
    sounds: file.sounds.map((c) => ({ ...c, included: !excluded.has(c.id) })),
    shadows: file.shadows.map((c) => ({ ...c, included: !excluded.has(c.id) })),
    crowd: { ...file.crowd, people: snapshot.people, included: !excluded.has(file.crowd.id) },
  };
}

function round(value: number): number {
  return Math.round(value * 1e6) / 1e6;
}

function isSnapshot(value: unknown): value is Snapshot {
  if (typeof value !== "object" || value === null) return false;
  const { s, x, people } = value as Record<string, unknown>;
  return (
    Array.isArray(s) &&
    s.every(
      (e: unknown) =>
        Array.isArray(e) &&
        e.length === 6 &&
        typeof e[0] === "string" &&
        Number.isFinite(e[1]) &&
        Number.isFinite(e[2]) &&
        Number.isFinite(e[3]) &&
        (MODES as readonly unknown[]).includes(e[4]) &&
        (e[5] === 0 || e[5] === 1),
    ) &&
    Array.isArray(x) &&
    x.every((id: unknown) => typeof id === "string") &&
    typeof people === "number" &&
    people >= 0 &&
    Number.isFinite(people)
  );
}
