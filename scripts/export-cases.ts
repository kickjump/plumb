/**
 * Writes the two bundled cases in the Plumb contract format (`cases/<id>/`),
 * from the data the web app already uses, so nothing is retyped by hand.
 *
 *   node scripts/export-cases.ts
 */
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { BINNENROTTE, type Sighting } from "../src/case.ts";
import type { Account, Assertion, Case, Claim, Mode, RenderJob, Source, SourceKind } from "../src/contract.ts";
import { parseIncident } from "../src/incident/data.ts";

const CONTRACT = "0.1.0";
const WATERMARK = "Reenactment from a simulation, not footage";
const ROOT = new URL("../", import.meta.url);

async function write(path: string, value: unknown): Promise<void> {
  const url = new URL(path, ROOT);
  await mkdir(new URL("./", url), { recursive: true });
  await writeFile(url, `${JSON.stringify(value, null, 2)}\n`);
  console.log(`wrote ${path}`);
}

// Binnenrotte ------------------------------------------------------------------

const SIGHTING_SOURCE: Record<Sighting["kind"], SourceKind> = {
  call: "official",
  cctv: "camera",
  social: "social",
  statement: "official",
};

const MODE: Record<Sighting["arrival"], Mode> = { foot: "foot", bicycle: "bicycle", transit: "transit" };

function binnenrotte(): Case {
  const file = BINNENROTTE;
  const site = file.sightings.find((s) => s.id === file.siteId);
  if (!site) throw new Error("Binnenrotte has no site sighting");
  const sources: Source[] = [
    ...file.sightings.map((s): Source => ({ id: `source:${s.id}`, name: s.source, kind: SIGHTING_SOURCE[s.kind] })),
    ...file.sounds.map((c): Source => ({ id: `source:${c.id}`, name: c.source, kind: "camera" })),
    ...file.shadows.map((c): Source => ({
      id: `source:${c.id}`,
      name: c.source,
      kind: "camera",
      derivedFrom: [`source:${c.sightingId}`],
    })),
    { id: `source:${file.crowd.id}`, name: file.crowd.source, kind: "witness" },
  ];
  const claims: Claim[] = [
    ...file.sightings.map((s): Claim => ({
      id: s.id,
      statement: s.title,
      source: `source:${s.id}`,
      assertion: {
        type: "presence",
        subject: "suspect",
        place: { position: [s.position[0], s.position[1]], uncertaintyM: 10 },
        time: { at: s.time, uncertaintyS: 5 },
        arrival: MODE[s.arrival],
      },
    })),
    ...file.sounds.map((c): Claim => ({
      id: c.id,
      statement: c.title,
      source: `source:${c.id}`,
      assertion: {
        type: "flash-to-bang",
        camera: { position: [c.position[0], c.position[1]], uncertaintyM: 10 },
        delayS: c.delayS,
        delayUncertaintyS: c.delayUncertaintyS,
        site: [site.position[0], site.position[1]],
      },
    })),
    ...file.shadows.map((c): Claim => {
      const sighting = file.sightings.find((s) => s.id === c.sightingId);
      if (!sighting) throw new Error(`Shadow ${c.id} cites unknown sighting ${c.sightingId}`);
      return {
        id: c.id,
        statement: c.title,
        source: `source:${c.id}`,
        assertion: {
          type: "shadow-bearing",
          place: [sighting.position[0], sighting.position[1]],
          bearingDeg: c.measuredBearing,
          toleranceDeg: c.toleranceDegrees,
          claimedTime: { at: sighting.time, uncertaintyS: 60 },
        },
      };
    }),
  ];
  const evidenceClaims = ["blast", "beurs", "centraal", ...file.sounds.map((c) => c.id)];
  const accounts: Account[] = [
    {
      id: "police",
      caseId: "binnenrotte",
      title: "Police statement: boarded the metro at Beurs",
      accepts: evidenceClaims,
      assumptions: ["The CCTV still and the arrest time are accurate to the minute."],
    },
    {
      id: "viral",
      caseId: "binnenrotte",
      title: "The viral clip is genuine",
      accepts: [...evidenceClaims.slice(0, 2), "bridge", "centraal", ...file.sounds.map((c) => c.id), "bridge-shadow"],
      assumptions: ["The viral clip shows the suspect and its caption time is right."],
    },
  ];
  return {
    contract: CONTRACT,
    id: "binnenrotte",
    title: file.title,
    placeName: file.place,
    bbox: [4.458, 51.904, 4.497, 51.928],
    window: file.window,
    timeZone: "Europe/Amsterdam",
    disclaimer: file.disclaimer,
    world: {
      streets: "../../public/data/rotterdam-centre.streets.json",
      temperatureC: file.temperatureC,
      crowds: [
        {
          id: file.crowd.id,
          polygon: [
            ...file.crowd.polygon.map((p): [number, number] => [p[0], p[1]]),
            [file.crowd.polygon[0]![0], file.crowd.polygon[0]![1]],
          ],
          people: file.crowd.people,
          source: `source:${file.crowd.id}`,
        },
      ],
    },
    sources,
    evidence: [],
    claims,
    accounts,
  };
}

// Bobcat -------------------------------------------------------------------------

async function bobcat(): Promise<Case> {
  const incident = parseIncident(JSON.parse(await readFile(new URL("public/data/bobcat/incident.json", ROOT), "utf8")));
  const sources: Source[] = [
    {
      id: "source:feds",
      name: incident.sources[0]?.name ?? "NASA FEDS",
      kind: "sensor",
      url: incident.sources[0]?.url,
    },
  ];
  const sourceFor = (name: string, url: string): string => {
    const existing = sources.find((s) => s.name === name);
    if (existing) return existing.id;
    const id = `source:${sources.length}`;
    const kind: SourceKind = /angeles national forest|edison/i.test(name) ? "official" : "media";
    sources.push({ id, name, kind, url });
    return id;
  };
  const claims = incident.claims.map((claim): Claim => {
    const time = { at: Math.round(claim.time), uncertaintyS: 600 };
    const place = claim.position
      ? { position: [claim.position[0], claim.position[1]] as [number, number], uncertaintyM: 100 }
      : null;
    let assertion: Assertion;
    if (claim.distanceM !== null && place) {
      assertion = { type: "proximity", subject: "the fire", place, distanceM: claim.distanceM, time };
    } else if (claim.areaKm2 !== null) {
      assertion = { type: "area", subject: "the fire", areaKm2: claim.areaKm2, time };
    } else if (place) {
      assertion = { type: "start", subject: "the fire", place, time };
    } else {
      throw new Error(`Claim ${claim.id} has nothing testable`);
    }
    return { id: claim.id, statement: claim.text, source: sourceFor(claim.source.name, claim.source.url), assertion };
  });
  const first = incident.steps[0]!.pass;
  const last = incident.steps.at(-1)!.pass;
  return {
    contract: CONTRACT,
    id: "bobcat",
    title: incident.name,
    placeName: incident.place,
    bbox: [...incident.bbox],
    window: { start: Math.round(first - 6 * 3_600_000), end: Math.round(last) },
    timeZone: incident.timeZone,
    world: { incident: "../../public/data/bobcat/incident.json" },
    sources,
    evidence: [],
    claims,
    accounts: [
      {
        id: "reported",
        caseId: "bobcat",
        title: "The reported record",
        accepts: claims.map((c) => c.id),
        assumptions: ["News reports quote official figures accurately."],
      },
    ],
  };
}

// Example render job -------------------------------------------------------------

function exampleRender(file: Case): RenderJob {
  const at = (id: string): Claim => {
    const claim = file.claims.find((c) => c.id === id);
    if (!claim) throw new Error(`No claim ${id}`);
    return claim;
  };
  const presence = (id: string): { at: number; position: [number, number] } => {
    const assertion = at(id).assertion;
    if (assertion.type !== "presence") throw new Error(`${id} is not a presence`);
    return { at: assertion.time.at, position: assertion.place.position };
  };
  const track = ["blast", "beurs", "bridge", "centraal"].map(presence);
  return {
    output: "out/binnenrotte-viral.mp4",
    scene: {
      contract: CONTRACT,
      caseId: file.id,
      accountId: "viral",
      title: "The viral clip is genuine?",
      watermark: WATERMARK,
      stage: { type: "streets", streets: file.world.streets ?? "" },
      window: file.window,
      timeZone: file.timeZone,
      durationS: 24,
      fps: 30,
      size: [1920, 1080],
      actors: [{ id: "suspect", label: "Suspect (role)", keyframes: track, grade: "breaks" }],
      markers: ["blast", "beurs", "bridge", "centraal"].map((id) => ({
        id,
        label: at(id).statement,
        position: presence(id).position,
        from: presence(id).at,
        grade: id === "bridge" ? "breaks" : "holds",
      })),
      camera: [
        { atS: 0, target: [4.482, 51.917], distanceM: 4200, bearingDeg: -20, tiltDeg: 50 },
        { atS: 10, target: [4.484, 51.913], distanceM: 2400, bearingDeg: 10, tiltDeg: 55 },
        { atS: 24, target: [4.478, 51.918], distanceM: 3600, bearingDeg: -10, tiltDeg: 45 },
      ],
      captions: [
        { fromS: 0, toS: 6, text: "14:02 Explosion at the Binnenrotte market" },
        { fromS: 6, toS: 12, text: "14:05:30 CCTV puts the suspect at Beurs metro" },
        { fromS: 12, toS: 18, text: "14:07 The viral clip claims a sprint across the Erasmusbrug" },
      ],
      verdict: {
        fromS: 18,
        grade: "breaks",
        headline: "The viral clip cannot show the suspect at 14:07",
        reasons: [
          "Beurs to the bridge needs a pace no person can hold.",
          "The clip's own shadows date it later than its caption.",
        ],
        assumptions: ["The CCTV time at Beurs is right."],
      },
    },
  };
}

const rotterdam = binnenrotte();
const fire = await bobcat();
await write("cases/binnenrotte/case.json", rotterdam);
await write("cases/bobcat/case.json", fire);
for (const account of [...(rotterdam.accounts ?? []), ...(fire.accounts ?? [])]) {
  await write(`cases/${account.caseId}/accounts/${account.id}.json`, account);
}
await write("schemas/examples/render-job.binnenrotte.json", exampleRender(rotterdam));
