import { CanvasTexture, Group, LinearMipmapLinearFilter, SRGBColorSpace } from "three";
import { LineMaterial } from "three/addons/lines/LineMaterial.js";
import { LineSegments2 } from "three/addons/lines/LineSegments2.js";
import { LineSegmentsGeometry } from "three/addons/lines/LineSegmentsGeometry.js";
import type { FireStep, Line, Position } from "../data.ts";
import { PIXEL_M } from "../findings.ts";
import type { LocalFrame } from "../geometry.ts";
import type { Heightfield } from "../heightfield.ts";
import type { Shading } from "./shading.ts";

/** Lines float this far above the ground so terrain never swallows them, metres. */
const LIFT_M = 30;
/** Fire lines are re-sampled this often so they follow ridges, metres. */
const DRAPE_STEP_M = 90;
const HOTSPOT_TEXTURE_WIDTH = 2048;

/**
 * The fire as each pass saw it: that pass's VIIRS detections, painted as true
 * 375 m ground squares into a texture the terrain drapes, and its active fire
 * line drawn as a glowing line lifted clear of the ground.
 */
export class FireLayer {
  readonly group = new Group();
  /** Draped by the terrain shader; holds only the shown pass's detections. */
  readonly hotspots: CanvasTexture;
  private readonly canvas = document.createElement("canvas");
  private readonly line: LineSegments2;
  private readonly lineGlow: LineSegments2;
  private shownStep = Number.NaN;
  private shownExaggeration = Number.NaN;
  private lineEnabled = true;
  private lineHasSegments = false;

  constructor(
    private readonly steps: readonly FireStep[],
    private readonly field: Heightfield,
    private readonly frame: LocalFrame,
    private readonly shading: Shading,
  ) {
    this.canvas.width = HOTSPOT_TEXTURE_WIDTH;
    this.canvas.height = Math.round(HOTSPOT_TEXTURE_WIDTH * (frame.heightM / frame.widthM));
    this.hotspots = new CanvasTexture(this.canvas);
    this.hotspots.flipY = false;
    this.hotspots.colorSpace = SRGBColorSpace;
    this.hotspots.minFilter = LinearMipmapLinearFilter;
    this.hotspots.anisotropy = 8;

    this.lineGlow = new LineSegments2(
      new LineSegmentsGeometry(),
      new LineMaterial({ color: 0xff7a1a, linewidth: 9, transparent: true, opacity: 0.35, depthWrite: false }),
    );
    this.line = new LineSegments2(
      new LineSegmentsGeometry(),
      new LineMaterial({ color: 0xffd27a, linewidth: 2.4, transparent: true, depthWrite: false }),
    );
    this.lineGlow.renderOrder = 2;
    this.line.renderOrder = 3;
    this.group.add(this.lineGlow, this.line);
  }

  setResolution(width: number, height: number): void {
    for (const line of [this.line, this.lineGlow]) line.material.resolution.set(width, height);
  }

  set fireLineVisible(visible: boolean) {
    this.lineEnabled = visible;
    this.syncLineVisibility();
  }

  private syncLineVisibility(): void {
    this.line.visible = this.lineEnabled && this.lineHasSegments;
    this.lineGlow.visible = this.line.visible;
  }

  /** Shows the detections and fire line of the latest pass at or before the playhead. */
  update(): void {
    const step = Math.floor(this.shading.playStep.value);
    const exaggeration = this.shading.exaggeration.value;
    if (step !== this.shownStep) this.paintDetections(step);
    if (step === this.shownStep && exaggeration === this.shownExaggeration) return;
    this.shownStep = step;
    this.shownExaggeration = exaggeration;
    const lines = this.steps[step]?.fireline ?? [];
    const positions = lines.flatMap((line) => this.drape(line));
    this.lineHasSegments = positions.length > 0;
    for (const segments of [this.line, this.lineGlow]) {
      segments.geometry.dispose();
      segments.geometry = new LineSegmentsGeometry();
      if (this.lineHasSegments) segments.geometry.setPositions(positions);
    }
    this.syncLineVisibility();
  }

  private paintDetections(step: number): void {
    const ctx = this.canvas.getContext("2d");
    if (!ctx) throw new Error("Canvas 2D is unavailable");
    const { width, height } = this.canvas;
    ctx.clearRect(0, 0, width, height);
    const side = (PIXEL_M / this.frame.widthM) * width;
    for (const position of this.steps[step]?.detections ?? []) {
      const [u, v] = this.frame.toUv(position);
      const x = u * width;
      const y = v * height;
      ctx.fillStyle = "rgb(240 90 30 / 20%)";
      ctx.fillRect(x - side / 2, y - side / 2, side, side);
      ctx.strokeStyle = "rgb(235 85 25 / 95%)";
      ctx.lineWidth = Math.max(1.2, side * 0.08);
      ctx.strokeRect(x - side / 2, y - side / 2, side, side);
      const core = ctx.createRadialGradient(x, y, 0, x, y, side * 0.26);
      core.addColorStop(0, "rgb(255 226 150 / 100%)");
      core.addColorStop(0.4, "rgb(255 120 40 / 85%)");
      core.addColorStop(1, "rgb(240 80 25 / 0%)");
      ctx.fillStyle = core;
      ctx.fillRect(x - side / 2, y - side / 2, side, side);
    }
    this.hotspots.needsUpdate = true;
  }

  /** Line as segment pairs, re-sampled along the ground and lifted clear of it. */
  private drape(line: Line): number[] {
    const out: number[] = [];
    const base = this.shading.base.value;
    const exaggeration = this.shading.exaggeration.value;
    const point = (position: Position): [number, number, number] => {
      const [east, north] = this.frame.toMetres(position);
      return [east, (this.field.at(position) - base) * exaggeration + LIFT_M, -north];
    };
    let previous: [number, number, number] | null = null;
    for (let i = 1; i < line.length; i++) {
      const a = line[i - 1]!;
      const b = line[i]!;
      const pieces = Math.max(1, Math.ceil(this.frame.distance(a, b) / DRAPE_STEP_M));
      for (let j = i === 1 ? 0 : 1; j <= pieces; j++) {
        const t = j / pieces;
        const current = point([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        if (previous) out.push(...previous, ...current);
        previous = current;
      }
    }
    return out;
  }
}
