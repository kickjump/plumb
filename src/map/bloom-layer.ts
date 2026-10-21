import type { CustomLayerInterface, CustomRenderMethodInput, Map as MapLibreMap } from "maplibre-gl";
import type { LngLat } from "../geo.ts";
import type { StreetGraph } from "../graph.ts";

/** Reachability across the street graph: seconds to every node, and per-edge travel seconds. */
export interface BloomField {
  readonly origin: LngLat;
  /** Seconds to reach each node; infinite when unreached. */
  readonly arrival: Float64Array;
  /** Seconds to traverse each edge at the bloom's pace (crowd slow-downs included). */
  readonly edgeSeconds: Float64Array;
  /** Only parts of the network reached within this many seconds are drawn. */
  readonly budgetS: number;
}

const GROW_MS = 2600;

const VERTEX_SHADER = `#version 300 es
uniform mat4 u_matrix;
uniform vec2 u_viewport;
uniform float u_width;
in vec2 a_pos;
in vec2 a_other;
in vec2 a_sides;
in float a_time;
out float v_time;
out float v_across;
void main() {
  vec4 here = u_matrix * vec4(a_pos, 0.0, 1.0);
  vec4 there = u_matrix * vec4(a_other, 0.0, 1.0);
  vec2 half_viewport = u_viewport * 0.5;
  vec2 a = here.xy / here.w * half_viewport;
  vec2 b = there.xy / there.w * half_viewport;
  vec2 direction = b - a;
  direction = length(direction) > 0.0001 ? normalize(direction) : vec2(1.0, 0.0);
  vec2 offset = vec2(-direction.y, direction.x) * a_sides.x * u_width * 0.5;
  gl_Position = vec4((a + offset) / half_viewport * here.w, here.z, here.w);
  v_time = a_time;
  v_across = a_sides.y;
}`;

const FRAGMENT_SHADER = `#version 300 es
precision highp float;
uniform float u_now;
uniform float u_budget;
uniform float u_opacity;
in float v_time;
in float v_across;
out vec4 frag;
void main() {
  if (v_time > u_now) discard;
  float f = clamp(v_time / max(u_budget, 1.0), 0.0, 1.0);
  vec3 near = vec3(0.86, 1.0, 0.94);
  vec3 mid = vec3(0.25, 0.78, 0.71);
  vec3 far = vec3(0.36, 0.36, 0.86);
  vec3 colour = f < 0.5 ? mix(near, mid, f * 2.0) : mix(mid, far, (f - 0.5) * 2.0);
  float front = 1.0 - smoothstep(0.0, max(4.0, u_budget * 0.05), u_now - v_time);
  colour = mix(colour, vec3(1.0, 0.98, 0.92), front * 0.8);
  float edge = 1.0 - smoothstep(0.2, 1.0, abs(v_across));
  float alpha = edge * (0.5 + 0.5 * front) * u_opacity;
  frag = vec4(colour * alpha, alpha);
}`;

const FLOATS_PER_VERTEX = 7;

/**
 * Draws a reachability "bloom": the street network lighting up outward from a
 * point in arrival-time order, with a bright wavefront. Lines are extruded in
 * screen space so they stay crisp at any zoom; positions are stored relative to
 * the origin so float32 precision holds at street scale.
 */
export class BloomLayer implements CustomLayerInterface {
  readonly id = "bloom";
  readonly type = "custom";
  readonly renderingMode = "2d";

  /** Called each frame while growing with the bloom's current reach, in seconds. */
  onProgress: (seconds: number, budgetS: number) => void = () => {};

  private map: MapLibreMap | undefined;
  private gl: WebGL2RenderingContext | undefined;
  private program: WebGLProgram | undefined;
  private vao: WebGLVertexArrayObject | undefined;
  private vertexBuffer: WebGLBuffer | undefined;
  private indexBuffer: WebGLBuffer | undefined;
  private indexCount = 0;
  private origin: readonly [number, number] = [0, 0];
  private budgetS = 0;
  private startedAt = 0;
  private uniforms:
    Record<"matrix" | "viewport" | "width" | "now" | "budget" | "opacity", WebGLUniformLocation | null> | undefined;

  constructor(private readonly graph: StreetGraph) {}

  onAdd(map: MapLibreMap, gl: WebGL2RenderingContext): void {
    this.map = map;
    this.gl = gl;
    const program = link(gl, VERTEX_SHADER, FRAGMENT_SHADER);
    this.program = program;
    this.uniforms = {
      matrix: gl.getUniformLocation(program, "u_matrix"),
      viewport: gl.getUniformLocation(program, "u_viewport"),
      width: gl.getUniformLocation(program, "u_width"),
      now: gl.getUniformLocation(program, "u_now"),
      budget: gl.getUniformLocation(program, "u_budget"),
      opacity: gl.getUniformLocation(program, "u_opacity"),
    };
    this.vertexBuffer = gl.createBuffer();
    this.indexBuffer = gl.createBuffer();
    const vao = gl.createVertexArray();
    this.vao = vao;
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.vertexBuffer);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.indexBuffer);
    const stride = FLOATS_PER_VERTEX * 4;
    const attributes: [string, number, number][] = [
      ["a_pos", 2, 0],
      ["a_other", 2, 2],
      ["a_sides", 2, 4],
      ["a_time", 1, 6],
    ];
    for (const [name, size, offset] of attributes) {
      const location = gl.getAttribLocation(program, name);
      gl.enableVertexAttribArray(location);
      gl.vertexAttribPointer(location, size, gl.FLOAT, false, stride, offset * 4);
    }
    gl.bindVertexArray(null);
  }

  onRemove(_map: MapLibreMap, gl: WebGL2RenderingContext): void {
    if (this.program) gl.deleteProgram(this.program);
    if (this.vertexBuffer) gl.deleteBuffer(this.vertexBuffer);
    if (this.indexBuffer) gl.deleteBuffer(this.indexBuffer);
    if (this.vao) gl.deleteVertexArray(this.vao);
  }

  /** Upload a new field; `grow` replays the growth animation from zero, otherwise it appears fully grown. */
  show(field: BloomField, grow: boolean): void {
    const { gl } = this;
    if (!gl || !this.vertexBuffer || !this.indexBuffer) return;
    const { vertices, indices, origin } = buildGeometry(this.graph, field);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.vertexBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.indexBuffer);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
    this.indexCount = indices.length;
    this.origin = origin;
    this.budgetS = field.budgetS;
    this.startedAt = grow ? performance.now() : Number.NEGATIVE_INFINITY;
    this.map?.triggerRepaint();
  }

  clear(): void {
    this.indexCount = 0;
    this.map?.triggerRepaint();
  }

  render(gl: WebGL2RenderingContext | WebGLRenderingContext, options: CustomRenderMethodInput): void {
    if (this.indexCount === 0 || !this.program || !this.uniforms || !this.vao) return;
    const gl2 = gl as WebGL2RenderingContext;
    const progress = Math.min(1, (performance.now() - this.startedAt) / GROW_MS);
    const now = this.budgetS * easeOutCubic(progress);
    const matrix = translated(options.defaultProjectionData.mainMatrix, this.origin);
    const ratio = window.devicePixelRatio || 1;

    gl2.useProgram(this.program);
    gl2.bindVertexArray(this.vao);
    gl2.disable(gl2.DEPTH_TEST);
    gl2.disable(gl2.STENCIL_TEST);
    gl2.disable(gl2.CULL_FACE);
    gl2.enable(gl2.BLEND);
    gl2.blendFunc(gl2.ONE, gl2.ONE);
    gl2.uniformMatrix4fv(this.uniforms.matrix, false, matrix);
    gl2.uniform2f(this.uniforms.viewport, gl2.drawingBufferWidth, gl2.drawingBufferHeight);
    gl2.uniform1f(this.uniforms.now, now);
    gl2.uniform1f(this.uniforms.budget, this.budgetS);

    for (const [width, opacity] of [
      [9, 0.16],
      [2.4, 0.95],
    ] as const) {
      gl2.uniform1f(this.uniforms.width, width * ratio);
      gl2.uniform1f(this.uniforms.opacity, opacity);
      gl2.drawElements(gl2.TRIANGLES, this.indexCount, gl2.UNSIGNED_INT, 0);
    }
    gl2.bindVertexArray(null);

    this.onProgress(now, this.budgetS);
    if (progress < 1) this.map?.triggerRepaint();
  }
}

function easeOutCubic(t: number): number {
  return 1 - (1 - t) ** 3;
}

function mercator([lng, lat]: LngLat): [number, number] {
  const x = (lng + 180) / 360;
  const y = (180 - (180 / Math.PI) * Math.log(Math.tan(Math.PI / 4 + (lat * Math.PI) / 360))) / 360;
  return [x, y];
}

/** `matrix × translate(origin)` in float64, then narrowed for upload. Column-major. */
function translated(matrix: ArrayLike<number>, [ox, oy]: readonly [number, number]): Float32Array {
  const out = Float32Array.from(matrix);
  for (let row = 0; row < 4; row++) out[12 + row] = matrix[row]! * ox + matrix[4 + row]! * oy + matrix[12 + row]!;
  return out;
}

/**
 * One quad per drawn segment. An edge reached from both ends is split where the
 * two wavefronts meet, so arrival time rises then falls along it like the real
 * shortest-path field instead of being linearly smeared.
 */
function buildGeometry(
  graph: StreetGraph,
  field: BloomField,
): { vertices: Float32Array; indices: Uint32Array; origin: [number, number] } {
  const origin = mercator(field.origin);
  const positions = new Float64Array(graph.nodeCount * 2);
  for (let n = 0; n < graph.nodeCount; n++) {
    const [x, y] = mercator([graph.lng[n]!, graph.lat[n]!]);
    positions[2 * n] = x - origin[0];
    positions[2 * n + 1] = y - origin[1];
  }

  const vertices: number[] = [];
  const indices: number[] = [];
  const segment = (ax: number, ay: number, ta: number, bx: number, by: number, tb: number): void => {
    const base = vertices.length / FLOATS_PER_VERTEX;
    // Geometry side flips at the far end because the shader's direction is measured towards the other end.
    vertices.push(ax, ay, bx, by, 1, 1, ta);
    vertices.push(ax, ay, bx, by, -1, -1, ta);
    vertices.push(bx, by, ax, ay, -1, 1, tb);
    vertices.push(bx, by, ax, ay, 1, -1, tb);
    indices.push(base, base + 1, base + 2, base + 1, base + 3, base + 2);
  };

  for (let e = 0; e < graph.edgeCount; e++) {
    const a = graph.edgeA[e]!;
    const b = graph.edgeB[e]!;
    const span = field.edgeSeconds[e]!;
    const ta = Math.min(field.arrival[a]!, field.arrival[b]! + span);
    const tb = Math.min(field.arrival[b]!, field.arrival[a]! + span);
    if (!Number.isFinite(ta) || !Number.isFinite(tb) || Math.min(ta, tb) > field.budgetS) continue;
    const ax = positions[2 * a]!;
    const ay = positions[2 * a + 1]!;
    const bx = positions[2 * b]!;
    const by = positions[2 * b + 1]!;
    if (Math.abs(ta - tb) >= span - 1e-6) {
      segment(ax, ay, ta, bx, by, tb);
      continue;
    }
    // Both ends were reached independently; the fronts meet part-way along.
    const along = (tb - ta + span) / (2 * span);
    const mx = ax + (bx - ax) * along;
    const my = ay + (by - ay) * along;
    const tm = ta + along * span;
    segment(ax, ay, ta, mx, my, tm);
    segment(mx, my, tm, bx, by, tb);
  }

  return { vertices: new Float32Array(vertices), indices: new Uint32Array(indices), origin };
}

function link(gl: WebGL2RenderingContext, vertexSource: string, fragmentSource: string): WebGLProgram {
  const compile = (type: number, source: string): WebGLShader => {
    const shader = gl.createShader(type);
    if (!shader) throw new Error("Could not create shader");
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      throw new Error(`Bloom shader failed to compile: ${gl.getShaderInfoLog(shader) ?? "unknown error"}`);
    }
    return shader;
  };
  const program = gl.createProgram();
  gl.attachShader(program, compile(gl.VERTEX_SHADER, vertexSource));
  gl.attachShader(program, compile(gl.FRAGMENT_SHADER, fragmentSource));
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    throw new Error(`Bloom program failed to link: ${gl.getProgramInfoLog(program) ?? "unknown error"}`);
  }
  return program;
}
