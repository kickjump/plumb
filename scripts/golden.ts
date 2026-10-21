/**
 * Records the TypeScript engine's outputs for the bundled cases, so the Rust engine in
 * `crates/plumb-core` can be held to exact parity (`tests/parity.rs`).
 *
 *   node scripts/golden.ts
 */
import { readFile, writeFile } from "node:fs/promises";
import { analyse, Router } from "../src/analysis.ts";
import { BINNENROTTE, type CaseFile } from "../src/case.ts";
import type { RawStreetGraph } from "../src/graph.ts";
import { parseIncident } from "../src/incident/data.ts";
import { analyseIncident } from "../src/incident/findings.ts";
import { SeverityField } from "../src/incident/severity.ts";

const ROOT = new URL("../", import.meta.url);
const OUTPUT = new URL("crates/plumb-core/tests/golden.json", ROOT);

function isStreetGraph(value: unknown): value is RawStreetGraph {
  return typeof value === "object" && value !== null && "nodes" in value && "edges" in value && "bbox" in value;
}

const streets: unknown = JSON.parse(await readFile(new URL("public/data/rotterdam-centre.streets.json", ROOT), "utf8"));
if (!isStreetGraph(streets)) throw new Error("Street graph is malformed");
const router = new Router(streets);

function without(file: CaseFile, id: string): CaseFile {
  return { ...file, sightings: file.sightings.map((s) => (s.id === id ? { ...s, included: false } : s)) };
}

function streetRun(file: CaseFile) {
  const result = analyse(file, router);
  return {
    legs: result.legs.map((leg) => ({
      from: leg.from.id,
      to: leg.to.id,
      routeLength: leg.physics.routeLength,
      effectiveLength: leg.physics.effectiveLength,
      available: leg.physics.available,
      ratio: leg.physics.ratio,
      tension: leg.physics.tension,
    })),
    sounds: result.sounds.map((s) => ({
      id: s.clip.id,
      radius: s.range.radius,
      distanceToSite: s.distanceToSite,
      consistent: s.consistent,
    })),
    ringMiss: result.ringFix?.missDistance ?? null,
    shadows: result.shadows.map((s) => ({ id: s.clip.id, offsetMs: s.offset, consistent: s.consistent })),
  };
}

const incident = parseIncident(JSON.parse(await readFile(new URL("public/data/bobcat/incident.json", ROOT), "utf8")));
const severityBytes = await readFile(new URL(`public/data/bobcat/${incident.burnSeverity.file}`, ROOT));
const severity = SeverityField.decode(
  incident.burnSeverity,
  severityBytes.buffer.slice(severityBytes.byteOffset, severityBytes.byteOffset + severityBytes.byteLength),
);
const fire = analyseIncident(incident, severity, (time) => String(time));

const golden = {
  binnenrotte: {
    viral: streetRun(BINNENROTTE),
    police: streetRun(without(BINNENROTTE, "bridge")),
  },
  bobcat: Object.fromEntries(fire.checks.map((check) => [check.claim.id, check.verdict])),
};

await writeFile(OUTPUT, `${JSON.stringify(golden, null, 2)}\n`);
console.log(`Wrote ${OUTPUT.pathname}`);
