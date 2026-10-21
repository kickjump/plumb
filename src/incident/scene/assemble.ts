import {
  DataTexture,
  RGBAFormat,
  UnsignedByteType,
  type BufferGeometry,
  type Mesh,
  type ShaderMaterial,
  type Texture,
} from "three";
import { arrivalAt, NEVER, rasterizeArrival, type ArrivalGrid } from "../arrival.ts";
import type { Position } from "../data.ts";
import { centroid } from "../geometry.ts";
import type { LoadedIncident } from "../load.ts";
import { planVegetation, type TreePlan } from "../vegetation.ts";
import { FireLayer } from "./fire.ts";
import { Forest } from "./forest.ts";
import { Labels } from "./labels.ts";
import { createShading, type Shading } from "./shading.ts";
import { Stage } from "./stage.ts";
import { createContextTerrain, createTerrain, createTerrainLayers, type TerrainLayers } from "./terrain.ts";
import { arrivalTexture, gradientTexture, mapTexture, severityTexture } from "./textures.ts";
import { WindLayer } from "./wind.ts";

/** Arrival grid cells per elevation cell along each axis. */
const ARRIVAL_DETAIL = 2;
/** Below this the valley floor is city, not forest. */
const TREELINE_FLOOR_M = 380;

/** Every part of the 3D incident scene, wired together. */
export interface IncidentScene {
  readonly stage: Stage;
  readonly shading: Shading;
  readonly terrainLayers: TerrainLayers;
  readonly shadeRelief: { value: number };
  readonly terrain: Mesh<BufferGeometry, ShaderMaterial>;
  readonly fire: FireLayer;
  readonly forest: Forest;
  readonly wind: WindLayer;
  readonly labels: Labels;
  readonly arrival: ArrivalGrid;
  readonly plan: TreePlan;
  /** Centre of the final outline. */
  readonly centre: Position;
}

export interface AssembleOptions {
  /** Distance between candidate tree sites, metres. */
  readonly treeSpacing: number;
  /** Render continuously (the app) or only on demand (the renderer). */
  readonly animate: boolean;
}

/**
 * Builds the terrain, forest, fire, wind and labels for an incident inside `viewport`.
 * The web app and the reenactment renderer share it, so a reenactment looks exactly
 * like the investigation view.
 */
export function assembleIncidentScene(
  viewport: HTMLElement,
  loaded: LoadedIncident,
  options: AssembleOptions,
): IncidentScene {
  const { incident, field, context, burnSeverity } = loaded;
  const { steps } = incident;
  const frame = field.frame;
  const centre = centroid(steps.at(-1)!.perimeter.flatMap((polygon) => polygon[0] ?? [])) ?? frame.origin;

  const arrival = rasterizeArrival(
    incident.bbox,
    field.width * ARRIVAL_DETAIL,
    field.height * ARRIVAL_DETAIL,
    steps.map((step) => step.perimeter),
  );
  const water = rasterizeArrival(incident.bbox, field.width, field.height, [incident.lakes]);
  const plan = planVegetation(field, arrival, {
    spacing: options.treeSpacing,
    seed: 2020,
    bare: (u, v) => field.atUv(u, v) < TREELINE_FLOOR_M || arrivalAt(water, u, v) !== NEVER,
  });

  const shading = createShading(field.min);
  const terrainLayers = createTerrainLayers();
  const shadeRelief = { value: 1.2 };
  const stage = new Stage(viewport, field, shading, { animate: options.animate });
  const placeholder: Texture = new DataTexture(
    new Uint8Array([214, 200, 170, 255]),
    1,
    1,
    RGBAFormat,
    UnsignedByteType,
  );
  placeholder.needsUpdate = true;

  const fire = new FireLayer(steps, field, frame, shading);
  const terrain = createTerrain(
    field,
    frame,
    shading,
    terrainLayers,
    {
      gradient: gradientTexture(field),
      arrival: arrivalTexture(arrival),
      map: mapTexture(incident, incident.bbox),
      imagery: placeholder,
      hotspots: fire.hotspots,
      severity: severityTexture(burnSeverity, steps.at(-1)!.perimeter),
    },
    shadeRelief,
  );
  const surroundings = createContextTerrain(
    context,
    frame,
    shading,
    terrainLayers,
    gradientTexture(context),
    shadeRelief,
  );
  const forest = new Forest(plan, shading, frame.widthM, frame.heightM);
  const wind = new WindLayer(incident.weather, field, shading);
  const labels = new Labels(stage);
  stage.add(surroundings, terrain, forest.group, fire.group, wind.lines);
  stage.onResize((width, height) => fire.setResolution(width, height));

  return { stage, shading, terrainLayers, shadeRelief, terrain, fire, forest, wind, labels, arrival, plan, centre };
}
