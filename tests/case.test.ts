import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { analyse, Router } from "../src/analysis.ts";
import { BINNENROTTE, type CaseFile } from "../src/case.ts";
import { factSheet } from "../src/facts.ts";
import type { RawStreetGraph } from "../src/graph.ts";
import { decodeCase, encodeCase } from "../src/share.ts";

const raw = JSON.parse(
  readFileSync(new URL("../public/data/rotterdam-centre.streets.json", import.meta.url), "utf8"),
) as RawStreetGraph;
const router = new Router(raw);

function without(file: CaseFile, id: string): CaseFile {
  return { ...file, sightings: file.sightings.map((s) => (s.id === id ? { ...s, included: false } : s)) };
}

describe("the Binnenrotte training case", () => {
  const full = analyse(BINNENROTTE, router);

  it("breaks both legs that touch the viral clip", () => {
    const tensions = full.legs.map((leg) => `${leg.from.id}>${leg.to.id}:${leg.physics.tension}`);
    expect(tensions).toEqual(["blast>beurs:taut", "beurs>bridge:broken", "bridge>centraal:broken"]);
  });

  it("holds once the viral clip is excluded, but only by metro", () => {
    const official = analyse(without(BINNENROTTE, "bridge"), router);
    expect(official.legs.every((leg) => leg.physics.tension !== "broken")).toBe(true);

    const onFoot = analyse(
      {
        ...without(BINNENROTTE, "bridge"),
        sightings: without(BINNENROTTE, "bridge").sightings.map((s) =>
          s.id === "centraal" ? { ...s, arrival: "foot" } : s,
        ),
      },
      router,
    );
    expect(onFoot.legs.at(-1)!.physics.tension).toBe("broken");
  });

  it("routes along streets, which is longer than the crow flies", () => {
    const leg = full.legs[0]!;
    expect(leg.physics.routeLength).toBeGreaterThan(600);
    expect(leg.physics.routeLength).toBeLessThan(800);
  });

  it("crosses the sound rings at the claimed blast site", () => {
    expect(full.sounds.every((s) => s.consistent)).toBe(true);
    expect(full.ringFix!.missDistance).toBeLessThan(25);
  });

  it("dates the viral clip's shadows to the afternoon, not 14:07", () => {
    const [shadow] = full.shadows;
    expect(shadow!.consistent).toBe(false);
    expect(shadow!.offset / 60_000).toBeGreaterThan(60);
    expect(shadow!.offset / 60_000).toBeLessThan(120);
  });

  it("barely notices a typical market crowd, but jams a packed one", () => {
    expect(full.crowd.speedFactor).toBeGreaterThan(0.99);
    const packed = analyse({ ...BINNENROTTE, crowd: { ...BINNENROTTE.crowd, people: 80_000 } }, router);
    expect(packed.crowd.speedFactor).toBeLessThan(0.5);
    expect(packed.legs[0]!.physics.ratio).toBeGreaterThan(full.legs[0]!.physics.ratio);
  });

  it("summarises computed facts for a model", () => {
    const sheet = factSheet(BINNENROTTE, full);
    expect(sheet).toContain("BROKEN");
    expect(sheet).toContain("Matching times that day");
  });
});

describe("share links", () => {
  it("round-trips an investigator's edits", () => {
    const edited: CaseFile = {
      ...without(BINNENROTTE, "bridge"),
      crowd: { ...BINNENROTTE.crowd, people: 12_500 },
      sounds: BINNENROTTE.sounds.map((s, i) => ({ ...s, included: i !== 0 })),
    };
    const restored = decodeCase(BINNENROTTE, encodeCase(edited));
    expect(restored.sightings.find((s) => s.id === "bridge")!.included).toBe(false);
    expect(restored.crowd.people).toBe(12_500);
    expect(restored.sounds.map((s) => s.included)).toEqual([false, true]);
    expect(restored.sightings.map((s) => s.time)).toEqual(edited.sightings.map((s) => s.time));
  });

  it("ignores missing or malformed links", () => {
    expect(decodeCase(BINNENROTTE, "")).toBe(BINNENROTTE);
    expect(decodeCase(BINNENROTTE, "#case=not-base64!")).toBe(BINNENROTTE);
    expect(
      decodeCase(
        BINNENROTTE,
        `#case=${btoa(JSON.stringify({ s: [["blast", 0, 0, 0, "rocket", 1]], x: [], people: 1 }))}`,
      ),
    ).toBe(BINNENROTTE);
  });
});
