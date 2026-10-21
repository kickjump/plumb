import { describe, expect, it } from "vitest";
import type { Actor, SceneSpec } from "../src/contract.ts";
import { actorAt, cameraAt, frameCount, phaseAt, sceneTime, stretches, stretchGrades } from "../src/render/timeline.ts";

const actor: Actor = {
  id: "suspect",
  label: "Suspect (role)",
  grade: "breaks",
  keyframes: [
    { at: 0, position: [0, 0] },
    { at: 100, position: [0.001, 0], grade: "holds" },
    { at: 200, position: [0.001, 0.001], grade: "breaks" },
  ],
  // Two legs, each a routed path from keyframe to keyframe.
  path: [
    [0, 0],
    [0.0005, 0],
    [0.001, 0],
    [0.001, 0],
    [0.001, 0.001],
  ],
};

const spec: SceneSpec = {
  contract: "0.1.0",
  caseId: "c",
  accountId: "a",
  title: "t",
  watermark: "Reenactment from a simulation, not footage",
  stage: { type: "streets", streets: "/streets.json" },
  window: { start: 0, end: 1000 },
  timeZone: "UTC",
  durationS: 16,
  fps: 30,
  size: [1920, 1080],
  actors: [actor],
  markers: [],
  camera: [
    { atS: 0, target: [0, 0], distanceM: 1000, bearingDeg: 350, tiltDeg: 40 },
    { atS: 10, target: [1, 1], distanceM: 4000, bearingDeg: 10, tiltDeg: 60 },
  ],
  captions: [],
  verdict: { fromS: 10, grade: "breaks", headline: "h", reasons: [], assumptions: [] },
};

describe("reenactment timing", () => {
  it("plays the event until the verdict card, then holds", () => {
    expect(frameCount(spec)).toBe(480);
    expect(sceneTime(spec, 0)).toBe(0);
    expect(sceneTime(spec, 5)).toBe(500);
    expect(sceneTime(spec, 12)).toBe(1000);
    expect(phaseAt(spec, 1)).toBe("title");
    expect(phaseAt(spec, 5)).toBe("story");
    expect(phaseAt(spec, 10)).toBe("verdict");
  });

  it("eases the camera and turns the short way round", () => {
    const middle = cameraAt(spec.camera, 5)!;
    expect(middle.target[0]).toBeCloseTo(0.5);
    expect(middle.distanceM).toBeCloseTo(2000); // geometric, so zooms feel even
    expect(middle.bearingDeg % 360).toBeCloseTo(0);
    expect(cameraAt(spec.camera, 99)).toEqual(spec.camera[1]);
    expect(cameraAt([], 1)).toBeNull();
  });

  it("moves actors along their routed path, one stretch per leg", () => {
    const list = stretches(actor);
    expect(list).toHaveLength(2);
    expect(list[0]!.points).toHaveLength(3);
    const halfway = actorAt(list, 50);
    expect(halfway.position![0]).toBeCloseTo(0.0005, 9);
    expect(halfway.covered).toHaveLength(1);
    expect(actorAt(list, 200).covered).toHaveLength(2);
    expect(actorAt(list, -1).position).toBeNull();
  });

  it("colours each leg by its own grade", () => {
    expect(stretchGrades(actor)).toEqual(["holds", "breaks"]);
  });
});

describe("the on-screen clock", () => {
  it("names zones by their local abbreviation", async () => {
    const { zoneLabel } = await import("../src/render/overlay.ts");
    expect(zoneLabel("Europe/Amsterdam", Date.UTC(2026, 2, 14, 13))).toBe("CET");
    expect(zoneLabel("America/Los_Angeles", Date.UTC(2020, 8, 6, 19))).toBe("PDT");
  });
});
