import { BufferAttribute, BufferGeometry, LineBasicMaterial, LineSegments } from "three";
import type { WeatherGrid } from "../data.ts";
import type { Heightfield } from "../heightfield.ts";
import { random } from "../vegetation.ts";
import { windAt } from "../time.ts";
import type { Shading } from "./shading.ts";

const PARTICLES = 1400;
const TRAIL = 9;
/** On-screen metres travelled per second for each m/s of real wind. */
const DRIFT = 180;
/** Height of the streaks above the ground, metres. */
const LIFT_M = 220;
const LIFETIME_S = 7;

/**
 * Wind streaks advected through the reanalysis wind field at the playhead.
 * Speed is exaggerated for legibility; direction and relative strength are real.
 */
export class WindLayer {
  readonly lines: LineSegments<BufferGeometry, LineBasicMaterial>;
  private readonly next = random(7);
  /** Trail history per particle: [east, north] × TRAIL, newest first. */
  private readonly trails = new Float32Array(PARTICLES * TRAIL * 2);
  private readonly ages = new Float32Array(PARTICLES);
  private readonly positions: Float32Array;
  private readonly colours: Float32Array;

  constructor(
    private readonly weather: WeatherGrid,
    private readonly field: Heightfield,
    private readonly shading: Shading,
  ) {
    const vertices = PARTICLES * (TRAIL - 1) * 2;
    this.positions = new Float32Array(vertices * 3);
    this.colours = new Float32Array(vertices * 4);
    const geometry = new BufferGeometry();
    geometry.setAttribute("position", new BufferAttribute(this.positions, 3));
    geometry.setAttribute("color", new BufferAttribute(this.colours, 4));
    this.lines = new LineSegments(
      geometry,
      new LineBasicMaterial({ vertexColors: true, transparent: true, depthWrite: false, opacity: 0.6 }),
    );
    this.lines.frustumCulled = false;
    this.lines.renderOrder = 5;
    for (let p = 0; p < PARTICLES; p++) this.respawn(p, this.next() * LIFETIME_S);
  }

  set opacity(value: number) {
    this.lines.material.opacity = value;
    this.lines.visible = value > 0;
  }

  private respawn(p: number, age = 0): void {
    const east = (this.next() - 0.5) * this.field.frame.widthM;
    const north = (this.next() - 0.5) * this.field.frame.heightM;
    for (let t = 0; t < TRAIL; t++) {
      this.trails[(p * TRAIL + t) * 2] = east;
      this.trails[(p * TRAIL + t) * 2 + 1] = north;
    }
    this.ages[p] = age;
  }

  update(deltaS: number, time: number): void {
    if (!this.lines.visible) return;
    const { widthM, heightM } = this.field.frame;
    const base = this.shading.base.value;
    const exaggeration = this.shading.exaggeration.value;
    const step = Math.min(deltaS, 0.05);
    let vertex = 0;
    for (let p = 0; p < PARTICLES; p++) {
      const head = p * TRAIL * 2;
      this.ages[p] = this.ages[p]! + step;
      const east = this.trails[head]!;
      const north = this.trails[head + 1]!;
      const u = east / widthM + 0.5;
      const v = 0.5 - north / heightM;
      if (this.ages[p]! > LIFETIME_S || u < 0 || u > 1 || v < 0 || v > 1) {
        this.respawn(p);
      } else {
        const wind = windAt(this.weather, time, u, v);
        this.trails.copyWithin(head + 2, head, head + (TRAIL - 1) * 2);
        this.trails[head] = east + wind.u * DRIFT * step;
        this.trails[head + 1] = north + wind.v * DRIFT * step;
      }
      const life = this.ages[p]! / LIFETIME_S;
      const fade = Math.min(1, life * 5) * Math.min(1, (1 - life) * 4);
      // Each trail segment is two vertices: point k and point k + 1.
      for (let s = 0; s < (TRAIL - 1) * 2; s++) {
        const k = (s >> 1) + (s & 1);
        const e = this.trails[head + k * 2]!;
        const n = this.trails[head + k * 2 + 1]!;
        const ground = this.field.atUv(e / widthM + 0.5, 0.5 - n / heightM);
        this.positions[vertex * 3] = e;
        this.positions[vertex * 3 + 1] = (ground - base) * exaggeration + LIFT_M;
        this.positions[vertex * 3 + 2] = -n;
        // Slate rather than white: it reads on light, sunlit ground.
        this.colours[vertex * 4] = 0.2;
        this.colours[vertex * 4 + 1] = 0.29;
        this.colours[vertex * 4 + 2] = 0.36;
        this.colours[vertex * 4 + 3] = fade * (1 - k / TRAIL);
        vertex++;
      }
    }
    this.lines.geometry.attributes.position!.needsUpdate = true;
    this.lines.geometry.attributes.color!.needsUpdate = true;
  }
}
