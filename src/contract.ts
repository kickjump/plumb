/**
 * Plumb contract types, generated from schemas/*.schema.json by
 * scripts/contract-types.ts. Do not edit by hand: change the Rust types in
 * crates/plumb-core/src/model.rs and regenerate.
 */
/* eslint-disable */

/**
 * What a claim asserts, in a form the engine can test.
 */
export type Assertion =
  | {
      arrival: Mode;
      place: Place;
      /**
       * A role, e.g. "suspect".
       */
      subject: string;
      time: When;
      type: "presence";
    }
  | {
      camera: Place;
      /**
       * Seconds between flash and bang.
       */
      delayS: number;
      /**
       * Plus or minus, seconds.
       */
      delayUncertaintyS: number;
      site: LngLat;
      type: "flash-to-bang";
    }
  | {
      /**
       * Bearing the shadows point along the ground, degrees from north.
       */
      bearingDeg: number;
      claimedTime: When;
      place: LngLat;
      /**
       * Plus or minus, degrees.
       */
      toleranceDeg: number;
      type: "shadow-bearing";
    }
  | {
      place: Place;
      /**
       * A role, e.g. "the fire".
       */
      subject: string;
      time: When;
      type: "start";
    }
  | {
      /**
       * Claimed area, km².
       */
      areaKm2: number;
      /**
       * A role, e.g. "the fire".
       */
      subject: string;
      time: When;
      type: "area";
    }
  | {
      /**
       * Claimed closest distance, metres.
       */
      distanceM: number;
      place: Place;
      /**
       * A role, e.g. "the fire".
       */
      subject: string;
      time: When;
      type: "proximity";
    };

/**
 * How someone got from the previous claimed position to this one.
 */
export type Mode = "foot" | "bicycle" | "transit" | "vehicle";

/**
 * A point on the ground: `[lng, lat]` in WGS84 degrees.
 *
 * @minItems 2
 * @maxItems 2
 */
export type LngLat = [number, number];

/**
 * One version of events: the claims it accepts plus its own hypotheses.
 */
export interface Account {
  /**
   * Ids of case claims this account holds true.
   */
  accepts: string[];
  /**
   * What has to be true for this account, in plain words.
   */
  assumptions?: string[];
  /**
   * The case this account is about.
   */
  caseId: string;
  /**
   * Extra assertions this account adds, e.g. "took the metro".
   */
  hypotheses?: Assertion[];
  /**
   * Stable id within the case.
   */
  id: string;
  /**
   * Short name, e.g. "The viral clip is genuine".
   */
  title: string;
}

/**
 * A place with how sure we are of it.
 */
export interface Place {
  position: LngLat;
  /**
   * One-sigma horizontal uncertainty, metres.
   */
  uncertaintyM?: number;
}

/**
 * An instant with how sure we are of it.
 */
export interface When {
  /**
   * Best estimate, epoch milliseconds UTC.
   */
  at: number;
  /**
   * Plus or minus, seconds.
   */
  uncertaintyS?: number;
}

/**
 * `[west, south, east, north]` in degrees.
 *
 * @minItems 4
 * @maxItems 4
 */
export type Bbox = [number, number, number, number];

/**
 * The format of an uploaded item.
 */
export type EvidenceKind = "image" | "video" | "audio" | "post" | "article" | "document" | "satellite";

/**
 * A rung of the verification ladder, in the order they are climbed.
 */
export type Rung = "integrity" | "metadata" | "physics" | "corroboration" | "recycling" | "synthetic";

/**
 * How an item fared on one rung.
 */
export type RungStatus = "pass" | "fail" | "inconclusive" | "not-run";

/**
 * What kind of thing a source is. Sensors are witnesses; media repeat claims.
 */
export type SourceKind = "sensor" | "camera" | "witness" | "official" | "media" | "social" | "model";

/**
 * Everything known about one event.
 */
export interface Case {
  /**
   * Versions of events to test against each other.
   */
  accounts?: Account[];
  bbox: Bbox;
  /**
   * Things said to have happened.
   */
  claims: Claim[];
  /**
   * Contract version this file follows.
   */
  contract: string;
  /**
   * Shown wherever the case is shown, e.g. "Fictional training scenario".
   */
  disclaimer?: string | null;
  /**
   * Uploaded items.
   */
  evidence?: Evidence[];
  /**
   * Stable id, used in URLs and CLI arguments.
   */
  id: string;
  /**
   * Where, in words.
   */
  placeName: string;
  /**
   * Who said or recorded things.
   */
  sources: Source[];
  /**
   * IANA time zone for showing local times.
   */
  timeZone: string;
  /**
   * Headline.
   */
  title: string;
  window: TimeRange;
  world: World;
}

/**
 * Something someone said happened.
 */
export interface Claim {
  assertion: Assertion;
  /**
   * Evidence hashes the claim rests on.
   */
  evidence?: string[];
  /**
   * Stable id within the case.
   */
  id: string;
  /**
   * Id of the [`Source`] that said it.
   */
  source: string;
  /**
   * The words as said or published.
   */
  statement: string;
}

/**
 * An uploaded item, addressed by its content hash.
 */
export interface Evidence {
  /**
   * Size of the original, bytes.
   */
  bytes: number;
  /**
   * The case it was submitted to.
   */
  caseId: string;
  declared?: Declared;
  /**
   * Earlier item this is a copy of (same hash or near-duplicate).
   */
  duplicateOf?: string | null;
  extracted?: Extracted;
  kind: EvidenceKind;
  /**
   * IANA media type, e.g. `image/jpeg`.
   */
  mediaType: string;
  /**
   * Verification ladder, one entry per rung that has been considered.
   */
  provenance?: RungResult[];
  /**
   * When Plumb received it, epoch ms.
   */
  receivedAt: number;
  /**
   * Lowercase hex SHA-256 of the original bytes. The item's identity.
   */
  sha256: string;
}

/**
 * What the uploader says about an item. Never trusted on its own.
 */
export interface Declared {
  /**
   * The uploader's description.
   */
  description?: string | null;
  /**
   * Where the uploader says it was captured.
   */
  place?: Place | null;
  /**
   * Where it was found, for posts and articles.
   */
  sourceUrl?: string | null;
  /**
   * When the uploader says it was captured.
   */
  time?: When | null;
}

/**
 * What Plumb read from the item itself.
 */
export interface Extracted {
  /**
   * Camera or device model, when present.
   */
  device?: string | null;
  /**
   * Capture position from embedded metadata. Never served publicly.
   */
  place?: Place | null;
  /**
   * Capture time from embedded metadata.
   */
  time?: When | null;
}

/**
 * One rung's result for one evidence item.
 */
export interface RungResult {
  /**
   * One plain sentence on what was found.
   */
  note: string;
  rung: Rung;
  status: RungStatus;
}

/**
 * Who or what said or recorded something.
 */
export interface Source {
  /**
   * Sources this one copies or derives from. Copies are not independent witnesses.
   */
  derivedFrom?: string[];
  /**
   * Stable id within the case.
   */
  id: string;
  kind: SourceKind;
  /**
   * Human-readable name, e.g. "NASA FEDS (VIIRS 375 m)".
   */
  name: string;
  /**
   * Where to read or fetch it.
   */
  url?: string | null;
}

/**
 * A closed time range, epoch milliseconds UTC.
 */
export interface TimeRange {
  /**
   * End, inclusive.
   */
  end: number;
  /**
   * Start, inclusive.
   */
  start: number;
}

/**
 * The physical world a case happens in: files the engine reads, relative to the case.
 */
export interface World {
  /**
   * Crowds present during the case.
   */
  crowds?: CrowdZone[];
  /**
   * Satellite incident record (FEDS steps, terrain, weather).
   */
  incident?: string | null;
  /**
   * Compact street graph (`{ bbox, nodes, edges }`) for routing.
   */
  streets?: string | null;
  /**
   * Air temperature for sound speed, °C.
   */
  temperatureC?: number | null;
}

/**
 * A crowd that slows movement through an area.
 */
export interface CrowdZone {
  /**
   * Stable id.
   */
  id: string;
  /**
   * Estimated head count.
   */
  people: number;
  /**
   * Outer ring, closed.
   */
  polygon: LngLat[];
  /**
   * Id of the [`Source`] for the estimate.
   */
  source: string;
}

/**
 * How a claim or account fares against the evidence. Never "true".
 */
export type Grade = "holds" | "strained" | "breaks" | "unverifiable";

/**
 * Accounts ranked by how much evidence contradicts them.
 */
export interface Comparison {
  /**
   * The case.
   */
  caseId: string;
  /**
   * Best first.
   */
  ranking: RankedAccount[];
}

/**
 * One row of a [`Comparison`].
 */
export interface RankedAccount {
  /**
   * The account.
   */
  accountId: string;
  /**
   * Count of checks per grade.
   */
  counts: {
    [k: string]: number | undefined;
  };
  grade: Grade;
  /**
   * Its title.
   */
  title: string;
}

/**
 * The ground a reenactment is drawn on.
 */
export type Stage =
  | {
      /**
       * Street graph file, relative to the case.
       */
      streets: string;
      type: "streets";
    }
  | {
      /**
       * Incident file, relative to the case.
       */
      incident: string;
      type: "terrain";
    };

/**
 * A request to render a reenactment.
 */
export interface RenderJob {
  /**
   * Output file path (`.mp4`).
   */
  output: string;
  scene: SceneSpec;
  /**
   * Optional restyle after rendering.
   */
  stylise?: Stylise | null;
}

/**
 * Everything a renderer needs to draw a reenactment. Built by the engine from a
 * verdict, so the video can only show what the simulation contains.
 */
export interface SceneSpec {
  /**
   * The account shown.
   */
  accountId: string;
  /**
   * Moving things.
   */
  actors: Actor[];
  /**
   * Camera path.
   */
  camera: CameraKey[];
  /**
   * Narration on screen.
   */
  captions: Caption[];
  /**
   * The case.
   */
  caseId: string;
  /**
   * Contract version.
   */
  contract: string;
  /**
   * Video length, seconds.
   */
  durationS: number;
  /**
   * Frames per second.
   */
  fps: number;
  /**
   * Static pins (claims, cameras, sites).
   */
  markers: Marker[];
  /**
   * Output size, pixels `[width, height]`.
   *
   * @minItems 2
   * @maxItems 2
   */
  size: [number, number];
  stage: Stage;
  /**
   * IANA time zone for the on-screen clock.
   */
  timeZone: string;
  /**
   * Title card text.
   */
  title: string;
  verdict: VerdictCard;
  /**
   * Disclaimer burned into every frame.
   */
  watermark: string;
  window: TimeRange;
}

/**
 * Something that moves in the scene: a person, a vehicle, a fire front.
 */
export interface Actor {
  grade: Grade;
  /**
   * Stable id.
   */
  id: string;
  /**
   * Where it is when.
   */
  keyframes: Keyframe[];
  /**
   * A role label, never a private person's name.
   */
  label: string;
  /**
   * Ground path between keyframes (e.g. a street route), if not straight.
   */
  path?: LngLat[];
}

/**
 * Where an actor is at a moment of scene time.
 */
export interface Keyframe {
  /**
   * Scene time, epoch ms. Positions are interpolated along `path` between keyframes.
   */
  at: number;
  /**
   * Grade of the movement that arrives here; absent on the first keyframe.
   */
  grade?: Grade | null;
  position: LngLat;
}

/**
 * A camera pose at a moment of video time.
 */
export interface CameraKey {
  /**
   * Video time, seconds from the start.
   */
  atS: number;
  /**
   * View direction, degrees clockwise from north.
   */
  bearingDeg: number;
  /**
   * Distance from the target, metres.
   */
  distanceM: number;
  target: LngLat;
  /**
   * 0 looks straight down, 90 looks at the horizon.
   */
  tiltDeg: number;
}

/**
 * On-screen text for a span of video time.
 */
export interface Caption {
  /**
   * Start, seconds.
   */
  fromS: number;
  /**
   * The text.
   */
  text: string;
  /**
   * End, seconds.
   */
  toS: number;
}

/**
 * A pin with a label at a place and time.
 */
export interface Marker {
  /**
   * Shown from this scene time on.
   */
  from: number;
  /**
   * Grade of the claim it marks, if any.
   */
  grade?: Grade | null;
  /**
   * Stable id.
   */
  id: string;
  /**
   * Label text.
   */
  label: string;
  position: LngLat;
}

/**
 * The closing card: what the engine concluded and on what assumptions.
 */
export interface VerdictCard {
  /**
   * What must be true for the conclusion to hold.
   */
  assumptions: string[];
  /**
   * Video time the card appears, seconds. The event plays out before it.
   */
  fromS: number;
  grade: Grade;
  /**
   * One-line conclusion.
   */
  headline: string;
  /**
   * The decisive findings.
   */
  reasons: string[];
}

/**
 * Optional restyling of a finished render by a video model. The model may
 * change the look, never the content: no new actors, actions or objects.
 */
export interface Stylise {
  /**
   * Provider id, e.g. `veo`, `runway`, `local`.
   */
  provider: string;
  /**
   * Style direction, e.g. "documentary, overcast, handheld".
   */
  style: string;
}

/**
 * What a check tested.
 */
export type CheckKind = "movement" | "sound" | "shadow" | "satellite-start" | "satellite-area" | "satellite-proximity";

/**
 * The result of testing one account.
 */
export interface Verdict {
  /**
   * The account tested.
   */
  accountId: string;
  /**
   * Assumptions of the account and of the checks, deduplicated.
   */
  assumptions: string[];
  /**
   * Periods no observation covers.
   */
  blindSpots: BlindSpot[];
  /**
   * The case.
   */
  caseId: string;
  /**
   * Every check run.
   */
  checks: Check[];
  /**
   * Contract version.
   */
  contract: string;
  /**
   * Engine version that produced this, for reproducibility.
   */
  engine: string;
  grade: Grade;
  /**
   * One-line summary.
   */
  headline: string;
}

/**
 * A period nobody observed, so claims inside it cannot be tested.
 */
export interface BlindSpot {
  /**
   * Plain description, e.g. "Between satellite passes".
   */
  note: string;
  range: TimeRange;
}

/**
 * One deterministic test and its result.
 */
export interface Check {
  /**
   * What the check assumes, in plain words.
   */
  assumptions?: string[];
  /**
   * Claim ids involved.
   */
  claims: string[];
  /**
   * One plain sentence a person can read.
   */
  finding: string;
  grade: Grade;
  /**
   * Stable id within a verdict, e.g. `movement:beurs->bridge`.
   */
  id: string;
  kind: CheckKind;
  /**
   * The numbers behind the finding.
   */
  measurements?: {
    [k: string]: Measurement | undefined;
  };
}

/**
 * A number with its unit, so findings are machine-readable.
 */
export interface Measurement {
  /**
   * SI or plainly named unit: `m`, `s`, `m/s`, `deg`, `km2`.
   */
  unit: string;
  /**
   * The value.
   */
  value: number;
}
