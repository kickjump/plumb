import {
  BufferAttribute,
  BufferGeometry,
  Mesh,
  ShaderMaterial,
  Texture,
  Vector2,
  Vector4,
  type DataTexture,
} from "three";
import type { LocalFrame } from "../geometry.ts";
import type { Heightfield } from "../heightfield.ts";
import { SHADING_GLSL, shadingUniforms, type Shading } from "./shading.ts";

/** Arrival value meaning "never burned" inside the half-float texture. */
export const ARRIVAL_NEVER = 4096;

export interface TerrainLayers {
  readonly imagery: { value: number };
  readonly hotspots: { value: number };
  readonly burn: { value: number };
  /** Sentinel-2 dNBR classes: the final outcome, not tied to the playhead. */
  readonly severity: { value: number };
  readonly spread: { value: number };
  readonly roads: { value: number };
  readonly contours: { value: number };
  /** World xz of the probed point, radius in metres, and visibility. */
  readonly probe: { value: Vector4 };
}

export function createTerrainLayers(): TerrainLayers {
  return {
    imagery: { value: 0.2 },
    hotspots: { value: 1 },
    burn: { value: 0.92 },
    severity: { value: 0 },
    spread: { value: 1 },
    roads: { value: 0.85 },
    contours: { value: 0.35 },
    probe: { value: new Vector4(0, 0, 250, 0) },
  };
}

/**
 * A grid mesh over a heightfield, sampling every `stride` cells. Shading uses
 * the full-resolution gradient texture, so the mesh can stay light.
 */
function terrainGeometry(field: Heightfield, frame: LocalFrame, stride: number): BufferGeometry {
  const columns = Math.floor((field.width - 1) / stride) + 1;
  const rows = Math.floor((field.height - 1) / stride) + 1;
  const positions = new Float32Array(columns * rows * 3);
  const elevations = new Float32Array(columns * rows);
  const uvs = new Float32Array(columns * rows * 2);
  const [west, south, east, north] = field.bbox;
  for (let row = 0; row < rows; row++) {
    const y = Math.min(row * stride, field.height - 1);
    const v = (y + 0.5) / field.height;
    for (let col = 0; col < columns; col++) {
      const x = Math.min(col * stride, field.width - 1);
      const u = (x + 0.5) / field.width;
      const i = row * columns + col;
      const [eastM, northM] = frame.toMetres([west + u * (east - west), north - v * (north - south)]);
      positions[i * 3] = eastM;
      positions[i * 3 + 2] = -northM;
      elevations[i] = field.metres[y * field.width + x]!;
      uvs[i * 2] = u;
      uvs[i * 2 + 1] = v;
    }
  }
  const indices = new Uint32Array((columns - 1) * (rows - 1) * 6);
  let k = 0;
  for (let row = 0; row < rows - 1; row++) {
    for (let col = 0; col < columns - 1; col++) {
      const a = row * columns + col;
      const b = a + 1;
      const c = a + columns;
      const d = c + 1;
      indices.set([a, c, b, b, c, d], k);
      k += 6;
    }
  }
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(positions, 3));
  geometry.setAttribute("aElevation", new BufferAttribute(elevations, 1));
  geometry.setAttribute("uv", new BufferAttribute(uvs, 2));
  geometry.setIndex(new BufferAttribute(indices, 1));
  return geometry;
}

const VERTEX = /* glsl */ `
attribute float aElevation;
uniform float uExaggeration;
uniform float uBase;
varying vec2 vUv;
varying vec3 vWorld;
varying float vElevation;
varying float vDepth;

void main() {
  vUv = uv;
  vElevation = aElevation;
  vec4 world = modelMatrix * vec4(position.x, (aElevation - uBase) * uExaggeration, position.z, 1.0);
  vWorld = world.xyz;
  vec4 view = viewMatrix * world;
  vDepth = -view.z;
  gl_Position = projectionMatrix * view;
}
`;

const FRAGMENT = /* glsl */ `
${SHADING_GLSL}
uniform sampler2D uGradient;
uniform sampler2D uArrival;
uniform sampler2D uMap;
uniform sampler2D uImagery;
uniform sampler2D uHotspots;
uniform sampler2D uSeverity;
uniform float uHotspotOpacity;
uniform float uSeverityOpacity;
uniform vec2 uInnerSize;
uniform vec2 uArrivalTexel;
uniform float uShadeRelief;
uniform float uImageryOpacity;
uniform float uBurnOpacity;
uniform float uSpreadOpacity;
uniform float uRoadsOpacity;
uniform float uContourOpacity;
uniform vec4 uProbe;
varying vec2 vUv;
varying vec3 vWorld;
varying float vElevation;
varying float vDepth;

const float SCRUB_CELL = 16.0;

/**
 * Chaparral as speckle: one shrub disc per 16 m cell where the vegetation
 * rules allow, shaded towards the sun. Returns cover (0‥1) in x and the
 * shrub's light in y. Far away it fades to the average tone, so it never shimmers.
 */
vec2 scrub(vec2 world, float density) {
  vec2 p = world / SCRUB_CELL;
  vec2 base = floor(p);
  vec2 sun = normalize(uSunDirection.xz + vec2(1e-4));
  float cover = 0.0;
  float shade = 1.0;
  for (int j = -1; j <= 1; j++) {
    for (int i = -1; i <= 1; i++) {
      vec2 cell = base + vec2(float(i), float(j));
      if (hash12(cell) > density) continue;
      vec2 centre = cell + 0.2 + 0.6 * vec2(hash12(cell + 7.1), hash12(cell + 3.7));
      float radius = 0.36 + 0.24 * hash12(cell + 1.3);
      vec2 d = p - centre;
      float disc = 1.0 - smoothstep(radius * 0.72, radius, length(d));
      if (disc > cover) {
        cover = disc;
        shade = 0.78 + 0.42 * dot(d / radius, vec2(sun.x, sun.y));
      }
    }
  }
  return vec2(cover, shade);
}

float contour(float value, float spacing) {
  float f = value / spacing;
  float width = fwidth(f);
  return 1.0 - smoothstep(0.0, width * 1.1, abs(fract(f + 0.5) - 0.5));
}

void main() {
  // Position across the fire box, from the world position, for both meshes.
  vec2 inner = vec2(vWorld.x / uInnerSize.x + 0.5, vWorld.z / uInnerSize.y + 0.5);
#ifdef CONTEXT
  if (all(greaterThan(inner, vec2(0.01))) && all(lessThan(inner, vec2(0.99)))) discard;
#endif

  vec2 gradient = (texture2D(uGradient, vUv).rg - 0.5) * 4.0;
  vec3 normal = normalize(vec3(-gradient.x * uShadeRelief, 1.0, -gradient.y * uShadeRelief));
  vec3 flatNormal = normalize(vec3(-gradient.x, 1.0, -gradient.y));
  float slope = 1.0 - flatNormal.y;
  float northness = -flatNormal.z / max(length(flatNormal.xz), 1e-4) * smoothstep(0.01, 0.06, slope);

  // Stylised ground: dry tan on sunny low slopes, sage in shade, pale rock when steep.
  float grain = valueNoise(vWorld.xz / 420.0) * 0.6 + valueNoise(vWorld.xz / 95.0) * 0.4;
  vec3 dry = srgb(vec3(0.86, 0.78, 0.62));
  vec3 sage = srgb(vec3(0.66, 0.66, 0.50));
  vec3 high = srgb(vec3(0.62, 0.64, 0.52));
  vec3 rock = srgb(vec3(0.80, 0.75, 0.68));
  vec3 colour = mix(dry, sage, smoothstep(-0.1, 0.7, northness) * 0.8);
  colour = mix(colour, high, smoothstep(1500.0, 2300.0, vElevation) * 0.7);
  colour = mix(colour, rock, smoothstep(0.32, 0.5, slope));
  colour *= 0.9 + grain * 0.2;

  // Chaparral blankets the slopes between the valley floor and the pines.
  float scrubDensity = smoothstep(380.0, 650.0, vElevation) * (1.0 - smoothstep(2250.0, 2600.0, vElevation))
    * (0.42 + 0.4 * smoothstep(-0.6, 0.8, northness)) * (1.0 - smoothstep(0.42, 0.6, slope))
    * smoothstep(0.2, 0.62, valueNoise(vWorld.xz / 520.0) * 0.75 + grain * 0.35);
  float scrubDetail = 1.0 - smoothstep(0.3, 0.85, length(fwidth(vWorld.xz / SCRUB_CELL)));
  vec2 shrub = scrubDetail > 0.0 ? scrub(vWorld.xz, scrubDensity) : vec2(0.0, 1.0);
  vec3 shrubColour = srgb(vec3(0.33, 0.39, 0.22));
  vec3 near = mix(colour, shrubColour * shrub.y, shrub.x);
  vec3 far = mix(colour, shrubColour, scrubDensity * 0.26);
  colour = mix(far, near, scrubDetail);

#ifndef CONTEXT
  float edge = smoothstep(0.0, 0.06, min(min(inner.x, 1.0 - inner.x), min(inner.y, 1.0 - inner.y)));
  vec3 imagery = texture2D(uImagery, inner).rgb;
  float imageryLuma = dot(imagery, vec3(0.3, 0.55, 0.15));
  imagery = mix(vec3(imageryLuma), imagery, 0.75) * vec3(1.12, 1.04, 0.9) * 1.25;
  colour = mix(colour, imagery, uImageryOpacity * edge);
#endif

  vec3 lit = colour * light(normal);

  float contours = contour(vElevation, 100.0) * 0.5 + contour(vElevation, 500.0) * 0.5;
  lit = mix(lit, lit * 0.72, contours * uContourOpacity);

#ifndef CONTEXT
  vec3 map = texture2D(uMap, inner).rgb * edge;
  lit = mix(lit, srgb(vec3(0.36, 0.55, 0.66)) * light(vec3(0.0, 1.0, 0.0)), map.b * uRoadsOpacity);
  lit = mix(lit, srgb(vec3(0.97, 0.95, 0.9)) * light(normal) * 1.05, map.r * uRoadsOpacity);
  lit = mix(lit, srgb(vec3(0.5, 0.42, 0.34)) * light(normal), map.g * uRoadsOpacity * 0.7);

  // The fire: when each spot was first seen burnt, against the playhead.
  vec2 jitter = (vec2(valueNoise(vWorld.xz / 70.0), valueNoise(vWorld.xz / 70.0 + 19.0)) - 0.5) * uArrivalTexel * 2.0;
  float arrival = texture2D(uArrival, inner + jitter).r;
  float sharp = fwidth(arrival);
  bool known = arrival < ${ARRIVAL_NEVER - 1}.0 && sharp < 6.0;
  float age = uPlayStep - arrival;
  float burnt = known ? smoothstep(-0.03, 0.03, age) : 0.0;

  // Seen burnt: embers for the newest pass, then char, then ash.
  vec3 char = srgb(vec3(0.46, 0.25, 0.17));
  vec3 ash = srgb(vec3(0.64, 0.57, 0.52));
  vec3 scar = mix(char, ash, smoothstep(1.0, 12.0, age)) * light(normal) * 1.08;
  scar *= 0.85 + valueNoise(vWorld.xz / 60.0) * 0.3;
  // Burnt shrubs leave black stubs that weather into the ash.
  scar *= 1.0 - shrub.x * scrubDetail * 0.6 * (1.0 - smoothstep(2.0, 16.0, age));
  lit = mix(lit, scar, burnt * uBurnOpacity);

  // Burn severity from Sentinel-2 dNBR, premultiplied. It is the fire's final
  // outcome, so it ignores the playhead and sits above the scar.
  vec4 severity = texture2D(uSeverity, inner);
  vec3 severityColour = srgb(severity.rgb / max(severity.a, 1e-3)) * light(normal) * 1.1;
  lit = mix(lit, severityColour, severity.a * uSeverityOpacity);

  // Daily isochrones: two passes per day. Levels sit between steps (k + 0.5),
  // so lines fall only where one pass's ground meets the next.
  float daily = contour(arrival - 0.5, 2.0) * burnt * step(sharp, 3.0);
  lit = mix(lit, srgb(vec3(0.62, 0.22, 0.08)), daily * uSpreadOpacity * 0.75);

  // Ground that the *next* pass will show burnt. When, between passes, is unknown.
  float upcoming = known && age < 0.0 && arrival <= floor(uPlayStep) + 1.0 ? 1.0 : 0.0;
  float hatch = step(0.55, fract((vWorld.x - vWorld.z) / 110.0));
  lit = mix(lit, srgb(vec3(0.95, 0.45, 0.16)), upcoming * hatch * fract(uPlayStep) * 0.6 * uSpreadOpacity);

  // The newest ground glows hardest along its unburnt edge, where fire was still
  // moving at the pass; behind it, scattered pockets smoulder.
  float fresh = burnt * (1.0 - smoothstep(0.0, 1.0, age));
  vec2 reach = uArrivalTexel * 5.0;
  float front = 0.0;
  front = max(front, step(uPlayStep, texture2D(uArrival, inner + jitter + vec2(reach.x, 0.0)).r));
  front = max(front, step(uPlayStep, texture2D(uArrival, inner + jitter - vec2(reach.x, 0.0)).r));
  front = max(front, step(uPlayStep, texture2D(uArrival, inner + jitter + vec2(0.0, reach.y)).r));
  front = max(front, step(uPlayStep, texture2D(uArrival, inner + jitter - vec2(0.0, reach.y)).r));
  float flicker = valueNoise(vWorld.xz / 140.0 + vec2(uTime * 0.35, -uTime * 0.2));
  float pockets = smoothstep(0.62, 0.85, valueNoise(vWorld.xz / 90.0 + vec2(uTime * 0.05)));
  vec3 ember = mix(srgb(vec3(1.0, 0.55, 0.16)), srgb(vec3(0.92, 0.2, 0.06)), flicker);
  lit += ember * fresh * uSpreadOpacity * (front * (0.7 + 0.9 * flicker) + pockets * 0.35 + 0.06);

  // This pass's VIIRS detections, fading as the next pass nears.
  vec4 hot = texture2D(uHotspots, inner);
  float hotFade = (1.0 - smoothstep(0.55, 1.0, fract(max(uPlayStep, 0.0)))) * step(0.0, uPlayStep) * uHotspotOpacity;
  float pulse = 0.85 + 0.15 * sin(uTime * 3.0);
  lit = mix(lit, hot.rgb * pulse, hot.a * hotFade);

  // Ease into the surroundings' tone so the detailed box has no visible seam.
  lit = mix(mix(lit, uFogColour, 0.28), lit, edge);

  // Probe ring.
  float ring = abs(distance(vWorld.xz, uProbe.xy) - uProbe.z);
  lit = mix(lit, vec3(0.06, 0.05, 0.05), uProbe.w * (1.0 - smoothstep(0.0, fwidth(ring) * 1.5 + 6.0, ring)));
#else
  lit = mix(lit, uFogColour, 0.28);
#endif

  gl_FragColor = vec4(fog(lit, vDepth), 1.0);
  #include <colorspace_fragment>
}
`;

export interface TerrainTextures {
  readonly gradient: DataTexture;
  readonly arrival: DataTexture;
  readonly map: Texture;
  readonly imagery: Texture;
  readonly hotspots: Texture;
  readonly severity: Texture;
}

/** The fire box in detail, with burn, severity, roads and imagery. */
export function createTerrain(
  field: Heightfield,
  frame: LocalFrame,
  shading: Shading,
  layers: TerrainLayers,
  textures: TerrainTextures,
  shadeRelief: { value: number },
): Mesh<BufferGeometry, ShaderMaterial> {
  const material = new ShaderMaterial({
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
    uniforms: {
      ...shadingUniforms(shading),
      uGradient: { value: textures.gradient },
      uArrival: { value: textures.arrival },
      uMap: { value: textures.map },
      uImagery: { value: textures.imagery },
      uHotspots: { value: textures.hotspots },
      uSeverity: { value: textures.severity },
      uHotspotOpacity: layers.hotspots,
      uSeverityOpacity: layers.severity,
      uInnerSize: { value: new Vector2(frame.widthM, frame.heightM) },
      uArrivalTexel: { value: new Vector2(1 / textures.arrival.image.width, 1 / textures.arrival.image.height) },
      uShadeRelief: shadeRelief,
      uImageryOpacity: layers.imagery,
      uBurnOpacity: layers.burn,
      uSpreadOpacity: layers.spread,
      uRoadsOpacity: layers.roads,
      uContourOpacity: layers.contours,
      uProbe: layers.probe,
    },
  });
  const mesh = new Mesh(terrainGeometry(field, frame, 2), material);
  mesh.frustumCulled = false;
  return mesh;
}

/** The coarse surroundings: same palette, no fire, fading into haze. */
export function createContextTerrain(
  field: Heightfield,
  frame: LocalFrame,
  shading: Shading,
  layers: TerrainLayers,
  gradient: DataTexture,
  shadeRelief: { value: number },
): Mesh<BufferGeometry, ShaderMaterial> {
  const material = new ShaderMaterial({
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
    defines: { CONTEXT: 1 },
    uniforms: {
      ...shadingUniforms(shading),
      uGradient: { value: gradient },
      uInnerSize: { value: new Vector2(frame.widthM, frame.heightM) },
      uShadeRelief: shadeRelief,
      uContourOpacity: layers.contours,
    },
    polygonOffset: true,
    polygonOffsetFactor: 2,
    polygonOffsetUnits: 2,
  });
  const mesh = new Mesh(terrainGeometry(field, frame, 2), material);
  mesh.frustumCulled = false;
  mesh.renderOrder = -1;
  return mesh;
}
