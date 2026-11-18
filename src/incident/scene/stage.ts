import {
  ACESFilmicToneMapping,
  Color,
  MOUSE,
  PerspectiveCamera,
  Raycaster,
  Scene,
  SRGBColorSpace,
  TOUCH,
  Vector2,
  Vector3,
  WebGLRenderer,
  type Object3D,
} from "three";
import { MapControls } from "three/addons/controls/MapControls.js";
import type { Position } from "../data.ts";
import type { Heightfield } from "../heightfield.ts";
import type { Shading } from "./shading.ts";

export type ViewMode = "3d" | "2d";

export interface GroundPoint {
  readonly world: Vector3;
  readonly position: Position;
  readonly u: number;
  readonly v: number;
}

const FOV = 36;
const TILT_3D = 1.36;
const MODE_MS = 900;
const REDUCED_MOTION = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function ease(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
}

/** Renderer, camera and controls for one heightfield, plus ground picking. */
export class Stage {
  readonly scene = new Scene();
  readonly camera: PerspectiveCamera;
  readonly renderer: WebGLRenderer;
  readonly controls: MapControls;
  mode: ViewMode = "3d";
  /** The relief the 3D view returns to after 2D flattens it. */
  relief = 1.2;
  private readonly frameListeners: ((deltaS: number, now: number) => void)[] = [];
  private readonly resizeListeners: ((width: number, height: number) => void)[] = [];
  private readonly raycaster = new Raycaster();
  private last = performance.now();
  private transition: { from: number; to: number; tiltFrom: number; tiltTo: number; start: number } | null = null;
  private flight: {
    fromTarget: Vector3;
    toTarget: Vector3;
    fromOffset: Vector3;
    toOffset: Vector3;
    start: number;
    duration: number;
  } | null = null;

  constructor(
    readonly container: HTMLElement,
    readonly field: Heightfield,
    readonly shading: Shading,
    options: { readonly animate: boolean } = { animate: true },
  ) {
    this.renderer = new WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.outputColorSpace = SRGBColorSpace;
    this.renderer.toneMapping = ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.08;
    container.append(this.renderer.domElement);
    this.scene.background = new Color().copy(shading.fogColour.value);

    this.camera = new PerspectiveCamera(FOV, 1, 40, 500_000);
    this.controls = new MapControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = !REDUCED_MOTION;
    this.controls.dampingFactor = 0.09;
    this.controls.screenSpacePanning = false;
    this.controls.minDistance = 1200;
    this.controls.maxDistance = 110_000;
    this.controls.maxPolarAngle = TILT_3D;
    this.controls.zoomToCursor = true;
    this.controls.mouseButtons = { LEFT: MOUSE.PAN, MIDDLE: MOUSE.DOLLY, RIGHT: MOUSE.ROTATE };
    this.controls.touches = { ONE: TOUCH.PAN, TWO: TOUCH.DOLLY_ROTATE };
    this.controls.addEventListener("change", () => this.keepTargetOnGround());

    new ResizeObserver(() => this.resize()).observe(container);
    this.resize();
    // The renderer drives frames itself, at exact times, through `renderFrame`.
    if (options.animate) this.renderer.setAnimationLoop((now) => this.renderFrame(now));
  }

  add(...objects: Object3D[]): void {
    this.scene.add(...objects);
  }

  onFrame(listener: (deltaS: number, now: number) => void): void {
    this.frameListeners.push(listener);
  }

  onResize(listener: (width: number, height: number) => void): void {
    this.resizeListeners.push(listener);
    listener(this.container.clientWidth, this.container.clientHeight);
  }

  /** Screen pixels covered by one metre at one metre of depth. */
  get pixelsPerMetre(): number {
    return this.container.clientHeight / (2 * Math.tan(((this.camera.fov / 2) * Math.PI) / 180));
  }

  groundHeight(east: number, north: number): number {
    const { widthM, heightM } = this.field.frame;
    return (
      (this.field.atUv(east / widthM + 0.5, 0.5 - north / heightM) - this.shading.base.value) *
      this.shading.exaggeration.value
    );
  }

  /** World position of a place on the ground, lifted by `lift` metres. */
  worldOf(position: Position, lift = 0): Vector3 {
    const [east, north] = this.field.frame.toMetres(position);
    return new Vector3(east, this.groundHeight(east, north) + lift, -north);
  }

  /** The ground under a screen point, found by marching the ray over the heightfield. */
  pick(clientX: number, clientY: number): GroundPoint | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = new Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(ndc, this.camera);
    const { origin, direction } = this.raycaster.ray;
    const { widthM, heightM } = this.field.frame;
    const above = (t: number): number => {
      const p = origin.clone().addScaledVector(direction, t);
      return p.y - this.groundHeight(p.x, -p.z);
    };
    let t = 0;
    let previous = above(0);
    for (let i = 0; i < 600 && t < 400_000; i++) {
      const stepM = Math.max(25, previous * 0.6);
      const next = t + stepM;
      const height = above(next);
      if (height <= 0) {
        let low = t;
        let high = next;
        for (let j = 0; j < 14; j++) {
          const mid = (low + high) / 2;
          if (above(mid) > 0) low = mid;
          else high = mid;
        }
        const world = origin.clone().addScaledVector(direction, high);
        const u = world.x / widthM + 0.5;
        const v = world.z / heightM + 0.5;
        if (u < 0 || u > 1 || v < 0 || v > 1) return null;
        return { world, position: this.field.frame.toLngLat(world.x, -world.z), u, v };
      }
      t = next;
      previous = height;
    }
    return null;
  }

  /** True when terrain hides `point` from the camera. */
  occluded(point: Vector3): boolean {
    const from = this.camera.position;
    const samples = 28;
    for (let i = 2; i < samples; i++) {
      const t = i / samples;
      const x = from.x + (point.x - from.x) * t;
      const y = from.y + (point.y - from.y) * t;
      const z = from.z + (point.z - from.z) * t;
      if (this.groundHeight(x, -z) > y + 15) return true;
    }
    return false;
  }

  /** Places the camera at a bearing (degrees from north), tilt (0 = straight down) and distance. */
  look(target: Vector3, bearing: number, tilt: number, distance: number, durationMs = 0): void {
    const b = (bearing * Math.PI) / 180;
    const offset = new Vector3(
      -Math.sin(b) * Math.sin(tilt) * distance,
      Math.cos(tilt) * distance,
      Math.cos(b) * Math.sin(tilt) * distance,
    );
    if (durationMs <= 0 || REDUCED_MOTION) {
      this.flight = null;
      this.controls.target.copy(target);
      this.camera.position.copy(target).add(offset);
      this.controls.update();
      return;
    }
    this.flight = {
      fromTarget: this.controls.target.clone(),
      toTarget: target.clone(),
      fromOffset: this.camera.position.clone().sub(this.controls.target),
      toOffset: offset,
      start: performance.now(),
      duration: durationMs,
    };
  }

  /** Bearing of the view direction, degrees clockwise from north. */
  get bearing(): number {
    const offset = this.camera.position.clone().sub(this.controls.target);
    return ((Math.atan2(-offset.x, offset.z) * 180) / Math.PI + 360) % 360;
  }

  get distance(): number {
    return this.camera.position.distanceTo(this.controls.target);
  }

  setMode(mode: ViewMode): void {
    if (mode === this.mode) return;
    this.mode = mode;
    const tilt = this.controls.getPolarAngle();
    this.transition = {
      from: this.shading.exaggeration.value,
      to: mode === "2d" ? 0 : this.relief,
      tiltFrom: tilt,
      tiltTo: mode === "2d" ? 0.0001 : Math.min(Math.max(tilt, 0.9), TILT_3D),
      start: performance.now(),
    };
    this.controls.maxPolarAngle = mode === "2d" ? 0.0001 : TILT_3D;
    this.controls.minPolarAngle = 0;
  }

  setRelief(relief: number): void {
    this.relief = relief;
    if (this.mode === "3d" && !this.transition) this.shading.exaggeration.value = relief;
  }

  private keepTargetOnGround(): void {
    const target = this.controls.target;
    const { widthM, heightM } = this.field.frame;
    target.x = Math.min(Math.max(target.x, -widthM * 0.6), widthM * 0.6);
    target.z = Math.min(Math.max(target.z, -heightM * 0.6), heightM * 0.6);
    target.y = this.groundHeight(target.x, -target.z);
  }

  private resize(): void {
    const width = this.container.clientWidth;
    const height = this.container.clientHeight;
    if (width === 0 || height === 0) return;
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    for (const listener of this.resizeListeners) listener(width, height);
  }

  /** Advances transitions to `now` (ms), runs frame listeners and draws once. */
  renderFrame(now: number): void {
    const deltaS = Math.min((now - this.last) / 1000, 0.1);
    this.last = now;
    this.shading.time.value = now / 1000;

    if (this.transition) {
      const t = Math.min((now - this.transition.start) / (REDUCED_MOTION ? 1 : MODE_MS), 1);
      const k = ease(t);
      this.shading.exaggeration.value = this.transition.from + (this.transition.to - this.transition.from) * k;
      const offset = this.camera.position.clone().sub(this.controls.target);
      const distance = offset.length();
      const tilt = this.transition.tiltFrom + (this.transition.tiltTo - this.transition.tiltFrom) * k;
      const azimuth = Math.atan2(offset.x, offset.z);
      this.camera.position
        .copy(this.controls.target)
        .add(
          new Vector3(
            Math.sin(azimuth) * Math.sin(tilt) * distance,
            Math.cos(tilt) * distance,
            Math.cos(azimuth) * Math.sin(tilt) * distance,
          ),
        );
      if (t >= 1) this.transition = null;
    }

    if (this.flight) {
      const t = Math.min((now - this.flight.start) / this.flight.duration, 1);
      const k = ease(t);
      this.controls.target.lerpVectors(this.flight.fromTarget, this.flight.toTarget, k);
      const offset = new Vector3().lerpVectors(this.flight.fromOffset, this.flight.toOffset, k);
      this.camera.position.copy(this.controls.target).add(offset);
      if (t >= 1) this.flight = null;
    }

    this.controls.update(deltaS);
    for (const listener of this.frameListeners) listener(deltaS, now);
    this.renderer.render(this.scene, this.camera);
  }
}
