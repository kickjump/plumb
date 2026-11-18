import {
  BufferAttribute,
  ConeGeometry,
  CylinderGeometry,
  Group,
  IcosahedronGeometry,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  Mesh,
  ShaderMaterial,
  Sphere,
  Vector3,
  type BufferGeometry,
} from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { TreeKind, type TreePlan } from "../vegetation.ts";
import { SHADING_GLSL, shadingUniforms, type Shading } from "./shading.ts";

/** Grid of chunks per side, so trees off screen are culled in blocks. */
const CHUNKS = 6;

interface Species {
  readonly kind: TreeKind;
  /** Tree height in metres at instance scale 1. */
  readonly height: number;
  readonly canopy: readonly [number, number, number];
  readonly geometry: () => BufferGeometry;
}

/** Tags each vertex with which part of the tree it belongs to: 0 trunk, 1 canopy. */
function part(geometry: BufferGeometry, value: 0 | 1): BufferGeometry {
  const flat = geometry.index ? geometry.toNonIndexed() : geometry;
  const count = flat.getAttribute("position").count;
  flat.setAttribute("aPart", new BufferAttribute(new Float32Array(count).fill(value), 1));
  flat.deleteAttribute("uv");
  flat.deleteAttribute("normal");
  return flat;
}

function merged(parts: BufferGeometry[]): BufferGeometry {
  const geometry = mergeGeometries(parts);
  if (!geometry) throw new Error("Tree geometry parts do not match");
  return geometry;
}

const SPECIES: readonly Species[] = [
  {
    kind: TreeKind.Conifer,
    height: 30,
    canopy: [0.24, 0.36, 0.22],
    geometry: () =>
      merged([
        part(new CylinderGeometry(0.035, 0.05, 0.3, 5).translate(0, 0.15, 0), 0),
        part(new ConeGeometry(0.3, 0.5, 7).translate(0, 0.45, 0), 1),
        part(new ConeGeometry(0.23, 0.4, 7).translate(0, 0.7, 0), 1),
        part(new ConeGeometry(0.15, 0.32, 7).translate(0, 0.9, 0), 1),
      ]),
  },
  {
    kind: TreeKind.Oak,
    height: 18,
    canopy: [0.36, 0.44, 0.24],
    geometry: () =>
      merged([
        part(new CylinderGeometry(0.05, 0.07, 0.4, 5).translate(0, 0.2, 0), 0),
        part(new IcosahedronGeometry(0.36, 0).scale(1, 0.78, 1).translate(0, 0.6, 0), 1),
        part(new IcosahedronGeometry(0.24, 0).scale(1, 0.8, 1).translate(0.22, 0.52, 0.1), 1),
      ]),
  },
  {
    kind: TreeKind.Shrub,
    height: 9,
    canopy: [0.5, 0.52, 0.32],
    geometry: () => merged([part(new IcosahedronGeometry(0.5, 0).scale(1, 0.62, 1).translate(0, 0.28, 0), 1)]),
  },
];

/**
 * Height of the tallest species at instance scale 1. The reenactment uses it to
 * decide when the meshes are too small to draw.
 */
export const TALLEST_TREE_M = Math.max(...SPECIES.map((species) => species.height));

const VERTEX = /* glsl */ `
attribute float aPart;
attribute vec3 aOffset;
attribute float aScale;
attribute float aRotation;
attribute float aArrival;
uniform float uExaggeration;
uniform float uBase;
uniform float uPlayStep;
uniform float uTime;
uniform float uHeight;
uniform float uSize;
uniform vec3 uCanopy;
varying vec3 vWorld;
varying vec3 vColour;
varying float vEmber;
varying float vDepth;

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

void main() {
  float age = uPlayStep - aArrival;
  float burnt = aArrival < 4000.0 ? step(0.0, age) : 0.0;
  float fresh = burnt * (1.0 - smoothstep(0.0, 1.2, age));
  vec3 p = position;
  if (aPart > 0.5) {
    p.xz *= mix(1.0, 0.4, burnt);
    p.y = mix(p.y, p.y * 0.86, burnt);
  }
  float c = cos(aRotation);
  float s = sin(aRotation);
  p.xz = mat2(c, -s, s, c) * p.xz;
  float size = aScale * uHeight * uSize;
  vec3 world = vec3(aOffset.x, (aOffset.y - uBase) * uExaggeration, -aOffset.z) + p * size;
  vWorld = world;

  float tint = hash(aOffset.xz) * 0.25 - 0.1;
  vec3 canopy = pow(uCanopy * (1.0 + tint), vec3(2.2));
  vec3 trunk = pow(vec3(0.36, 0.27, 0.2), vec3(2.2));
  vec3 charred = pow(vec3(0.12, 0.1, 0.09), vec3(2.2));
  vColour = mix(mix(trunk, canopy, aPart), charred, burnt);
  float flicker = 0.6 + 0.4 * sin(uTime * 7.0 + hash(aOffset.xz * 1.7) * 40.0);
  vEmber = fresh * flicker;

  vec4 view = viewMatrix * vec4(world, 1.0);
  vDepth = -view.z;
  gl_Position = projectionMatrix * view;
}
`;

const FRAGMENT = /* glsl */ `
${SHADING_GLSL}
varying vec3 vWorld;
varying vec3 vColour;
varying float vEmber;
varying float vDepth;

void main() {
  vec3 normal = normalize(cross(dFdx(vWorld), dFdy(vWorld)));
  vec3 colour = vColour * light(normal);
  colour += srgb(vec3(1.0, 0.45, 0.12)) * vEmber * 1.4;
  gl_FragColor = vec4(fog(colour, vDepth), 1.0);
  #include <colorspace_fragment>
}
`;

/** The stylised forest. `size` scales every tree, so groves still read when zoomed out. */
export class Forest {
  readonly group = new Group();
  readonly size = { value: 1 };

  constructor(plan: TreePlan, shading: Shading, widthM: number, heightM: number) {
    for (const species of SPECIES) {
      const base = species.geometry();
      const material = new ShaderMaterial({
        vertexShader: VERTEX,
        fragmentShader: FRAGMENT,
        uniforms: {
          ...shadingUniforms(shading),
          uHeight: { value: species.height },
          uSize: this.size,
          uCanopy: { value: new Vector3(...species.canopy) },
        },
      });

      const buckets = Array.from({ length: CHUNKS * CHUNKS }, (): number[] => []);
      for (let i = 0; i < plan.count; i++) {
        if (plan.kinds[i] !== species.kind) continue;
        const cx = Math.min(CHUNKS - 1, Math.floor((plan.positions[i * 3]! / widthM + 0.5) * CHUNKS));
        const cz = Math.min(CHUNKS - 1, Math.floor((0.5 - plan.positions[i * 3 + 2]! / heightM) * CHUNKS));
        buckets[Math.max(0, cz) * CHUNKS + Math.max(0, cx)]!.push(i);
      }
      for (const members of buckets) {
        if (members.length === 0) continue;
        this.group.add(this.chunk(base, material, plan, members, shading));
      }
    }
  }

  set visible(value: boolean) {
    this.group.visible = value;
  }

  private chunk(
    base: BufferGeometry,
    material: ShaderMaterial,
    plan: TreePlan,
    members: readonly number[],
    shading: Shading,
  ): Mesh {
    const geometry = new InstancedBufferGeometry();
    geometry.setAttribute("position", base.getAttribute("position"));
    geometry.setAttribute("aPart", base.getAttribute("aPart"));
    const offsets = new Float32Array(members.length * 3);
    const scales = new Float32Array(members.length);
    const rotations = new Float32Array(members.length);
    const arrivals = new Float32Array(members.length);
    let minX = Infinity;
    let maxX = -Infinity;
    let minZ = Infinity;
    let maxZ = -Infinity;
    let maxY = 0;
    members.forEach((i, j) => {
      offsets.set(plan.positions.subarray(i * 3, i * 3 + 3), j * 3);
      scales[j] = plan.scales[i]!;
      rotations[j] = plan.rotations[i]!;
      arrivals[j] = plan.arrivals[i]!;
      minX = Math.min(minX, plan.positions[i * 3]!);
      maxX = Math.max(maxX, plan.positions[i * 3]!);
      minZ = Math.min(minZ, -plan.positions[i * 3 + 2]!);
      maxZ = Math.max(maxZ, -plan.positions[i * 3 + 2]!);
      maxY = Math.max(maxY, plan.positions[i * 3 + 1]! - shading.base.value);
    });
    geometry.setAttribute("aOffset", new InstancedBufferAttribute(offsets, 3));
    geometry.setAttribute("aScale", new InstancedBufferAttribute(scales, 1));
    geometry.setAttribute("aRotation", new InstancedBufferAttribute(rotations, 1));
    geometry.setAttribute("aArrival", new InstancedBufferAttribute(arrivals, 1));
    geometry.instanceCount = members.length;
    // Generous in y: exaggeration can double the relief.
    const centre = new Vector3((minX + maxX) / 2, maxY, (minZ + maxZ) / 2);
    geometry.boundingSphere = new Sphere(centre, Math.hypot(maxX - minX, maxZ - minZ) / 2 + maxY * 1.2 + 200);
    return new Mesh(geometry, material);
  }
}
