import type { StyleSpecification } from "maplibre-gl";

/** Layer that overlays are inserted beneath, so buildings occlude ground-level evidence. */
export const BUILDINGS_LAYER = "buildings";

/** Latin-script name where OpenStreetMap has one, else the local name. */
function name(): ["coalesce", ["get", string], ["get", string]] {
  return ["coalesce", ["get", "name:latin"], ["get", "name"]];
}

/**
 * A dark, quiet basemap. Streets and buildings recede so evidence can glow.
 * Tiles: OpenFreeMap (OpenMapTiles schema, OpenStreetMap data), no API key.
 */
export function forensicStyle(): StyleSpecification {
  return {
    version: 8,
    glyphs: "https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf",
    sources: {
      openmaptiles: { type: "vector", url: "https://tiles.openfreemap.org/planet" },
    },
    sky: {
      "sky-color": "#07090c",
      "horizon-color": "#141a22",
      "fog-color": "#0a0c10",
      "sky-horizon-blend": 0.7,
      "horizon-fog-blend": 0.8,
      "fog-ground-blend": 0.6,
    },
    light: { anchor: "map", color: "#ffe6c2", intensity: 0.42, position: [1.2, 200, 56] },
    layers: [
      { id: "background", type: "background", paint: { "background-color": "#0a0c0f" } },
      {
        id: "landcover",
        type: "fill",
        source: "openmaptiles",
        "source-layer": "park",
        paint: { "fill-color": "#0c120f", "fill-opacity": 0.9 },
      },
      {
        id: "water",
        type: "fill",
        source: "openmaptiles",
        "source-layer": "water",
        paint: { "fill-color": "#0b1520" },
      },
      {
        id: "water-edge",
        type: "line",
        source: "openmaptiles",
        "source-layer": "water",
        paint: { "line-color": "#14273a", "line-width": 1 },
      },
      {
        id: "paths",
        type: "line",
        source: "openmaptiles",
        "source-layer": "transportation",
        filter: ["match", ["get", "class"], ["path", "track"], true, false],
        paint: {
          "line-color": "#1d232b",
          "line-width": ["interpolate", ["linear"], ["zoom"], 14, 0.5, 18, 2],
          "line-dasharray": [2, 1.5],
        },
      },
      {
        id: "minor-roads",
        type: "line",
        source: "openmaptiles",
        "source-layer": "transportation",
        filter: ["match", ["get", "class"], ["minor", "service", "pedestrian", "raceway"], true, false],
        layout: { "line-cap": "round", "line-join": "round" },
        paint: {
          "line-color": "#1a1f26",
          "line-width": ["interpolate", ["exponential", 1.6], ["zoom"], 12, 0.4, 18, 10],
        },
      },
      {
        id: "major-roads",
        type: "line",
        source: "openmaptiles",
        "source-layer": "transportation",
        filter: ["match", ["get", "class"], ["motorway", "trunk", "primary", "secondary", "tertiary"], true, false],
        layout: { "line-cap": "round", "line-join": "round" },
        paint: {
          "line-color": "#232931",
          "line-width": ["interpolate", ["exponential", 1.6], ["zoom"], 10, 0.6, 18, 18],
        },
      },
      {
        id: "rail",
        type: "line",
        source: "openmaptiles",
        "source-layer": "transportation",
        filter: ["match", ["get", "class"], ["rail", "transit"], true, false],
        paint: { "line-color": "#2b2633", "line-width": 1, "line-dasharray": [3, 2] },
      },
      {
        id: BUILDINGS_LAYER,
        type: "fill-extrusion",
        source: "openmaptiles",
        "source-layer": "building",
        minzoom: 13,
        paint: {
          "fill-extrusion-color": [
            "interpolate",
            ["linear"],
            ["coalesce", ["get", "render_height"], 0],
            0,
            "#1a1f27",
            40,
            "#232a35",
            120,
            "#33404f",
          ],
          "fill-extrusion-height": ["coalesce", ["get", "render_height"], 0],
          "fill-extrusion-base": ["coalesce", ["get", "render_min_height"], 0],
          "fill-extrusion-opacity": 1,
          "fill-extrusion-vertical-gradient": true,
        },
      },
      {
        id: "street-names",
        type: "symbol",
        source: "openmaptiles",
        "source-layer": "transportation_name",
        minzoom: 15,
        layout: {
          "symbol-placement": "line",
          "text-field": name(),
          "text-font": ["Noto Sans Regular"],
          "text-size": 10,
          "text-letter-spacing": 0.04,
        },
        paint: { "text-color": "#59616c", "text-halo-color": "#0a0c0f", "text-halo-width": 1.4 },
      },
      {
        id: "water-names",
        type: "symbol",
        source: "openmaptiles",
        "source-layer": "water_name",
        filter: ["==", ["geometry-type"], "Point"],
        layout: {
          "text-field": name(),
          "text-font": ["Noto Sans Italic"],
          "text-size": 12,
          "text-letter-spacing": 0.2,
        },
        paint: { "text-color": "#2f4a66" },
      },
      {
        id: "stations",
        type: "symbol",
        source: "openmaptiles",
        "source-layer": "poi",
        minzoom: 14,
        filter: ["==", ["get", "class"], "railway"],
        layout: {
          "text-field": name(),
          "text-font": ["Noto Sans Regular"],
          "text-size": 10.5,
          "text-transform": "uppercase",
          "text-letter-spacing": 0.12,
        },
        paint: { "text-color": "#8b80b8", "text-halo-color": "#0a0c0f", "text-halo-width": 1.4 },
      },
      {
        id: "places",
        type: "symbol",
        source: "openmaptiles",
        "source-layer": "place",
        filter: ["match", ["get", "class"], ["city", "town", "suburb", "neighbourhood", "country"], true, false],
        layout: {
          "text-field": name(),
          "text-font": ["Noto Sans Bold"],
          "text-size": ["match", ["get", "class"], ["city", "country"], 14, 10.5],
          "text-transform": "uppercase",
          "text-letter-spacing": 0.24,
        },
        paint: { "text-color": "#6b7480", "text-halo-color": "#0a0c0f", "text-halo-width": 1.6 },
      },
    ],
  };
}
