import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { arrivalAt, NEVER, rasterizeArrival } from "../src/incident/arrival.ts";
import {
  parseIncident,
  passTimeUtc,
  type Bbox,
  type FireStep,
  type Polygon,
  type WeatherGrid,
} from "../src/incident/data.ts";
import { analyseIncident, PIXEL_M } from "../src/incident/findings.ts";
import {
  distanceToPolygons,
  LocalFrame,
  perimeterLength,
  polygonContains,
  simplifyLine,
} from "../src/incident/geometry.ts";
import { compassPoint, Heightfield } from "../src/incident/heightfield.ts";
import { localMidnights, stepAt, windAt } from "../src/incident/time.ts";
import { SeverityField } from "../src/incident/severity.ts";
import { planVegetation } from "../src/incident/vegetation.ts";

const BOX: Bbox = [0, 0, 0.01, 0.01];
const square = (w: number, s: number, e: number, n: number): Polygon => [
  [
    [w, s],
    [e, s],
    [e, n],
    [w, n],
    [w, s],
  ],
];

describe("FEDS pass times", () => {
  it("reads labels as local solar half-days and adds the overpass offset", () => {
    // At 120° W, solar time runs 8 h behind UTC; the day pass is ≈13:30 solar.
    expect(new Date(passTimeUtc("2020-09-06T12:00", -120)).toISOString()).toBe("2020-09-06T21:30:00.000Z");
    expect(new Date(passTimeUtc("2020-09-07T00:00", -120)).toISOString()).toBe("2020-09-07T09:30:00.000Z");
  });

  it("rejects labels it cannot read", () => {
    expect(() => passTimeUtc("yesterday", 0)).toThrow(/Unreadable/);
  });
});

describe("arrival grid", () => {
  it("records the first step that covers each cell", () => {
    const grid = rasterizeArrival(BOX, 10, 10, [[square(0, 0, 0.005, 0.005)], [square(0, 0, 0.01, 0.01)]]);
    expect(arrivalAt(grid, 0.1, 0.9)).toBe(0); // south-west quarter burned first
    expect(arrivalAt(grid, 0.9, 0.1)).toBe(1);
    expect(arrivalAt(grid, 1.2, 0.5)).toBe(NEVER);
  });

  it("leaves holes unburned", () => {
    const ring = square(0, 0, 0.01, 0.01)[0]!;
    const hole = square(0.004, 0.004, 0.006, 0.006)[0]!;
    const grid = rasterizeArrival(BOX, 20, 20, [[[ring, hole]]]);
    expect(arrivalAt(grid, 0.5, 0.5)).toBe(NEVER);
    expect(arrivalAt(grid, 0.1, 0.1)).toBe(0);
  });

  it("never un-burns a cell when a later perimeter shrinks", () => {
    const grid = rasterizeArrival(BOX, 10, 10, [[square(0, 0, 0.01, 0.01)], [square(0, 0, 0.002, 0.002)]]);
    expect(arrivalAt(grid, 0.9, 0.1)).toBe(0);
  });
});

describe("geometry", () => {
  const frame = new LocalFrame(BOX);

  it("measures ground distance in metres", () => {
    expect(frame.distance([0, 0], [0, 0.01])).toBeCloseTo(1113.2, 0);
  });

  it("keeps the shape of a line within tolerance", () => {
    const wiggly = Array.from({ length: 50 }, (_, i): [number, number] => [i * 0.0001, (i % 2) * 0.000001]);
    const simplified = simplifyLine(wiggly, 5);
    expect(simplified).toHaveLength(2);
    expect(simplified[0]).toEqual(wiggly[0]);
    expect(simplified[1]).toEqual(wiggly.at(-1));
  });

  it("finds containment and edge distance", () => {
    const polygon = square(0.004, 0.004, 0.006, 0.006);
    expect(polygonContains(polygon, [0.005, 0.005])).toBe(true);
    expect(distanceToPolygons(frame, [polygon], [0.005, 0.005])).toBe(0);
    expect(distanceToPolygons(frame, [polygon], [0.005, 0.008])).toBeCloseTo(222.6, 0);
    expect(perimeterLength(frame, [polygon])).toBeCloseTo(4 * 222.6, -1);
  });
});

describe("heightfield", () => {
  // A ramp rising 10 m per cell to the east.
  const width = 20;
  const metres = new Float32Array(width * width).map((_, i) => (i % width) * 10);
  const field = new Heightfield(BOX, width, width, metres);

  it("interpolates between cells", () => {
    expect(field.atUv(0.5 / width, 0.5)).toBeCloseTo(0, 5);
    expect(field.atUv(1 / width, 0.5)).toBeCloseTo(5, 5);
  });

  it("reports slope and the downhill direction", () => {
    const { slope, aspect } = field.slopeAt(0.5, 0.5);
    expect(slope).toBeCloseTo((Math.atan(10 / field.cellX) * 180) / Math.PI, 1);
    expect(compassPoint(aspect)).toBe("W");
  });
});

describe("time", () => {
  const steps = [0, 100, 300].map((pass): FireStep => ({
    label: "",
    pass,
    areaKm2: 0,
    meanFrpMw: 0,
    perimeter: [],
    fireline: [],
    detections: [],
  }));

  it("maps time to fractional steps, exact at each pass", () => {
    expect(stepAt(steps, 100)).toBe(1);
    expect(stepAt(steps, 200)).toBeCloseTo(1.5);
    expect(stepAt(steps, -50)).toBeCloseTo(-0.5);
    expect(stepAt(steps, 1000)).toBe(2);
  });

  it("interpolates wind in space and time", () => {
    const weather: WeatherGrid = {
      start: 0,
      hours: 2,
      lngs: [0, 1],
      lats: [1, 0],
      // Hour 0: calm; hour 1: 4 m/s east everywhere.
      u: [0, 0, 0, 0, 4, 4, 4, 4],
      v: [0, 0, 0, 0, 0, 0, 0, 0],
      temperatureC: [20, 21],
      humidityPct: [10, 12],
      gustMs: [5, 6],
    };
    expect(windAt(weather, 1_800_000, 0.5, 0.5).u).toBeCloseTo(2);
  });

  it("lists local midnights across a time-zone boundary", () => {
    const start = Date.parse("2020-09-06T00:00:00Z");
    const days = localMidnights(start, start + 3 * 86_400_000, "America/Los_Angeles");
    expect(days.map((d) => new Date(d).toISOString())).toEqual([
      "2020-09-06T07:00:00.000Z",
      "2020-09-07T07:00:00.000Z",
      "2020-09-08T07:00:00.000Z",
    ]);
  });
});

describe("the Bobcat Fire snapshot", () => {
  const incident = parseIncident(
    JSON.parse(readFileSync(new URL("../public/data/bobcat/incident.json", import.meta.url), "utf8")),
  );
  const burnSeverity = SeverityField.decode(
    incident.burnSeverity,
    new Uint8Array(readFileSync(new URL("../public/data/bobcat/burn-severity.bin", import.meta.url))).buffer,
  );
  const findings = analyseIncident(incident, burnSeverity, (t) => new Date(t).toISOString());
  const verdict = (id: string): string | undefined => findings.checks.find((c) => c.claim.id === id)?.verdict;

  it("has passes in order, a day apart in pairs", () => {
    const passes = incident.steps.map((step) => step.pass);
    expect(passes).toEqual([...passes].sort((a, b) => a - b));
    expect(passes[2]! - passes[0]!).toBe(86_400_000);
  });

  it("sees the reported start where and when the satellites first saw fire", () => {
    expect(verdict("reported-start")).toBe("consistent");
    expect(incident.steps[0]!.pass).toBeGreaterThan(incident.claims[0]!.time);
  });

  it("places the day-one acreage between the passes either side", () => {
    expect(verdict("day-one-size")).toBe("consistent");
  });

  it("flags the official final size as only a strained fit to the satellite outline", () => {
    // The gap is bigger than a full 375 m edge pixel can explain, but not by double.
    expect(verdict("final-size")).toBe("strained");
    const last = incident.steps.at(-1)!;
    const edgeKm2 = (perimeterLength(new LocalFrame(incident.bbox), last.perimeter) * PIXEL_M) / 1e6;
    const gap = last.areaKm2 - (incident.claims.find((c) => c.id === "final-size")?.areaKm2 ?? 0);
    expect(gap).toBeGreaterThan(edgeKm2);
    expect(gap).toBeLessThan(edgeKm2 * 2);
  });

  it("cannot separate 'within 500 feet' of Mount Wilson Observatory from 'on top of it'", () => {
    const observatory = findings.exposures.find((e) => e.place.name === "Mount Wilson Observatory");
    // The outline swallows the observatory, which survived: the edge is coarser than the gap.
    expect(observatory?.burnedStep).not.toBeNull();
    const check = findings.checks.find((c) => c.claim.id === "observatory-500ft");
    expect(check?.verdict).toBe("consistent");
    expect(check?.finding).toMatch(/under one 375 m pixel/);
  });
});

describe("the Bobcat Fire burn severity", () => {
  const incident = parseIncident(
    JSON.parse(readFileSync(new URL("../public/data/bobcat/incident.json", import.meta.url), "utf8")),
  );
  const burnSeverity = SeverityField.decode(
    incident.burnSeverity,
    new Uint8Array(readFileSync(new URL("../public/data/bobcat/burn-severity.bin", import.meta.url))).buffer,
  );
  const { severity } = analyseIncident(incident, burnSeverity, (t) => new Date(t).toISOString());

  it("shares the elevation grid", () => {
    expect(incident.burnSeverity.bbox).toEqual(incident.elevation.bbox);
    expect([burnSeverity.width, burnSeverity.height]).toEqual([incident.elevation.width, incident.elevation.height]);
  });

  it("finds most of the satellite outline burnt, and its edge mostly not", () => {
    const { outline } = severity;
    const burntKm2 = outline.insideKm2 - outline.unburnedKm2 - outline.noDataKm2;
    expect(burntKm2 / outline.insideKm2).toBeGreaterThan(0.6);
    // Unburned ground hugging the edge is the pixel overshoot: part of the
    // outline-vs-official gap, not more than all of it.
    expect(severity.gapKm2).not.toBeNull();
    expect(outline.edgeUnburnedKm2).toBeGreaterThan(severity.gapKm2! * 0.2);
    expect(outline.edgeUnburnedKm2).toBeLessThan(severity.gapKm2!);
    // Interior islands exist too; a ground perimeter encloses those as well.
    expect(outline.unburnedKm2 - outline.edgeUnburnedKm2).toBeGreaterThan(0);
  });

  it("finds burnt ground near Mount Wilson Observatory", () => {
    expect(severity.observatory).not.toBeNull();
    expect(severity.observatory!.nearestBurntM).not.toBeNull();
    expect(severity.observatory!.nearestBurntM!).toBeLessThan(1000);
  });
});

describe("vegetation", () => {
  const width = 60;
  const metres = new Float32Array(width * width).map((_, i) => 1200 + Math.floor(i / width) * 15);
  const field = new Heightfield([0, 0, 0.05, 0.05], width, width, metres);
  const arrival = rasterizeArrival(field.bbox, 60, 60, [[square(0, 0, 0.025, 0.05)]]);

  it("is deterministic for a seed", () => {
    const a = planVegetation(field, arrival, { spacing: 60, seed: 1 });
    const b = planVegetation(field, arrival, { spacing: 60, seed: 1 });
    expect(a.count).toBeGreaterThan(0);
    expect(Array.from(a.positions)).toEqual(Array.from(b.positions));
  });

  it("tags trees inside the burn with their arrival step", () => {
    const plan = planVegetation(field, arrival, { spacing: 60, seed: 3 });
    for (let i = 0; i < plan.count; i++) {
      const west = plan.positions[i * 3]! < 0;
      expect(plan.arrivals[i]).toBe(west ? 0 : NEVER);
    }
  });

  it("leaves bare ground bare", () => {
    expect(planVegetation(field, arrival, { spacing: 60, seed: 1, bare: () => true }).count).toBe(0);
  });
});
