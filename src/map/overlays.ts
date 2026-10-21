import type { Feature, FeatureCollection, Geometry } from "geojson";
import type { GeoJSONSource, Map as MapLibreMap } from "maplibre-gl";
import type { Analysis } from "../analysis.ts";
import { circle, destination, type LngLat } from "../geo.ts";
import type { Tension } from "../physics/movement.ts";
import type { Selection } from "../store.ts";
import { BUILDINGS_LAYER } from "./style.ts";

export const TENSION_COLOUR: Record<Tension, string> = {
  slack: "#6fd3b8",
  taut: "#e9e4d8",
  strained: "#f4a62a",
  broken: "#ff4b3e",
};

const SOUND = "#8ab4ff";
const SUN = "#f7d474";
const CROWD = "#f4a62a";
const SHADOW_RAY_M = 140;

type Collection = FeatureCollection<Geometry, Record<string, string | number | boolean>>;

const EMPTY: Collection = { type: "FeatureCollection", features: [] };

/** Ground-level evidence drawn into the map itself, beneath the buildings. */
export function addOverlays(map: MapLibreMap): void {
  for (const id of ["crowd", "rings", "ring-fix", "routes", "shadows"]) {
    map.addSource(id, { type: "geojson", data: EMPTY });
  }
  const before = BUILDINGS_LAYER;

  map.addLayer(
    {
      id: "crowd-fill",
      type: "fill",
      source: "crowd",
      paint: {
        "fill-color": CROWD,
        "fill-opacity": ["interpolate", ["linear"], ["get", "density"], 0, 0.04, 1, 0.16, 3, 0.32],
      },
    },
    before,
  );
  map.addLayer(
    {
      id: "crowd-edge",
      type: "line",
      source: "crowd",
      paint: { "line-color": CROWD, "line-opacity": 0.55, "line-width": 1, "line-dasharray": [1, 2] },
    },
    before,
  );
  map.addLayer(
    {
      id: "ring-band",
      type: "fill",
      source: "rings",
      filter: ["==", ["get", "part"], "band"],
      paint: { "fill-color": SOUND, "fill-opacity": 0.2 },
    },
    before,
  );
  map.addLayer(
    {
      id: "ring-line",
      type: "line",
      source: "rings",
      filter: ["==", ["get", "part"], "centre"],
      paint: { "line-color": SOUND, "line-width": 1.4, "line-opacity": 0.9, "line-dasharray": [4, 3] },
    },
    before,
  );
  map.addLayer(
    {
      id: "routes-glow",
      type: "line",
      source: "routes",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": ["get", "colour"],
        "line-width": ["case", ["get", "selected"], 14, 0],
        "line-opacity": 0.22,
        "line-blur": 8,
      },
    },
    before,
  );
  map.addLayer(
    {
      id: "routes-line",
      type: "line",
      source: "routes",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": ["get", "colour"],
        "line-width": ["case", ["get", "selected"], 3, 1.4],
        "line-opacity": ["case", ["get", "selected"], 0.95, 0.4],
        "line-dasharray": [1, 1.6],
      },
    },
    before,
  );
  map.addLayer(
    {
      id: "shadow-rays",
      type: "line",
      source: "shadows",
      layout: { "line-cap": "round" },
      paint: {
        "line-color": SUN,
        "line-width": ["match", ["get", "kind"], "measured", 3, 1.6],
        "line-opacity": ["match", ["get", "kind"], "measured", 0.95, 0.6],
        "line-dasharray": ["match", ["get", "kind"], "measured", ["literal", [1, 0]], ["literal", [2, 2]]],
      },
    },
    before,
  );
  map.addLayer({
    id: "shadow-labels",
    type: "symbol",
    source: "shadows",
    layout: {
      "symbol-placement": "point",
      "text-field": ["get", "label"],
      "text-font": ["Noto Sans Regular"],
      "text-size": 10.5,
      "text-offset": [0, -0.9],
      "text-allow-overlap": true,
    },
    paint: { "text-color": SUN, "text-halo-color": "#0a0c0f", "text-halo-width": 1.6 },
    filter: ["==", ["geometry-type"], "Point"],
  });
  map.addLayer({
    id: "ring-fix",
    type: "circle",
    source: "ring-fix",
    paint: {
      "circle-radius": ["case", ["get", "primary"], 6, 4],
      "circle-color": "rgba(0,0,0,0)",
      "circle-stroke-color": SOUND,
      "circle-stroke-width": ["case", ["get", "primary"], 2, 1],
      "circle-stroke-opacity": ["case", ["get", "primary"], 1, 0.35],
    },
  });
}

export function updateOverlays(map: MapLibreMap, analysis: Analysis, selection: Selection | null): void {
  setData(map, "crowd", {
    type: "FeatureCollection",
    features: analysis.crowd.zone.included
      ? [
          polygonFeature([...analysis.crowd.zone.polygon, analysis.crowd.zone.polygon[0]!], {
            density: analysis.crowd.density,
          }),
        ]
      : [],
  });

  const rings: Feature<Geometry, Record<string, string | number | boolean>>[] = [];
  for (const sound of analysis.sounds) {
    const { position } = sound.clip;
    const { radius, uncertainty } = sound.range;
    const outer = circle(position, radius + uncertainty);
    const inner = circle(position, Math.max(0, radius - uncertainty)).toReversed();
    rings.push({
      type: "Feature",
      properties: { part: "band" },
      geometry: { type: "Polygon", coordinates: [outer.map(toPosition), inner.map(toPosition)] },
    });
    rings.push(lineFeature(circle(position, radius), { part: "centre" }));
  }
  setData(map, "rings", { type: "FeatureCollection", features: rings });
  setData(map, "ring-fix", {
    type: "FeatureCollection",
    features: (analysis.ringFix?.points ?? []).map((p) =>
      pointFeature(p, { primary: p === analysis.ringFix?.nearest }),
    ),
  });

  const selectedLeg = selection?.kind === "leg" ? selection.toId : undefined;
  setData(map, "routes", {
    type: "FeatureCollection",
    features: analysis.legs.map((leg) =>
      lineFeature(leg.path, { colour: TENSION_COLOUR[leg.physics.tension], selected: leg.to.id === selectedLeg }),
    ),
  });

  const shadows: Feature<Geometry, Record<string, string | number | boolean>>[] = [];
  for (const shadow of analysis.shadows) {
    const at = shadow.sighting.position;
    const measuredEnd = destination(at, shadow.clip.measuredBearing, SHADOW_RAY_M);
    const expectedEnd = destination(at, shadow.expectedBearing, SHADOW_RAY_M);
    shadows.push(lineFeature([at, measuredEnd], { kind: "measured" }));
    shadows.push(lineFeature([at, expectedEnd], { kind: "expected" }));
    shadows.push(pointFeature(measuredEnd, { label: `in clip ${Math.round(shadow.clip.measuredBearing)}°` }));
    shadows.push(pointFeature(expectedEnd, { label: `at claimed time ${Math.round(shadow.expectedBearing)}°` }));
  }
  setData(map, "shadows", { type: "FeatureCollection", features: shadows });
}

function setData(map: MapLibreMap, id: string, data: Collection): void {
  map.getSource<GeoJSONSource>(id)?.setData(data);
}

function toPosition(p: LngLat): [number, number] {
  return [p[0], p[1]];
}

function lineFeature(
  coordinates: readonly LngLat[],
  properties: Record<string, string | number | boolean>,
): Feature<Geometry, Record<string, string | number | boolean>> {
  return { type: "Feature", properties, geometry: { type: "LineString", coordinates: coordinates.map(toPosition) } };
}

function polygonFeature(
  ring: readonly LngLat[],
  properties: Record<string, string | number | boolean>,
): Feature<Geometry, Record<string, string | number | boolean>> {
  return { type: "Feature", properties, geometry: { type: "Polygon", coordinates: [ring.map(toPosition)] } };
}

function pointFeature(
  p: LngLat,
  properties: Record<string, string | number | boolean>,
): Feature<Geometry, Record<string, string | number | boolean>> {
  return { type: "Feature", properties, geometry: { type: "Point", coordinates: toPosition(p) } };
}
