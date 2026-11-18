/**
 * The reenactment page. A driver (render/render.ts) loads a SceneSpec, then asks for
 * frames one at a time; each resolves once the frame is fully drawn. Nothing here
 * reads a real-time clock, so the same spec and frame always draw the same pixels.
 */
import "./render.css";
import { setWorkerUrl } from "maplibre-gl";
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";
import type { SceneSpec } from "../contract.ts";
import { Overlay } from "./overlay.ts";
import { StreetStage } from "./streets.ts";
import { TerrainStage } from "./terrain.ts";
import { cameraAt, frameCount, sceneTime, videoSeconds } from "./timeline.ts";

setWorkerUrl(mapWorkerUrl);

interface Drawable {
  draw(time: number, pose: ReturnType<typeof cameraAt>, frame: number): Promise<void>;
}

/** Stage data the page can fetch: the street graph URL, or the incident directory URL. */
export interface StageAssets {
  readonly base: string;
}

export interface RenderApi {
  load(spec: SceneSpec, assets: StageAssets): Promise<{ frames: number }>;
  frame(n: number): Promise<void>;
}

declare global {
  interface Window {
    __plumbRender: RenderApi;
  }
}

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing #app root");

let current: { spec: SceneSpec; stage: Drawable; overlay: Overlay } | null = null;

window.__plumbRender = {
  async load(spec, assets) {
    const [width, height] = spec.size;
    root.style.width = `${width}px`;
    root.style.height = `${height}px`;
    root.innerHTML = `<div class="stage"></div>`;
    const container = root.querySelector<HTMLElement>(".stage")!;
    const stage: Drawable =
      spec.stage.type === "streets"
        ? await StreetStage.create(container, spec)
        : await TerrainStage.create(container, spec, assets.base);
    const overlay = new Overlay(spec);
    root.append(overlay.element);
    await document.fonts.ready;
    current = { spec, stage, overlay };
    return { frames: frameCount(spec) };
  },

  async frame(n) {
    if (!current) throw new Error("Call load() before frame()");
    const { spec, stage, overlay } = current;
    const seconds = videoSeconds(spec, n);
    const time = sceneTime(spec, seconds);
    overlay.update(seconds, time);
    await stage.draw(time, cameraAt(spec.camera, seconds), n);
    // Let the browser lay out and paint the overlay before the frame is captured.
    await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  },
};

document.documentElement.dataset.ready = "true";
