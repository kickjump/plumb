import { Map as MapLibreMap, type GeoJSONSource } from "maplibre-gl";
import type { Feature, FeatureCollection, LineString, Point } from "geojson";
import type { CameraKey, SceneSpec } from "../contract.ts";
import { forensicStyle } from "../map/style.ts";
import { actorAt, GRADE_COLOUR, stretches, stretchGrades, type Stretch } from "./timeline.ts";

const EARTH_CIRCUMFERENCE_M = 40_075_016.686;
/** MapLibre's default vertical field of view. */
const FOV_DEG = 36.87;

/** Map zoom that puts the camera `distanceM` from its target. */
export function zoomForDistance(distanceM: number, latitude: number, viewportHeight: number): number {
  const pixelsToTarget = viewportHeight / 2 / Math.tan(((FOV_DEG / 2) * Math.PI) / 180);
  const pixelsPerMetre = pixelsToTarget / distanceM;
  return Math.log2((pixelsPerMetre * EARTH_CIRCUMFERENCE_M * Math.cos((latitude * Math.PI) / 180)) / 512);
}

interface Track {
  readonly id: string;
  readonly label: string;
  readonly stretches: Stretch[];
  readonly colours: string[];
}

/** A street map stage: trails grow along the simulated routes, coloured by grade. */
export class StreetStage {
  private readonly map: MapLibreMap;
  private readonly tracks: Track[];

  private constructor(
    container: HTMLElement,
    private readonly spec: SceneSpec,
  ) {
    this.map = new MapLibreMap({
      container,
      style: forensicStyle(),
      interactive: false,
      attributionControl: false,
      fadeDuration: 0,
      maxPitch: 80,
      center: spec.camera[0]?.target ?? [0, 0],
      zoom: 14,
    });
    this.tracks = spec.actors.map((actor) => {
      const list = stretches(actor);
      return {
        id: actor.id,
        label: actor.label,
        stretches: list,
        colours: stretchGrades(actor).map((g) => GRADE_COLOUR[g]),
      };
    });
  }

  static async create(container: HTMLElement, spec: SceneSpec): Promise<StreetStage> {
    const stage = new StreetStage(container, spec);
    await new Promise<void>((resolve) => stage.map.once("load", () => resolve()));
    stage.addLayers();
    return stage;
  }

  private addLayers(): void {
    const empty: FeatureCollection = { type: "FeatureCollection", features: [] };
    this.map.addSource("trails", { type: "geojson", data: empty });
    this.map.addSource("heads", { type: "geojson", data: empty });
    this.map.addSource("markers", { type: "geojson", data: empty });
    this.map.addLayer({
      id: "trail-glow",
      type: "line",
      source: "trails",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: { "line-color": ["get", "colour"], "line-width": 14, "line-opacity": 0.22, "line-blur": 6 },
    });
    this.map.addLayer({
      id: "trail",
      type: "line",
      source: "trails",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: { "line-color": ["get", "colour"], "line-width": 4 },
    });
    this.map.addLayer({
      id: "markers",
      type: "circle",
      source: "markers",
      paint: {
        "circle-radius": 7,
        "circle-color": "#0a0c0f",
        "circle-stroke-color": ["get", "colour"],
        "circle-stroke-width": 3,
      },
    });
    this.map.addLayer({
      id: "marker-labels",
      type: "symbol",
      source: "markers",
      layout: {
        "text-field": ["get", "label"],
        "text-font": ["Noto Sans Regular"],
        "text-size": 15,
        "text-offset": [0, 1.4],
        "text-anchor": "top",
        "text-max-width": 14,
      },
      paint: { "text-color": "#e9e4d8", "text-halo-color": "#0a0c0f", "text-halo-width": 2 },
    });
    this.map.addLayer({
      id: "heads",
      type: "circle",
      source: "heads",
      paint: {
        "circle-radius": 9,
        "circle-color": "#ffffff",
        "circle-stroke-color": ["get", "colour"],
        "circle-stroke-width": 4,
      },
    });
  }

  private source(id: string): GeoJSONSource {
    const source = this.map.getSource<GeoJSONSource>(id);
    if (!source) throw new Error(`Map source ${id} is missing`);
    return source;
  }

  /** Draws the scene at event `time` with camera `pose`, resolving once every tile is in. */
  async draw(time: number, pose: CameraKey | null): Promise<void> {
    const trails: Feature<LineString>[] = [];
    const heads: Feature<Point>[] = [];
    for (const track of this.tracks) {
      const { position, covered } = actorAt(track.stretches, time);
      covered.forEach((points, i) => {
        if (points.length < 2) return;
        trails.push({
          type: "Feature",
          properties: { colour: track.colours[i] },
          geometry: { type: "LineString", coordinates: points.map((p) => [p[0], p[1]]) },
        });
      });
      if (position) {
        const current = track.colours[Math.max(0, covered.length - 1)];
        heads.push({
          type: "Feature",
          properties: { colour: current },
          geometry: { type: "Point", coordinates: [position[0], position[1]] },
        });
      }
    }
    const markers: Feature<Point>[] = this.spec.markers
      .filter((marker) => marker.from <= time)
      .map((marker) => ({
        type: "Feature",
        properties: { label: marker.label, colour: GRADE_COLOUR[marker.grade ?? "unverifiable"] },
        geometry: { type: "Point", coordinates: [marker.position[0], marker.position[1]] },
      }));
    this.source("trails").setData({ type: "FeatureCollection", features: trails });
    this.source("heads").setData({ type: "FeatureCollection", features: heads });
    this.source("markers").setData({ type: "FeatureCollection", features: markers });
    if (pose) {
      this.map.jumpTo({
        center: pose.target,
        zoom: zoomForDistance(pose.distanceM, pose.target[1], this.map.getContainer().clientHeight),
        bearing: pose.bearingDeg,
        pitch: Math.min(pose.tiltDeg, 80),
      });
    }
    const idle = new Promise<void>((resolve) => this.map.once("idle", () => resolve()));
    this.map.triggerRepaint();
    await idle;
  }
}
