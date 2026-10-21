import type { Map as MapLibreMap } from "maplibre-gl";
import type { LegAnalysis } from "../analysis.ts";
import { duration, metres, speed } from "../format.ts";
import type { LngLat } from "../geo.ts";
import { gaitFor, MODE_LABEL } from "../physics/movement.ts";
import { TENSION_COLOUR } from "../map/overlays.ts";

/** Height of a pin's bob above its ground point, px. Threads hang between bobs. */
export const PIN_LIFT = 44;

const STRAND_GRAVITY = 26;
const STRAND_DAMPING = 1.4;
const SAG_STIFFNESS = 140;
const SAG_DAMPING = 10;
const HIT_RADIUS = 10;
/** Approximate footprint of a pin's HTML label relative to its bob (see `.pin__label`). */
const PIN_LABEL = { dx: 13, dy: -6, w: 104, h: 34 };
const LABEL_NUDGE = 22;
/** Keeps a snapped strand off the unstable straight-up equilibrium so it always falls. */
const MAX_START_SWING = Math.PI - 0.35;

interface ThreadState {
  /** Displayed sag as a fraction of chord length; springs towards the physics. */
  sag: number;
  sagVelocity: number;
  broken: boolean;
  /** Pendulum angles from straight down for the two halves of a snapped thread. */
  swing: [number, number];
  swingVelocity: [number, number];
}

interface Rect {
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

interface Hit {
  readonly toId: string;
  readonly points: readonly { x: number; y: number }[];
  readonly label: Rect;
}

/** Target sag for a tension ratio: slack threads droop, taut ones straighten. */
function sagFor(ratio: number): number {
  return Math.max(0, Math.min(1, 1 - ratio)) ** 1.5 * 0.32;
}

/**
 * The signature view: every claimed movement is a thread between two pins that
 * obeys the physics. Spare time makes it hang slack; a demanding pace pulls it
 * straight; at the human limit it hums; past it, it snaps and the halves swing.
 */
export class Threads {
  private readonly canvas = document.createElement("canvas");
  private readonly context: CanvasRenderingContext2D;
  private legs: readonly LegAnalysis[] = [];
  private selectedId: string | undefined;
  private hoveredId: string | undefined;
  private readonly states = new Map<string, ThreadState>();
  private hits: Hit[] = [];
  private ghost: { position: LngLat; trail: readonly LngLat[] } | undefined;
  private lastFrame = performance.now();
  private dirty = true;

  constructor(private readonly map: MapLibreMap) {
    const context = this.canvas.getContext("2d");
    if (!context) throw new Error("2D canvas unavailable");
    this.context = context;
    this.canvas.className = "threads";
    this.canvas.setAttribute("aria-hidden", "true");
    const container = map.getCanvasContainer();
    container.insertBefore(this.canvas, map.getCanvas().nextSibling);

    map.on("move", () => (this.dirty = true));
    map.on("resize", () => this.resize());
    container.addEventListener("pointermove", (event) => this.hover(event));
    this.resize();
    requestAnimationFrame((t) => this.frame(t));
  }

  setLegs(legs: readonly LegAnalysis[], selectedId: string | undefined): void {
    const live = new Set<string>();
    for (const leg of legs) {
      const key = leg.to.id;
      live.add(key);
      const broken = leg.physics.tension === "broken";
      const existing = this.states.get(key);
      if (!existing) {
        this.states.set(key, {
          sag: broken ? 0 : sagFor(leg.physics.ratio),
          sagVelocity: 0,
          broken,
          swing: [0, 0],
          swingVelocity: [0, 0],
        });
        if (broken) this.snap(leg, this.states.get(key)!);
      } else if (broken && !existing.broken) {
        this.snap(leg, existing);
      } else if (!broken && existing.broken) {
        // Re-tie: start taut and let the spring settle into the new slack.
        existing.broken = false;
        existing.sag = 0;
        existing.sagVelocity = -0.6;
      }
    }
    for (const key of this.states.keys()) if (!live.has(key)) this.states.delete(key);
    this.legs = legs;
    this.selectedId = selectedId;
    this.dirty = true;
  }

  setGhost(position: LngLat | undefined, trail: readonly LngLat[]): void {
    this.ghost = position ? { position, trail } : undefined;
    this.dirty = true;
  }

  private snap(leg: LegAnalysis, state: ThreadState): void {
    const a = this.anchor(leg.from.position);
    const b = this.anchor(leg.to.position);
    state.broken = true;
    // Each half starts pointing along the old thread, then falls. When the pins
    // overlap on screen (e.g. zoomed out) there is no direction, so splay them.
    const overlapping = Math.hypot(b.x - a.x, b.y - a.y) < 8;
    const start = (dx: number, dy: number, fallback: number): number => {
      const angle = overlapping ? fallback : Math.atan2(dx, dy);
      return Math.max(-MAX_START_SWING, Math.min(MAX_START_SWING, angle));
    };
    state.swing = [start(b.x - a.x, b.y - a.y, 1.2), start(a.x - b.x, a.y - b.y, -1.2)];
    state.swingVelocity = [0, 0];
  }

  private resize(): void {
    const ratio = window.devicePixelRatio || 1;
    const { clientWidth, clientHeight } = this.map.getContainer();
    this.canvas.width = Math.round(clientWidth * ratio);
    this.canvas.height = Math.round(clientHeight * ratio);
    this.canvas.style.width = `${clientWidth}px`;
    this.canvas.style.height = `${clientHeight}px`;
    this.dirty = true;
  }

  private anchor(position: LngLat): { x: number; y: number } {
    const p = this.map.project([position[0], position[1]]);
    return { x: p.x, y: p.y - PIN_LIFT };
  }

  private frame(now: number): void {
    const dt = Math.min(0.05, (now - this.lastFrame) / 1000);
    this.lastFrame = now;
    const animating = this.step(dt);
    if (animating || this.dirty) {
      this.draw(now / 1000);
      this.dirty = false;
    }
    requestAnimationFrame((t) => this.frame(t));
  }

  /** Advance springs and pendulums. Returns whether anything is still moving. */
  private step(dt: number): boolean {
    let moving = false;
    for (const leg of this.legs) {
      const state = this.states.get(leg.to.id);
      if (!state) continue;
      if (leg.physics.tension === "strained") moving = true;
      if (state.broken) {
        for (const i of [0, 1] as const) {
          const acceleration = -STRAND_GRAVITY * Math.sin(state.swing[i]) - STRAND_DAMPING * state.swingVelocity[i];
          state.swingVelocity[i] += acceleration * dt;
          state.swing[i] += state.swingVelocity[i] * dt;
        }
        moving = true; // snapped strands keep drifting, see `drawThread`
      } else {
        const target = sagFor(leg.physics.ratio);
        const acceleration = SAG_STIFFNESS * (target - state.sag) - SAG_DAMPING * state.sagVelocity;
        state.sagVelocity += acceleration * dt;
        state.sag += state.sagVelocity * dt;
        if (Math.abs(target - state.sag) > 0.0005 || Math.abs(state.sagVelocity) > 0.0005) moving = true;
      }
    }
    if (this.ghost) moving = true;
    return moving;
  }

  private draw(time: number): void {
    const { context: ctx, canvas } = this;
    const ratio = window.devicePixelRatio || 1;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    this.hits = [];

    // Thread labels avoid the pins' own labels and each other.
    const obstacles: Rect[] = [];
    for (const leg of this.legs) {
      for (const sighting of [leg.from, leg.to]) {
        const bob = this.anchor(sighting.position);
        obstacles.push({ x: bob.x + PIN_LABEL.dx, y: bob.y + PIN_LABEL.dy, w: PIN_LABEL.w, h: PIN_LABEL.h });
      }
    }
    for (const leg of this.legs) {
      const state = this.states.get(leg.to.id);
      if (state) this.drawThread(leg, state, time, obstacles);
    }
    this.drawGhost(time);
  }

  private drawThread(leg: LegAnalysis, state: ThreadState, time: number, obstacles: Rect[]): void {
    const ctx = this.context;
    const a = this.anchor(leg.from.position);
    const b = this.anchor(leg.to.position);
    const chord = Math.hypot(b.x - a.x, b.y - a.y);
    const colour = TENSION_COLOUR[leg.physics.tension];
    const emphasised = leg.to.id === this.selectedId || leg.to.id === this.hoveredId;
    const points: { x: number; y: number }[] = [];

    ctx.save();
    ctx.lineCap = "round";
    ctx.strokeStyle = colour;
    ctx.shadowColor = colour;
    ctx.shadowBlur = emphasised ? 14 : 8;
    ctx.lineWidth = emphasised ? 2.6 : 1.7;

    let labelAt: { x: number; y: number };
    if (state.broken) {
      const length = Math.min(chord * 0.3, 64);
      for (const [i, from] of [a, b].entries()) {
        // A little idle drift so a snapped thread never looks frozen.
        const angle = state.swing[i as 0 | 1] + 0.07 * Math.sin(time * 1.3 + i * 2.1);
        const lag = state.swingVelocity[i as 0 | 1] * 0.05;
        const tip = { x: from.x + Math.sin(angle) * length, y: from.y + Math.cos(angle) * length };
        const bend = {
          x: from.x + Math.sin(angle - lag) * length * 0.5,
          y: from.y + Math.cos(angle - lag) * length * 0.5,
        };
        ctx.beginPath();
        ctx.moveTo(from.x, from.y);
        ctx.quadraticCurveTo(bend.x, bend.y, tip.x, tip.y);
        ctx.stroke();
        this.fray(tip, angle);
        for (let s = 0; s <= 12; s++) points.push(quadratic(from, bend, tip, s / 12));
      }
      labelAt = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    } else {
      const sag = state.sag * Math.min(chord, 420);
      const control = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 + 2 * sag };
      const hum = leg.physics.tension === "strained" ? 0.6 + 2.8 * ((leg.physics.ratio - 0.85) / 0.15) : 0;
      const nx = chord > 0 ? -(b.y - a.y) / chord : 0;
      const ny = chord > 0 ? (b.x - a.x) / chord : 0;
      ctx.beginPath();
      const samples = 36;
      for (let s = 0; s <= samples; s++) {
        const u = s / samples;
        const p = quadratic(a, control, b, u);
        const offset = hum * Math.sin(Math.PI * u) * Math.sin(time * 58 + u * 3);
        const x = p.x + nx * offset;
        const y = p.y + ny * offset;
        if (s === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
        points.push({ x, y });
      }
      ctx.stroke();
      labelAt = quadratic(a, control, b, 0.5);
    }
    ctx.restore();

    const label = this.drawLabel(leg, labelAt, colour, emphasised, obstacles);
    obstacles.push(label);
    this.hits.push({ toId: leg.to.id, points, label });
  }

  /** Frayed fibres at the end of a snapped strand. */
  private fray(tip: { x: number; y: number }, angle: number): void {
    const ctx = this.context;
    ctx.save();
    ctx.lineWidth = 1;
    ctx.shadowBlur = 0;
    for (const spread of [-0.45, 0, 0.45]) {
      ctx.beginPath();
      ctx.moveTo(tip.x, tip.y);
      ctx.lineTo(tip.x + Math.sin(angle + spread) * 7, tip.y + Math.cos(angle + spread) * 7);
      ctx.stroke();
    }
    ctx.restore();
  }

  private drawLabel(
    leg: LegAnalysis,
    at: { x: number; y: number },
    colour: string,
    emphasised: boolean,
    obstacles: readonly Rect[],
  ): Rect {
    const ctx = this.context;
    const { physics, mode } = leg;
    const top = `${metres(physics.routeLength)} in ${duration(physics.available)}`;
    const bottom =
      physics.tension === "broken"
        ? `impossible · ${MODE_LABEL[mode].toLowerCase()}`
        : mode === "foot"
          ? `${speed(physics.requiredSpeed)} · ${gaitFor(physics.requiredSpeed)}`
          : `${speed(physics.requiredSpeed)} · ${MODE_LABEL[mode].toLowerCase()}`;

    ctx.save();
    ctx.font = "500 11px 'IBM Plex Mono', ui-monospace, monospace";
    const width = Math.max(ctx.measureText(top).width, ctx.measureText(bottom).width) + 18;
    const height = 36;
    const x = at.x - width / 2;
    let y = at.y + 10;
    for (let attempt = 0; attempt < 4 && obstacles.some((o) => overlaps(o, { x, y, w: width, h: height })); attempt++) {
      y += LABEL_NUDGE;
    }
    ctx.fillStyle = emphasised ? "rgba(16, 19, 24, 0.96)" : "rgba(10, 12, 15, 0.86)";
    ctx.strokeStyle = colour;
    ctx.globalAlpha = 1;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(x, y, width, height, 3);
    ctx.fill();
    ctx.globalAlpha = emphasised ? 0.9 : 0.45;
    ctx.stroke();
    ctx.globalAlpha = 1;
    ctx.fillStyle = "#e9e4d8";
    ctx.textBaseline = "middle";
    ctx.fillText(top, x + 9, y + 11);
    ctx.fillStyle = colour;
    ctx.fillText(bottom, x + 9, y + 25);
    ctx.restore();
    return { x, y, w: width, h: height };
  }

  private drawGhost(time: number): void {
    if (!this.ghost) return;
    const ctx = this.context;
    const trail = this.ghost.trail.map((p) => this.map.project([p[0], p[1]]));
    ctx.save();
    trail.forEach((p, i) => {
      const fade = 1 - (i + 1) / (trail.length + 1);
      ctx.fillStyle = `rgba(255, 252, 240, ${0.35 * fade})`;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 2.6 * fade + 0.8, 0, Math.PI * 2);
      ctx.fill();
    });
    const p = this.map.project([this.ghost.position[0], this.ghost.position[1]]);
    const pulse = (time * 1.4) % 1;
    ctx.strokeStyle = `rgba(255, 252, 240, ${0.6 * (1 - pulse)})`;
    ctx.lineWidth = 1.4;
    ctx.beginPath();
    ctx.arc(p.x, p.y, 6 + pulse * 16, 0, Math.PI * 2);
    ctx.stroke();
    ctx.shadowColor = "#fffcf0";
    ctx.shadowBlur = 16;
    ctx.fillStyle = "#fffcf0";
    ctx.beginPath();
    ctx.arc(p.x, p.y, 5, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }

  /** The leg whose thread or label is under a point in map container pixels, if any. */
  hitAt(x: number, y: number): string | undefined {
    for (const hit of this.hits.toReversed()) {
      const { label } = hit;
      if (x >= label.x && x <= label.x + label.w && y >= label.y && y <= label.y + label.h) return hit.toId;
      if (hit.points.some((p) => Math.hypot(p.x - x, p.y - y) <= HIT_RADIUS)) return hit.toId;
    }
    return undefined;
  }

  private hover(event: PointerEvent): void {
    if (event.buttons !== 0) return;
    const rect = this.canvas.getBoundingClientRect();
    const hovered = this.hitAt(event.clientX - rect.left, event.clientY - rect.top);
    if (hovered === this.hoveredId) return;
    this.hoveredId = hovered;
    this.map.getCanvas().style.cursor = hovered ? "pointer" : "";
    this.dirty = true;
  }
}

function overlaps(a: Rect, b: Rect): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

function quadratic(
  a: { x: number; y: number },
  c: { x: number; y: number },
  b: { x: number; y: number },
  t: number,
): { x: number; y: number } {
  const u = 1 - t;
  return { x: u * u * a.x + 2 * u * t * c.x + t * t * b.x, y: u * u * a.y + 2 * u * t * c.y + t * t * b.y };
}
