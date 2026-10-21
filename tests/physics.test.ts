import { describe, expect, it } from "vitest";
import { crowdSpeedFactor, gaitFor, legPhysics, maxSpeed, tensionOf } from "../src/physics/movement.ts";
import { soundRange, speedOfSound } from "../src/physics/sound.ts";

describe("movement", () => {
  it("decays all-out running speed with distance", () => {
    expect(maxSpeed("foot", 50)).toBe(6.5);
    expect(maxSpeed("foot", 100)).toBe(6.5);
    expect(maxSpeed("foot", 400)).toBeCloseTo(5.5, 1);
    expect(maxSpeed("foot", 1500)).toBeCloseTo(4.7, 1);
    expect(maxSpeed("foot", 5000)).toBeLessThan(maxSpeed("foot", 1500));
  });

  it("grades tension by the share of the human limit a claim uses", () => {
    expect(tensionOf(0.3)).toBe("slack");
    expect(tensionOf(0.7)).toBe("taut");
    expect(tensionOf(0.9)).toBe("strained");
    expect(tensionOf(1)).toBe("strained");
    expect(tensionOf(1.01)).toBe("broken");
  });

  it("tests a leg against the clock", () => {
    const easy = legPhysics(683, 683, 200, "foot");
    expect(easy.requiredSpeed).toBeCloseTo(3.415, 2);
    expect(easy.tension).toBe("taut");

    const impossible = legPhysics(1447, 1447, 210, "foot");
    expect(impossible.tension).toBe("broken");
    expect(legPhysics(1447, 1447, 210, "transit").tension).toBe("slack");
  });

  it("treats a non-positive time budget as impossible", () => {
    const backwards = legPhysics(500, 500, -30, "transit");
    expect(backwards.ratio).toBe(Number.POSITIVE_INFINITY);
    expect(backwards.tension).toBe("broken");
  });

  it("describes gaits in plain words", () => {
    expect(gaitFor(1.3)).toBe("a walk");
    expect(gaitFor(3.4)).toBe("a jog");
    expect(gaitFor(9)).toBe("nothing human");
  });

  it("slows walkers per Weidmann's fundamental diagram", () => {
    expect(crowdSpeedFactor(0)).toBe(1);
    expect(crowdSpeedFactor(0.1)).toBeGreaterThan(0.99);
    // Weidmann reports ~0.6 m/s at 2 people/m² for a 1.34 m/s free walker.
    expect(1.34 * crowdSpeedFactor(2)).toBeCloseTo(0.61, 2);
    expect(crowdSpeedFactor(5.4)).toBe(0);
    for (let d = 0.2; d < 5.4; d += 0.2) expect(crowdSpeedFactor(d)).toBeLessThan(crowdSpeedFactor(d - 0.1));
  });
});

describe("sound", () => {
  it("speeds up with temperature", () => {
    expect(speedOfSound(0)).toBeCloseTo(331.3, 1);
    expect(speedOfSound(20)).toBeCloseTo(343.2, 0);
  });

  it("turns a flash-to-bang delay into a distance band", () => {
    const range = soundRange(3, 0.05, 20);
    expect(range.radius).toBeCloseTo(1029.6, 0);
    expect(range.uncertainty).toBeCloseTo(17.2, 1);
  });
});
