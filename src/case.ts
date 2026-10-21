import type { LngLat } from "./geo.ts";
import type { Mode } from "./physics/movement.ts";

/** A claim that a person was at a place at a time. Sightings in order form a track. */
export interface Sighting {
  readonly id: string;
  /** Short label shown on the pin. */
  readonly label: string;
  readonly title: string;
  /** Where the claim comes from, so it can be weighed. */
  readonly source: string;
  readonly kind: "call" | "cctv" | "social" | "statement";
  readonly position: LngLat;
  /** Claimed instant, epoch milliseconds. */
  readonly time: number;
  /** How the person reached this sighting from the previous one. */
  readonly arrival: Mode;
  readonly included: boolean;
}

/** A clip where a flash is seen before its bang is heard, fixing the camera's distance from the source. */
export interface SoundClip {
  readonly id: string;
  readonly title: string;
  readonly source: string;
  /** Camera position. */
  readonly position: LngLat;
  readonly delayS: number;
  readonly delayUncertaintyS: number;
  readonly included: boolean;
}

/** Shadow direction measured in footage attached to a sighting. */
export interface ShadowClip {
  readonly id: string;
  readonly sightingId: string;
  readonly title: string;
  readonly source: string;
  /** Bearing the measured shadows point along the ground, degrees from north. */
  readonly measuredBearing: number;
  readonly toleranceDegrees: number;
  readonly included: boolean;
}

export interface CrowdZone {
  readonly id: string;
  readonly title: string;
  readonly source: string;
  readonly polygon: readonly LngLat[];
  readonly people: number;
  readonly included: boolean;
}

export interface CaseFile {
  readonly id: string;
  readonly title: string;
  readonly place: string;
  readonly dateLabel: string;
  readonly disclaimer: string;
  /** Local time = UTC + this offset. Kept fixed so the case reads the same in any timezone. */
  readonly utcOffsetMinutes: number;
  readonly temperatureC: number;
  /** Epoch ms of local midnight on the day of the incident. */
  readonly dayStart: number;
  readonly window: { readonly start: number; readonly end: number };
  /** Sighting whose position is the claimed origin of the sound evidence. */
  readonly siteId: string;
  readonly sightings: readonly Sighting[];
  readonly sounds: readonly SoundClip[];
  readonly shadows: readonly ShadowClip[];
  readonly crowd: CrowdZone;
}

const UTC_OFFSET_MINUTES = 60;
const DAY_START = Date.UTC(2026, 2, 14) - UTC_OFFSET_MINUTES * 60_000;

/** Local clock time on the case day, as epoch ms. */
function at(hours: number, minutes: number, seconds = 0): number {
  return DAY_START + ((hours * 60 + minutes) * 60 + seconds) * 1000;
}

/**
 * A fictional training case placed on real Rotterdam streets. Every claim, clip
 * and source here is invented; the streets, sun and speed of sound are not.
 */
export const BINNENROTTE: CaseFile = {
  id: "0412",
  title: "The Binnenrotte blast",
  place: "Rotterdam, NL",
  dateLabel: "Sat 14 Mar 2026",
  disclaimer: "Training scenario. Events, people and sources are fictional; streets, sun and physics are real.",
  utcOffsetMinutes: UTC_OFFSET_MINUTES,
  temperatureC: 9,
  dayStart: DAY_START,
  window: { start: at(14, 0), end: at(14, 11) },
  siteId: "blast",
  sightings: [
    {
      id: "blast",
      label: "Blast",
      title: "Explosion at Binnenrotte market",
      source: "112 call log, cited in police statement at 15:10",
      kind: "call",
      position: [4.487061, 51.921067],
      time: at(14, 2, 10),
      arrival: "foot",
      included: true,
    },
    {
      id: "beurs",
      label: "CCTV · Beurs",
      title: "Suspect enters Beurs metro",
      source: "Police statement at 15:10, CCTV still released",
      kind: "cctv",
      position: [4.480754, 51.918534],
      time: at(14, 5, 30),
      arrival: "foot",
      included: true,
    },
    {
      id: "bridge",
      label: "Viral clip",
      title: "“Suspect sprinting across Erasmusbrug”",
      source: "Anonymous repost, 212k views. Caption claims 14:07",
      kind: "social",
      position: [4.486542, 51.909075],
      time: at(14, 7),
      arrival: "foot",
      included: true,
    },
    {
      id: "centraal",
      label: "Arrest",
      title: "Arrested on Stationsplein, Centraal",
      source: "Police statement at 15:10: “boarded the metro at Beurs”",
      kind: "statement",
      position: [4.469313, 51.923995],
      time: at(14, 9),
      arrival: "transit",
      included: true,
    },
  ],
  sounds: [
    {
      id: "dashcam",
      title: "Dashcam, Museumpark",
      source: "Driver upload. Flash at 0:11.20, bang at 0:14.64",
      position: [4.473674, 51.914737],
      delayS: 3.44,
      delayUncertaintyS: 0.05,
      included: true,
    },
    {
      id: "balcony",
      title: "Balcony video, Oude Haven",
      source: "Telegram forward. Flash at 0:03.10, bang at 0:04.73",
      position: [4.493124, 51.91785],
      delayS: 1.63,
      delayUncertaintyS: 0.05,
      included: true,
    },
  ],
  shadows: [
    {
      id: "bridge-shadow",
      sightingId: "bridge",
      title: "Shadows in the viral clip",
      source: "Measured on frame 0:04 from lamp posts and walkers",
      measuredBearing: 48,
      toleranceDegrees: 4,
      included: true,
    },
  ],
  crowd: {
    id: "market",
    title: "Saturday market crowd",
    source: "Typical Saturday attendance, estimated",
    polygon: [
      [4.4864, 51.9203],
      [4.488, 51.9202],
      [4.4889, 51.9226],
      [4.4876, 51.9228],
    ],
    people: 3000,
    included: true,
  },
};
