import { Color, Vector3 } from "three";

/**
 * Lighting and fog shared by every custom material, so terrain, trees and
 * overlays agree on one sun. Values are linear RGB.
 */
export interface Shading {
  readonly sunDirection: { value: Vector3 };
  readonly sunColour: { value: Color };
  readonly skyColour: { value: Color };
  readonly groundColour: { value: Color };
  readonly fogColour: { value: Color };
  readonly fogDensity: { value: number };
  readonly time: { value: number };
  readonly playStep: { value: number };
  readonly exaggeration: { value: number };
  /** Elevation that sits at y = 0, metres. */
  readonly base: { value: number };
}

export function createShading(base: number): Shading {
  return {
    sunDirection: { value: new Vector3(-0.5, 0.7, -0.4).normalize() },
    sunColour: { value: new Color(1, 0.94, 0.84) },
    skyColour: { value: new Color("#c9d3dc") },
    groundColour: { value: new Color("#b9a68a") },
    fogColour: { value: new Color("#ece6dc") },
    fogDensity: { value: 0.0000095 },
    time: { value: 0 },
    playStep: { value: 0 },
    exaggeration: { value: 1.2 },
    base: { value: base },
  };
}

/** Uniform declarations and helpers prepended to every fragment shader. */
export const SHADING_GLSL = /* glsl */ `
uniform vec3 uSunDirection;
uniform vec3 uSunColour;
uniform vec3 uSkyColour;
uniform vec3 uGroundColour;
uniform vec3 uFogColour;
uniform float uFogDensity;
uniform float uTime;
uniform float uPlayStep;

vec3 srgb(vec3 c) { return pow(c, vec3(2.2)); }

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

float valueNoise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 s = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), s.x),
             mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), s.x), s.y);
}

vec3 light(vec3 normal) {
  float sun = max(dot(normal, uSunDirection), 0.0);
  vec3 ambient = mix(uGroundColour, uSkyColour, normal.y * 0.5 + 0.5);
  return ambient * 0.5 + uSunColour * sun * 0.95;
}

vec3 fog(vec3 colour, float depth) {
  float amount = 1.0 - exp(-uFogDensity * uFogDensity * depth * depth);
  return mix(colour, uFogColour, clamp(amount, 0.0, 1.0));
}
`;

export function shadingUniforms(shading: Shading): Record<string, { value: unknown }> {
  return {
    uSunDirection: shading.sunDirection,
    uSunColour: shading.sunColour,
    uSkyColour: shading.skyColour,
    uGroundColour: shading.groundColour,
    uFogColour: shading.fogColour,
    uFogDensity: shading.fogDensity,
    uTime: shading.time,
    uPlayStep: shading.playStep,
    uExaggeration: shading.exaggeration,
    uBase: shading.base,
  };
}
