import { Vector3 } from "three";
import type { Position } from "../data.ts";
import type { Stage } from "./stage.ts";

export type LabelKind = "peak" | "town" | "landmark" | "water" | "event" | "claim" | "front";

export interface LabelSpec {
  readonly id: string;
  readonly kind: LabelKind;
  readonly position: Position;
  /** Higher wins when labels collide. */
  readonly priority: number;
  readonly html: string;
  /** Metres above ground the anchor floats. */
  readonly lift?: number;
}

interface Placed {
  spec: LabelSpec;
  readonly element: HTMLElement;
  world: Vector3;
  exaggeration: number;
  visible: boolean;
  /** Body size in px, measured once per content change; null until measured. */
  size: readonly [number, number] | null;
}

const PINNED: ReadonlySet<LabelKind> = new Set(["claim", "event", "front"]);

/** The anchor sits on the point; the body grows up and to the right of it. */
function body(html: string): string {
  return `<div class="tag__body">${html}</div>`;
}

/** Room each label claims on screen, so neighbours do not overlap, px. */
const PAD = 6;

export class Labels {
  readonly element = document.createElement("div");
  private readonly placed = new Map<string, Placed>();
  private readonly hiddenKinds = new Set<LabelKind>();
  private projected = new Vector3();

  constructor(private readonly stage: Stage) {
    this.element.className = "labels";
    this.element.setAttribute("aria-hidden", "true");
  }

  /** Replaces every label of the given kinds with `specs`. */
  set(kinds: readonly LabelKind[], specs: readonly LabelSpec[]): void {
    const keep = new Set(specs.map((spec) => spec.id));
    for (const [id, placed] of this.placed) {
      if (kinds.includes(placed.spec.kind) && !keep.has(id)) {
        placed.element.remove();
        this.placed.delete(id);
      }
    }
    for (const spec of specs) {
      const existing = this.placed.get(spec.id);
      if (existing) {
        if (existing.spec.html !== spec.html) {
          existing.element.innerHTML = body(spec.html);
          existing.size = null;
        }
        existing.spec = spec;
        existing.exaggeration = Number.NaN;
        continue;
      }
      const element = document.createElement("div");
      element.className = `tag tag--${spec.kind}`;
      element.innerHTML = body(spec.html);
      this.element.append(element);
      this.placed.set(spec.id, {
        spec,
        element,
        world: new Vector3(),
        exaggeration: Number.NaN,
        visible: false,
        size: null,
      });
    }
  }

  showKind(kind: LabelKind, visible: boolean): void {
    if (visible) this.hiddenKinds.delete(kind);
    else this.hiddenKinds.add(kind);
  }

  /** Projects, occludes and declutters; call once per frame after the camera moves. */
  update(): void {
    const { camera, container } = this.stage;
    const width = container.clientWidth;
    const height = container.clientHeight;
    const exaggeration = this.stage.shading.exaggeration.value;
    const taken: [number, number, number, number][] = [];
    const ordered = [...this.placed.values()].sort((a, b) => b.spec.priority - a.spec.priority);
    // Measure new labels in one batch, before any transform writes, to avoid layout thrash.
    for (const placed of ordered) {
      if (placed.size) continue;
      const content = placed.element.firstElementChild;
      placed.size = content instanceof HTMLElement ? [content.offsetWidth, content.offsetHeight] : [80, 18];
    }

    for (const placed of ordered) {
      if (placed.exaggeration !== exaggeration) {
        placed.world = this.stage.worldOf(placed.spec.position, placed.spec.lift ?? 0);
        placed.exaggeration = exaggeration;
      }
      let show = !this.hiddenKinds.has(placed.spec.kind);
      let x = 0;
      let y = 0;
      if (show) {
        this.projected.copy(placed.world).project(camera);
        x = (this.projected.x * 0.5 + 0.5) * width;
        y = (-this.projected.y * 0.5 + 0.5) * height;
        show = this.projected.z < 1 && x > -40 && x < width + 40 && y > -20 && y < height + 20;
      }
      // Evidence pins float like callouts; only the scenery hides behind ridges.
      if (show && !PINNED.has(placed.spec.kind) && this.stage.occluded(placed.world)) show = false;
      if (show) {
        const [w, h] = placed.size ?? [80, 18];
        const box: [number, number, number, number] = [x - PAD, y - h - PAD, x + w + PAD, y + PAD];
        if (taken.some((t) => box[0] < t[2] && box[2] > t[0] && box[1] < t[3] && box[3] > t[1])) show = false;
        else taken.push(box);
      }
      if (show) placed.element.style.transform = `translate3d(${x.toFixed(1)}px, ${y.toFixed(1)}px, 0)`;
      if (show !== placed.visible) {
        placed.element.classList.toggle("is-visible", show);
        placed.visible = show;
      }
    }
  }
}
