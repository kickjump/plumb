import "maplibre-gl/dist/maplibre-gl.css";
import "./style.css";
import { AttributionControl, Map as MapLibreMap, NavigationControl, setWorkerUrl } from "maplibre-gl";
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import { analyse, Router, type Analysis } from "./analysis.ts";
import { BINNENROTTE, type CaseFile } from "./case.ts";
import { factSheet } from "./facts.ts";
import { distance, type LngLat } from "./geo.ts";
import type { RawStreetGraph } from "./graph.ts";
import { BloomLayer } from "./map/bloom-layer.ts";
import { addOverlays, updateOverlays } from "./map/overlays.ts";
import { BUILDINGS_LAYER, forensicStyle } from "./map/style.ts";
import { PACE_SPEED } from "./physics/movement.ts";
import { sunPosition } from "./physics/sun.ts";
import { decodeCase, encodeCase } from "./share.ts";
import { replaceById, Store, type AppState } from "./store.ts";
import { AskPanel } from "./ui/ask.ts";
import { BloomControl } from "./ui/bloom-control.ts";
import { EvidencePanel } from "./ui/evidence.ts";
import { FindingsPanel } from "./ui/findings.ts";
import { Pins } from "./ui/pins.ts";
import { Tape } from "./ui/tape.ts";
import { PIN_LIFT, Threads } from "./ui/threads.ts";

/** Simulated seconds per real second when the tape plays. */
const PLAYBACK_RATE = 24;
const TRAIL_STEPS = 10;
const TRAIL_SPACING_MS = 3000;
const REDUCED_MOTION = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
/** Room to the right of a pin for its label, and above it for the hanging bob, px. */
const PIN_LABEL_ALLOWANCE = { right: 120, top: PIN_LIFT + 12, bottom: 8 };
const INTRO_BEARING = -22;
const INTRO_PITCH = 54;

setWorkerUrl(mapWorkerUrl);

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing #app root");

const graphResponse = await fetch(`${import.meta.env.BASE_URL}data/rotterdam-centre.streets.json`);
if (!graphResponse.ok) throw new Error(`Street graph failed to load: HTTP ${graphResponse.status}`);
const rawGraph: unknown = await graphResponse.json();
if (!isRawStreetGraph(rawGraph)) throw new Error("Street graph file is malformed");
const router = new Router(rawGraph);

const initialFile = decodeCase(BINNENROTTE, location.hash);
const store = new Store<AppState>({
  file: initialFile,
  playhead: initialFile.sightings[0]?.time ?? initialFile.window.start,
  playing: false,
  selection: null,
  bloom: null,
});

/** Last sun azimuth pushed to the map light, to skip redundant style updates. */
let lastSunAzimuth = Number.NaN;
let lastPlayFrame: number | undefined;
let analysedFile: CaseFile = initialFile;
let analysis: Analysis = analyse(initialFile, router);
function analysisFor(file: CaseFile): Analysis {
  if (file !== analysedFile) {
    analysedFile = file;
    analysis = analyse(file, router);
  }
  return analysis;
}

function updateFile(change: (file: CaseFile) => CaseFile): void {
  store.update((state) => ({ ...state, file: change(state.file) }));
}

// Layout ---------------------------------------------------------------------

root.innerHTML = `
  <div class="map" id="map"></div>
  <div class="vignette" aria-hidden="true"></div>
  <a class="brand" href="./?case=binnenrotte" aria-label="Plumb home">
    <svg viewBox="0 0 20 28" aria-hidden="true"><path d="M10 1 L10 5 M4 5 H16 L10 27 Z" /></svg>
    <span>Plumb</span>
  </a>
  <div class="intro" aria-hidden="true">
    <p class="mono">Case ${initialFile.id} · ${initialFile.place}</p>
    <p class="intro__title">${initialFile.title}</p>
    <p class="intro__line">Is the story plumb?</p>
  </div>`;

const evidence = new EvidencePanel(initialFile, {
  onToggle: (kind, id) =>
    updateFile((file) => {
      switch (kind) {
        case "sighting":
          return { ...file, sightings: replaceById(file.sightings, id, (s) => ({ ...s, included: !s.included })) };
        case "sound":
          return { ...file, sounds: replaceById(file.sounds, id, (c) => ({ ...c, included: !c.included })) };
        case "shadow":
          return { ...file, shadows: replaceById(file.shadows, id, (c) => ({ ...c, included: !c.included })) };
        case "crowd":
          return { ...file, crowd: { ...file.crowd, included: !file.crowd.included } };
      }
    }),
  onFocus: (position, sightingId) => {
    map.flyTo({
      center: [position[0], position[1]],
      zoom: Math.max(map.getZoom(), 15.6),
      duration: REDUCED_MOTION ? 0 : 1100,
    });
    if (sightingId) store.update((state) => ({ ...state, selection: { kind: "sighting", id: sightingId } }));
  },
  onCrowd: (people) => updateFile((file) => ({ ...file, crowd: { ...file.crowd, people } })),
});

const findings = new FindingsPanel({
  onSelectLeg: (toId) => store.update((state) => ({ ...state, selection: { kind: "leg", toId } })),
  onMode: (toId, mode) =>
    updateFile((file) => ({ ...file, sightings: replaceById(file.sightings, toId, (s) => ({ ...s, arrival: mode })) })),
  onShare: () => void share(),
});
findings.askSlot.append(new AskPanel(() => factSheet(store.get().file, analysisFor(store.get().file))).element);

const tape = new Tape({
  onScrub: (time) =>
    store.update((state) => ({
      ...state,
      playing: false,
      playhead: clamp(time, state.file.window.start, state.file.window.end),
    })),
  onRetime: (id, time) =>
    updateFile((file) => ({
      ...file,
      sightings: replaceById(file.sightings, id, (s) => ({
        ...s,
        time: clamp(time, file.window.start, file.window.end),
      })),
    })),
  onTogglePlay: () =>
    store.update((state) => ({
      ...state,
      playing: !state.playing,
      playhead: !state.playing && state.playhead >= state.file.window.end ? state.file.window.start : state.playhead,
    })),
});

const bloomControl = new BloomControl({
  onGrow: (pace, budgetS) =>
    store.update((state) => {
      if (state.selection?.kind !== "sighting") return state;
      return {
        ...state,
        bloom: { originId: state.selection.id, pace, budgetS, generation: (state.bloom?.generation ?? 0) + 1 },
      };
    }),
  onClose: () => store.update((state) => ({ ...state, bloom: null, selection: null })),
});

root.append(evidence.element, findings.element, tape.element, bloomControl.element);

// Map ------------------------------------------------------------------------

const map = new MapLibreMap({
  container: "map",
  style: forensicStyle(),
  center: [4.48, 51.92],
  zoom: 2.4,
  maxPitch: 72,
  attributionControl: false,
});
map.addControl(new AttributionControl({ compact: true }), "bottom-right");
map.addControl(new NavigationControl({ visualizePitch: true }), "bottom-right");

const threads = new Threads(map);
if (import.meta.env.DEV) Object.assign(window, { plumb: { map, store, threads } });
const pins = new Pins(map, {
  onMove: (id, position) =>
    updateFile((file) => ({ ...file, sightings: replaceById(file.sightings, id, (s) => ({ ...s, position })) })),
  onSelect: (id) => store.update((state) => ({ ...state, selection: { kind: "sighting", id } })),
});
const bloomLayer = new BloomLayer(router.graph);
bloomLayer.onProgress = (seconds, budgetS) => bloomControl.progress(seconds, budgetS);

map.on("click", (event) => {
  const leg = threads.hitAt(event.point.x, event.point.y);
  // Clicking empty map clears the selection and any bloom grown from it.
  store.update((state) =>
    leg ? { ...state, selection: { kind: "leg", toId: leg } } : { ...state, selection: null, bloom: null },
  );
});

await new Promise<void>((resolve) => map.once("load", () => resolve()));
addOverlays(map);
map.addLayer(bloomLayer, BUILDINGS_LAYER);
render(store.get(), undefined);
store.subscribe(render);
introduce();

// Rendering ------------------------------------------------------------------

function render(state: AppState, previous: AppState | undefined): void {
  const result = analysisFor(state.file);
  const fileChanged = state.file !== previous?.file;
  const selectionChanged = state.selection !== previous?.selection;
  const selectedLeg = state.selection?.kind === "leg" ? state.selection.toId : undefined;
  const selectedSighting = state.selection?.kind === "sighting" ? state.selection.id : undefined;

  if (fileChanged || selectionChanged) {
    updateOverlays(map, result, state.selection);
    threads.setLegs(result.legs, selectedLeg);
    pins.update(state.file.sightings, state.file.utcOffsetMinutes, selectedSighting);
    pins.updateCameras(state.file.sounds);
    evidence.render(state.file, result, state.selection);
    findings.render(state.file, result, state.selection);
    if (selectionChanged && selectedLeg) {
      findings.element
        .querySelector(`[data-leg="${selectedLeg}"]`)
        ?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }

  const site = state.file.sightings.find((s) => s.id === state.file.siteId)?.position ?? [4.48, 51.92];
  const sun = sunPosition(state.playhead, site);
  tape.render(state.file, result, state.playhead, state.playing, sun);
  if (Math.abs(sun.azimuth - lastSunAzimuth) > 0.05) {
    lastSunAzimuth = sun.azimuth;
    map.setLight({
      anchor: "map",
      color: "#ffe6c2",
      intensity: 0.42,
      position: [1.2, sun.azimuth, Math.min(85, Math.max(5, 90 - sun.altitude))],
    });
  }

  const ghost = ghostAt(result, state.playhead);
  threads.setGhost(
    ghost,
    ghost
      ? Array.from({ length: TRAIL_STEPS }, (_, i) =>
          ghostAt(result, state.playhead - (i + 1) * TRAIL_SPACING_MS),
        ).filter((p): p is LngLat => p !== undefined)
      : [],
  );

  if (state.bloom !== previous?.bloom) renderBloom(state, result, true);
  else if (fileChanged && state.bloom) renderBloom(state, result, false);

  if (selectedSighting) {
    const sighting = state.file.sightings.find((s) => s.id === selectedSighting);
    const index = result.track.findIndex((s) => s.id === selectedSighting);
    const next = index >= 0 ? result.track[index + 1] : undefined;
    if (sighting)
      bloomControl.show(sighting.id, sighting.label, next && (next.time - sighting.time) / 1000, state.bloom);
  } else {
    bloomControl.hide();
  }

  if (state.playing && !previous?.playing) requestAnimationFrame(play);
}

function renderBloom(state: AppState, result: Analysis, grow: boolean): void {
  const request = state.bloom;
  const origin = request && state.file.sightings.find((s) => s.id === request.originId);
  if (!request || !origin) {
    bloomLayer.clear();
    return;
  }
  const pace = PACE_SPEED[request.pace];
  const arrival = router.arrivalTimes(origin.position, pace, result.crowd, request.budgetS);
  const edgeSeconds = router.weightsFor(result.crowd).map((metres) => metres / pace);
  bloomLayer.show({ origin: origin.position, arrival, edgeSeconds, budgetS: request.budgetS }, grow);
}

function play(now: number): void {
  const state = store.get();
  if (!state.playing) {
    lastPlayFrame = undefined;
    return;
  }
  const dt = lastPlayFrame === undefined ? 0 : now - lastPlayFrame;
  lastPlayFrame = now;
  const playhead = Math.min(state.file.window.end, state.playhead + dt * PLAYBACK_RATE);
  store.update((s) => ({ ...s, playhead, playing: playhead < s.file.window.end }));
  requestAnimationFrame(play);
}

/** Where the subject would be at `time` if they moved at a steady pace along each claimed leg. */
function ghostAt(result: Analysis, time: number): LngLat | undefined {
  const { track, legs } = result;
  const first = track[0];
  const last = track.at(-1);
  if (!first || !last || legs.length === 0) return undefined;
  if (time <= first.time) return first.position;
  if (time >= last.time) return last.position;
  const leg = legs.find((l) => time >= l.from.time && time <= l.to.time);
  if (!leg) return undefined;
  const span = leg.to.time - leg.from.time;
  return along(leg.path, span > 0 ? (time - leg.from.time) / span : 1);
}

function along(path: readonly LngLat[], fraction: number): LngLat {
  const lengths = path.slice(1).map((p, i) => distance(path[i]!, p));
  let remaining = lengths.reduce((sum, l) => sum + l, 0) * fraction;
  for (let i = 0; i < lengths.length; i++) {
    const length = lengths[i]!;
    if (remaining <= length && length > 0) {
      const t = remaining / length;
      const a = path[i]!;
      const b = path[i + 1]!;
      return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    }
    remaining -= length;
  }
  return path.at(-1)!;
}

// Behaviour --------------------------------------------------------------------

interface Area {
  readonly left: number;
  readonly right: number;
  readonly top: number;
  readonly bottom: number;
}

function introduce(): void {
  const positions = store.get().file.sightings.map((s) => s.position);
  const { center, zoom } = frameSightings(positions, openArea(), INTRO_BEARING, INTRO_PITCH);
  const target = {
    center: [center[0], center[1]] as [number, number],
    zoom,
    bearing: INTRO_BEARING,
    pitch: INTRO_PITCH,
  };

  if (REDUCED_MOTION) {
    map.jumpTo(target);
    root!.classList.add("is-ready");
    return;
  }
  window.setTimeout(() => {
    root!.classList.add("is-flying");
    map.flyTo({ ...target, duration: 5200, curve: 1.6, essential: true });
    map.once("moveend", () => root!.classList.add("is-ready"));
  }, 1400);
}

/** The map area not covered by panels, in container pixels. */
function openArea(): Area {
  const tapeTop = tape.element.getBoundingClientRect().top;
  if (getComputedStyle(evidence.element).display === "none") {
    return {
      left: 20,
      right: window.innerWidth - 20,
      top: 110,
      bottom: findings.element.getBoundingClientRect().top - 20,
    };
  }
  return {
    left: evidence.element.getBoundingClientRect().right + 28,
    right: findings.element.getBoundingClientRect().left - 28,
    top: 64,
    bottom: tapeTop - 24,
  };
}

/**
 * The closest camera at `bearing` and `pitch` that keeps every pin, with its bob
 * and label, inside `area`. It probes the live projection, so perspective is
 * accounted for (bounds-fitting assumes a flat view). Probing is synchronous, so
 * nothing renders between the temporary jumps.
 */
function frameSightings(
  positions: readonly LngLat[],
  area: Area,
  bearing: number,
  pitch: number,
): { center: LngLat; zoom: number } {
  const original = { center: map.getCenter(), zoom: map.getZoom(), bearing: map.getBearing(), pitch: map.getPitch() };
  const extent = (): Area => {
    const points = positions.map((p) => map.project([p[0], p[1]]));
    return {
      left: Math.min(...points.map((p) => p.x)),
      right: Math.max(...points.map((p) => p.x)) + PIN_LABEL_ALLOWANCE.right,
      top: Math.min(...points.map((p) => p.y)) - PIN_LABEL_ALLOWANCE.top,
      bottom: Math.max(...points.map((p) => p.y)) + PIN_LABEL_ALLOWANCE.bottom,
    };
  };

  let center: LngLat = [
    positions.reduce((sum, p) => sum + p[0], 0) / positions.length,
    positions.reduce((sum, p) => sum + p[1], 0) / positions.length,
  ];
  let zoom = 17;
  for (; zoom > 11; zoom -= 0.05) {
    // Recentre a few times: under perspective, a shift changes the spread.
    for (let pass = 0; pass < 3; pass++) {
      map.jumpTo({ center: [center[0], center[1]], zoom, bearing, pitch });
      const box = extent();
      const anchor = map.project([center[0], center[1]]);
      const shifted = map.unproject([
        anchor.x + (box.left + box.right) / 2 - (area.left + area.right) / 2,
        anchor.y + (box.top + box.bottom) / 2 - (area.top + area.bottom) / 2,
      ]);
      center = [shifted.lng, shifted.lat];
    }
    map.jumpTo({ center: [center[0], center[1]], zoom, bearing, pitch });
    const box = extent();
    if (box.left >= area.left && box.right <= area.right && box.top >= area.top && box.bottom <= area.bottom) break;
  }
  map.jumpTo(original);
  return { center, zoom };
}

async function share(): Promise<void> {
  const hash = encodeCase(store.get().file);
  history.replaceState(null, "", hash);
  try {
    await navigator.clipboard.writeText(location.href);
    findings.flashShared("Link copied");
  } catch {
    // Clipboard access can be refused; the link is still in the address bar.
    findings.flashShared("Link is in the address bar");
  }
}

window.addEventListener("keydown", (event) => {
  const target = event.target as HTMLElement;
  if (target.closest("input, textarea, button, [role=slider]")) return;
  if (event.key === " ") {
    event.preventDefault();
    store.update((state) => ({ ...state, playing: !state.playing }));
  } else if (event.key === "Escape") {
    store.update((state) => ({ ...state, selection: null, bloom: null }));
  }
});

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

function isRawStreetGraph(value: unknown): value is RawStreetGraph {
  if (typeof value !== "object" || value === null) return false;
  const { bbox, nodes, edges } = value as Record<string, unknown>;
  return Array.isArray(bbox) && bbox.length === 4 && Array.isArray(nodes) && Array.isArray(edges);
}
