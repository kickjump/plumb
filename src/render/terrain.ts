import type { CameraKey, SceneSpec } from "../contract.ts";
import type { FireStep } from "../incident/data.ts";
import { loadIncident } from "../incident/load.ts";
import { assembleIncidentScene, type IncidentScene } from "../incident/scene/assemble.ts";
import { TALLEST_TREE_M } from "../incident/scene/forest.ts";
import { stepAt } from "../incident/time.ts";
import { forestScale, projectedPixels, showForestMesh } from "./lod.ts";
import { GRADE_COLOUR } from "./timeline.ts";

const TREE_SPACING_M = 58;

function escape(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** The 3D wildfire stage: satellite-seen spread advances with the event clock. */
export class TerrainStage {
  private constructor(
    private readonly scene: IncidentScene,
    private readonly steps: readonly FireStep[],
    private readonly fps: number,
  ) {}

  /** `base` is the URL of the directory holding `incident.json` and its grids. */
  static async create(container: HTMLElement, spec: SceneSpec, base: string): Promise<TerrainStage> {
    container.classList.add("stage--terrain");
    const loaded = await loadIncident(base);
    const scene = assembleIncidentScene(container, loaded, { treeSpacing: TREE_SPACING_M, animate: false });
    container.append(scene.labels.element);
    scene.labels.set(
      ["claim"],
      spec.markers.map((marker) => ({
        id: marker.id,
        kind: "claim",
        position: marker.position,
        priority: 100,
        lift: 30,
        html: `<span class="tag__name" style="border-left:3px solid ${GRADE_COLOUR[marker.grade ?? "unverifiable"]}">${escape(marker.label)}</span>`,
      })),
    );
    return new TerrainStage(scene, loaded.incident.steps, spec.fps);
  }

  /** Draws the scene at event `time` with camera `pose`. Three.js draws synchronously. */
  draw(time: number, pose: CameraKey | null, frame: number): Promise<void> {
    const { stage, shading, fire, forest, wind, labels } = this.scene;
    shading.playStep.value = stepAt(this.steps, time);
    fire.update();
    if (pose) {
      stage.look(stage.worldOf(pose.target), pose.bearingDeg, (pose.tiltDeg * Math.PI) / 180, pose.distanceM);
    }
    const scale = forestScale(stage.distance);
    forest.size.value = scale;
    // A whole-incident frame puts every tree on screen at a pixel or two. Drawing
    // those meshes is most of a software-rendered frame and does not read.
    forest.visible = showForestMesh(
      projectedPixels(stage.container.clientHeight, stage.camera.fov, stage.distance, TALLEST_TREE_M * scale),
    );
    wind.update(1 / this.fps, time);
    stage.renderFrame((frame * 1000) / this.fps);
    labels.update();
    return Promise.resolve();
  }
}
