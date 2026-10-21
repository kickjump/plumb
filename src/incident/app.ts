import "./incident.css";
import { DataTexture, RGBAFormat, UnsignedByteType, Vector3, type Texture } from "three";
import { sunPosition } from "../physics/sun.ts";
import { Store } from "../store.ts";
import { arrivalAt, NEVER, rasterizeArrival } from "./arrival.ts";
import { parseIncident, type IncidentFile, type Position } from "./data.ts";
import { analyseIncident, formatAcres, formatDistance, type KeyEvent } from "./findings.ts";
import { centroid, distanceToPolygons } from "./geometry.ts";
import { compassPoint, Heightfield } from "./heightfield.ts";
import { FireLayer } from "./scene/fire.ts";
import { Forest } from "./scene/forest.ts";
import { Labels, type LabelSpec } from "./scene/labels.ts";
import { createShading } from "./scene/shading.ts";
import { Stage, type ViewMode } from "./scene/stage.ts";
import { createContextTerrain, createTerrain, createTerrainLayers } from "./scene/terrain.ts";
import { arrivalTexture, gradientTexture, imageryTexture, mapTexture, severityTexture } from "./scene/textures.ts";
import { severityClass, SeverityField } from "./severity.ts";
import { WindLayer } from "./scene/wind.ts";
import { formatMoment, stepAt, zoneName } from "./time.ts";
import { DEFAULT_LAYERS, Sidebar, type LayerId, type LayerSetting, type LayerSettings } from "./ui/sidebar.ts";
import { Timeline, type PlaybackSpeed } from "./ui/timeline.ts";
import { planVegetation } from "./vegetation.ts";

/** Simulated hours per real second at 1× playback. */
const PLAYBACK_HOURS_PER_S = 6;
/** Arrival grid cells per elevation cell along each axis. */
const ARRIVAL_DETAIL = 2;
/** Phones and tablets get a sparser forest to keep the GPU cool. */
const TREE_SPACING_M = window.matchMedia("(pointer: coarse)").matches ? 90 : 58;
/** Below this the valley floor is city, not forest. */
const TREELINE_FLOOR_M = 380;
const STUDIO_SUN = { azimuth: 300, altitude: 38 };
const HOUR_MS = 3_600_000;
const REDUCED_MOTION = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

interface ViewState {
  readonly playhead: number;
  readonly playing: boolean;
  readonly speed: PlaybackSpeed;
  readonly layers: LayerSettings;
  readonly mode: ViewMode;
}

const root = document.querySelector<HTMLElement>("#app");
if (!root) throw new Error("Missing #app root");
root.className = "incident";
root.innerHTML = `<div class="loading" role="status"><span class="loading__mark" aria-hidden="true"></span>Loading the Bobcat Fire…</div>`;
document.documentElement.dataset.case = "incident";

const DATA = `${import.meta.env.BASE_URL}data/bobcat/`;

async function load(): Promise<{
  incident: IncidentFile;
  field: Heightfield;
  context: Heightfield;
  burnSeverity: SeverityField;
}> {
  const get = async (file: string): Promise<Response> => {
    const response = await fetch(`${DATA}${file}`);
    if (!response.ok) throw new Error(`${file} failed to load: HTTP ${response.status}`);
    return response;
  };
  const incident = parseIncident(await (await get("incident.json")).json());
  const [fieldBytes, contextBytes, severityBytes] = await Promise.all([
    get(incident.elevation.file).then((r) => r.arrayBuffer()),
    get(incident.contextElevation.file).then((r) => r.arrayBuffer()),
    get(incident.burnSeverity.file).then((r) => r.arrayBuffer()),
  ]);
  return {
    incident,
    field: Heightfield.decode(incident.elevation, fieldBytes),
    context: Heightfield.decode(incident.contextElevation, contextBytes),
    burnSeverity: SeverityField.decode(incident.burnSeverity, severityBytes),
  };
}

const { incident, field, context, burnSeverity } = await load();
const { steps, timeZone } = incident;
const tz = zoneName(steps[0]!.pass, timeZone);
const describe = (time: number): string => `${formatMoment(time, timeZone)} ${tz}`;
const findings = analyseIncident(incident, burnSeverity, describe);
const frame = field.frame;
const centre: Position = centroid(steps.at(-1)!.perimeter.flatMap((polygon) => polygon[0] ?? [])) ?? frame.origin;

const arrival = rasterizeArrival(
  incident.bbox,
  field.width * ARRIVAL_DETAIL,
  field.height * ARRIVAL_DETAIL,
  steps.map((step) => step.perimeter),
);
const water = rasterizeArrival(incident.bbox, field.width, field.height, [incident.lakes]);
const plan = planVegetation(field, arrival, {
  spacing: TREE_SPACING_M,
  seed: 2020,
  bare: (u, v) => field.atUv(u, v) < TREELINE_FLOOR_M || arrivalAt(water, u, v) !== NEVER,
});

// Layout ---------------------------------------------------------------------

const first = steps[0]!;
const last = steps.at(-1)!;
root.innerHTML = `
  <header class="topbar">
    <a class="brand" href="./" aria-label="Plumb home">
      <svg viewBox="0 0 20 28" aria-hidden="true"><path d="M10 1 L10 5 M4 5 H16 L10 27 Z" /></svg>
      <span>Plumb</span>
    </a>
    <span class="topbar__product">Wildfire forensics</span>
    <nav class="cases" aria-label="Cases">
      <a aria-current="page" href="./?case=bobcat">${incident.name}</a>
      <a href="./?case=binnenrotte">Binnenrotte blast</a>
    </nav>
    <span class="topbar__place">${incident.place}</span>
    <span class="topbar__dates mono">${formatMoment(first.pass, timeZone).split(",")[0]} – ${formatMoment(last.pass, timeZone).split(",")[0]}, 2020</span>
  </header>
  <main class="stage" aria-label="3D map of the ${incident.name}">
    <div class="viewport"></div>
    <div class="title-card">
      <p class="eyebrow">Case · ${incident.place}</p>
      <h1>The ${incident.name}</h1>
      <p>What ${steps.length} satellite passes saw, set against what was said.</p>
    </div>
    <div class="probe" role="tooltip" hidden></div>
    <div class="map-controls">
      <div class="scalebar" aria-hidden="true"><span class="scalebar__bar"></span><span class="scalebar__label mono"></span></div>
      <button class="compass" aria-label="Face north"><svg viewBox="0 0 24 24" aria-hidden="true"><path class="compass__n" d="M12 3 L15 12 H9 Z"/><path class="compass__s" d="M12 21 L9 12 H15 Z"/></svg></button>
      <div class="segmented" role="group" aria-label="View mode">
        <button data-mode="2d" aria-pressed="false">2D</button>
        <button data-mode="3d" aria-pressed="true">3D</button>
      </div>
      <button class="icon-button" data-fit aria-label="Show the whole fire"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4" fill="none" stroke="currentColor" stroke-width="1.5"/></svg></button>
    </div>
  </main>`;

const viewport = root.querySelector<HTMLElement>(".viewport")!;
const probe = root.querySelector<HTMLElement>(".probe")!;
const compass = root.querySelector<HTMLButtonElement>(".compass")!;
const scaleBar = root.querySelector<HTMLElement>(".scalebar__bar")!;
const scaleLabel = root.querySelector<HTMLElement>(".scalebar__label")!;

const store = new Store<ViewState>({
  playhead: first.pass,
  playing: false,
  speed: 1,
  layers: DEFAULT_LAYERS,
  mode: "3d",
});

function setLayer(id: LayerId, setting: LayerSetting): void {
  store.update((state) => ({ ...state, layers: { ...state.layers, [id]: setting } }));
}

function jumpTo(time: number, position: Position | null): void {
  store.update((state) => ({ ...state, playing: false, playhead: clampTime(time) }));
  if (position) focus(position, 9000);
}

const sidebar = new Sidebar(incident, findings, DEFAULT_LAYERS, {
  onLayer: setLayer,
  onClaim: (check) => jumpTo(check.claim.time, check.claim.position ?? findings.firstSeenAt),
  onPlace: (exposure) => jumpTo(steps[exposure.burnedStep ?? exposure.closestStep]!.pass, exposure.place.position),
});
const timeline = new Timeline(incident, findings, {
  onScrub: (time) => store.update((state) => ({ ...state, playing: false, playhead: clampTime(time) })),
  onTogglePlay: () =>
    store.update((state) => ({
      ...state,
      playing: !state.playing,
      playhead: !state.playing && state.playhead >= timeline.end ? timeline.start : state.playhead,
    })),
  onSpeed: (speed) => store.update((state) => ({ ...state, speed })),
  onStep: (direction) =>
    store.update((state) => ({ ...state, playing: false, playhead: neighbourPass(state.playhead, direction) })),
  onEvent: (event: KeyEvent) => jumpTo(event.time, event.position),
});
root.append(sidebar.element, timeline.element);

function clampTime(time: number): number {
  return Math.min(Math.max(time, timeline.start), timeline.end);
}

function neighbourPass(time: number, direction: -1 | 1): number {
  const passes = steps.map((step) => step.pass);
  const found =
    direction > 0 ? passes.find((pass) => pass > time + 1000) : passes.findLast((pass) => pass < time - 1000);
  return found ?? (direction > 0 ? timeline.end : timeline.start);
}

// Scene ----------------------------------------------------------------------

const shading = createShading(field.min);
const terrainLayers = createTerrainLayers();
const shadeRelief = { value: 1.2 };
const stage = new Stage(viewport, field, shading);
const placeholder: Texture = new DataTexture(new Uint8Array([214, 200, 170, 255]), 1, 1, RGBAFormat, UnsignedByteType);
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
root.querySelector(".stage")!.append(labels.element);
stage.onResize((width, height) => fire.setResolution(width, height));

/** The imagery arrives in the background; until then the stylised ground stands alone. */
let imageryReady = false;
imageryTexture(incident.bbox, new AbortController().signal)
  .then((texture) => {
    const uniform = terrain.material.uniforms.uImagery;
    if (uniform) uniform.value = texture;
    imageryReady = true;
    applyLayers(store.get().layers);
  })
  .catch((error: unknown) => {
    console.warn("Sentinel-2 imagery unavailable; showing stylised terrain only.", error);
  });

// Labels ---------------------------------------------------------------------

const NOISY_LANDMARK = /debris|spillway|\d{2}-\d{3}|diversion|basin|snowmaking/i;
/** Places further than this from the final outline are context, not evidence. */
const LABEL_RADIUS_M = 7000;
const MIN_PEAK_M = 1500;

function placeLabels(): LabelSpec[] {
  const specs: LabelSpec[] = [];
  const outline = last.perimeter;
  for (const place of incident.places) {
    if (!frame.contains(place.position)) continue;
    if (distanceToPolygons(frame, outline, place.position) > LABEL_RADIUS_M) continue;
    if (place.kind === "landmark" && NOISY_LANDMARK.test(place.name)) continue;
    if (place.kind === "peak" && (place.elevation === null || place.elevation < MIN_PEAK_M || /^\d+$/.test(place.name)))
      continue;
    const meta =
      place.elevation === null
        ? ""
        : `<span class="tag__meta">${Math.round(place.elevation).toLocaleString("en-US")} m</span>`;
    const mark = place.kind === "peak" ? "▲" : place.kind === "water" ? "" : "●";
    const priority = {
      landmark: /observatory/i.test(place.name) ? 90 : 52,
      water: 60,
      town: 56,
      peak: 30 + (place.elevation ?? 0) / 150,
    }[place.kind];
    specs.push({
      id: `place:${place.name}`,
      kind: place.kind,
      position: place.position,
      priority,
      html: `${mark ? `<span class="tag__mark">${mark}</span>` : ""}<span class="tag__name">${place.name}</span>${meta}`,
      lift: 6,
    });
  }
  return specs;
}

function eventLabels(): LabelSpec[] {
  const specs: LabelSpec[] = [];
  const start = incident.claims.find((claim) => claim.id === "reported-start");
  if (start?.position) {
    specs.push({
      id: "claim:start",
      kind: "claim",
      position: start.position,
      priority: 100,
      html: `<span class="tag__name">Reported start</span><span class="tag__meta mono">${describe(start.time)}</span>`,
      lift: 10,
    });
  }
  if (findings.firstSeenAt) {
    specs.push({
      id: "event:first-seen",
      kind: "event",
      position: findings.firstSeenAt,
      priority: 99,
      html: `<span class="tag__name">First seen from orbit</span><span class="tag__meta mono">≈ ${describe(first.pass)}</span>`,
      lift: 10,
    });
  }
  return specs;
}

labels.set(["peak", "town", "landmark", "water"], placeLabels());
labels.set(["claim", "event"], eventLabels());

let frontStep = Number.NaN;
function updateFrontLabel(step: number): void {
  if (step === frontStep) return;
  frontStep = step;
  const current = steps[step];
  const where = current ? centroid(current.detections) : null;
  if (!current || !where || current.detections.length < 3) {
    labels.set(["front"], []);
    return;
  }
  labels.set(
    ["front"],
    [
      {
        id: "front",
        kind: "front",
        position: where,
        priority: 98,
        html: `<span class="tag__name">${formatMoment(current.pass, timeZone)} pass</span><span class="tag__meta">+${formatAcres(findings.growthKm2[step] ?? 0)} · ${current.detections.length} pixels</span>`,
        lift: 40,
      },
    ],
  );
}

// Camera ---------------------------------------------------------------------

function focus(position: Position, distance: number): void {
  stage.look(stage.worldOf(position), stage.bearing, stage.mode === "2d" ? 0.0001 : 0.95, distance, 1400);
}

function fitFire(durationMs: number): void {
  stage.look(stage.worldOf(centre), 12, stage.mode === "2d" ? 0.0001 : 1.0, 46_000, durationMs);
}

// Open close on the ignition, where the trees and relief read, and let the fire grow from there.
const opening = findings.firstSeenAt ?? centre;
stage.look(stage.worldOf(centre), -10, 0.4, 95_000);
stage.look(stage.worldOf(opening), 20, 1.12, 16_000, REDUCED_MOTION ? 0 : 2800);

compass.addEventListener("click", () => {
  stage.look(stage.controls.target.clone(), 0, stage.controls.getPolarAngle(), stage.distance, 700);
});
root.querySelector("[data-fit]")!.addEventListener("click", () => fitFire(1200));
for (const button of root.querySelectorAll<HTMLButtonElement>("[data-mode]")) {
  button.addEventListener("click", () => {
    const mode = button.dataset.mode === "2d" ? "2d" : "3d";
    store.update((state) => ({ ...state, mode }));
  });
}

// Probe ----------------------------------------------------------------------

let pointer: { x: number; y: number } | null = null;
viewport.addEventListener("pointermove", (event) => {
  pointer = event.buttons === 0 ? { x: event.clientX, y: event.clientY } : null;
});
viewport.addEventListener("pointerleave", () => (pointer = null));
viewport.addEventListener("pointerdown", () => (pointer = null));

function burnSentence(u: number, v: number, playStep: number): string {
  const step = arrivalAt(arrival, u, v);
  if (step === NEVER) return `<span class="probe__safe">Never inside a satellite outline</span>`;
  const seen = steps[step]!;
  const before = steps[step - 1];
  const window = before
    ? `between ${formatMoment(before.pass, timeZone)} and ${formatMoment(seen.pass, timeZone)}`
    : `before ${formatMoment(seen.pass, timeZone)}`;
  const state = step <= playStep ? "Burned" : "Will burn";
  return `<span class="probe__burn">${state} ${window}</span>`;
}

/** The outcome, whatever the playhead says: Sentinel-2 after the fire. */
function severitySentence(position: Position): string {
  const value = burnSeverity.at(position);
  const entry = severityClass(value);
  if (!entry) return `<span class="probe__line">Burn severity unknown (masked in a scene)</span>`;
  return `<span class="probe__line">Burn severity: ${entry.name.toLowerCase()} · dNBR ${value.toFixed(2)}</span>`;
}

function updateProbe(): void {
  if (!pointer) {
    probe.hidden = true;
    terrainLayers.probe.value.w = 0;
    return;
  }
  const ground = stage.pick(pointer.x, pointer.y);
  if (!ground) {
    probe.hidden = true;
    terrainLayers.probe.value.w = 0;
    return;
  }
  const { slope, aspect } = field.slopeAt(ground.u, ground.v);
  const elevation = field.atUv(ground.u, ground.v);
  const start = incident.claims.find((claim) => claim.id === "reported-start")?.position;
  const rect = viewport.getBoundingClientRect();
  probe.innerHTML = `
    <span class="probe__line mono">${Math.round(elevation).toLocaleString("en-US")} m · ${Math.round(slope)}° slope · ${compassPoint(aspect)}-facing</span>
    ${burnSentence(ground.u, ground.v, shading.playStep.value)}
    ${severitySentence(ground.position)}
    ${start ? `<span class="probe__line">${formatDistance(frame.distance(ground.position, start))} from the reported start</span>` : ""}`;
  probe.hidden = false;
  probe.style.transform = `translate(${pointer.x - rect.left + 16}px, ${pointer.y - rect.top + 14}px)`;
  terrainLayers.probe.value.set(ground.world.x, ground.world.z, Math.max(60, stage.distance / 160), 1);
}

// Rendering ------------------------------------------------------------------

const sunVector = new Vector3();
function applySun(time: number, real: boolean): void {
  const { azimuth, altitude } = real ? sunPosition(time, centre) : STUDIO_SUN;
  const az = (azimuth * Math.PI) / 180;
  const alt = (Math.max(altitude, -6) * Math.PI) / 180;
  sunVector.set(Math.sin(az) * Math.cos(alt), Math.sin(alt), -Math.cos(az) * Math.cos(alt));
  // Below the horizon the sun only lifts the sky a little; keep the scene readable at night.
  const day = Math.min(Math.max((altitude + 4) / 14, 0), 1);
  shading.sunDirection.value.copy(sunVector.y < 0.05 ? sunVector.setY(0.05).normalize() : sunVector);
  shading.sunColour.value
    .setRGB(1, 0.62 + 0.32 * Math.min(1, altitude / 25), 0.42 + 0.42 * Math.min(1, altitude / 30))
    .multiplyScalar(day);
  shading.skyColour.value
    .setRGB(0.6 + 0.2 * day, 0.66 + 0.18 * day, 0.82 + 0.04 * day)
    .multiplyScalar(0.62 + 0.38 * day);
  shading.groundColour.value.setRGB(0.66, 0.58, 0.48).multiplyScalar(0.55 + 0.45 * day);
}

function applyLayers(layers: LayerSettings): void {
  const amount = (id: LayerId): number => (layers[id].on ? layers[id].amount : 0);
  stage.setRelief(Math.max(layers.relief.on ? layers.relief.amount : 0, 0.0001));
  shadeRelief.value = Math.max(1, stage.relief);
  terrainLayers.imagery.value = imageryReady ? amount("imagery") : 0;
  terrainLayers.burn.value = amount("burn");
  terrainLayers.severity.value = amount("severity");
  terrainLayers.spread.value = amount("spread");
  terrainLayers.roads.value = amount("roads");
  terrainLayers.contours.value = amount("contours");
  terrainLayers.hotspots.value = amount("hotspots");
  fire.fireLineVisible = layers.fireline.on;
  wind.opacity = amount("wind");
  labels.element.hidden = !layers.labels.on;
}

let lastWeatherHour = Number.NaN;
function render(state: ViewState, previous: ViewState | undefined): void {
  const playStep = stepAt(steps, state.playhead);
  shading.playStep.value = playStep;
  fire.update();
  updateFrontLabel(Math.floor(playStep));
  timeline.render(state.playhead, state.playing, state.speed);
  const hour = Math.floor(state.playhead / HOUR_MS);
  if (hour !== lastWeatherHour) {
    lastWeatherHour = hour;
    sidebar.renderWeather(state.playhead);
  }
  applySun(state.playhead, state.layers.sun.on);
  if (state.layers !== previous?.layers) applyLayers(state.layers);
  if (state.mode !== previous?.mode) {
    stage.setMode(state.mode);
    for (const button of root!.querySelectorAll<HTMLButtonElement>("[data-mode]")) {
      button.setAttribute("aria-pressed", String(button.dataset.mode === state.mode));
    }
  }
}

render(store.get(), undefined);
store.subscribe(render);

let probeQueued = false;
stage.onFrame((deltaS) => {
  const state = store.get();
  if (state.playing) {
    const next = state.playhead + deltaS * PLAYBACK_HOURS_PER_S * state.speed * HOUR_MS;
    store.update((s) => ({ ...s, playhead: Math.min(next, timeline.end), playing: next < timeline.end }));
  }
  // Trees vanish as 2D flattens the relief, and grow when far away so groves still read.
  const flatness = Math.min(1, shading.exaggeration.value / Math.max(stage.relief, 0.0001));
  forest.size.value = Math.min(Math.max(stage.distance / 7000, 1), 4) * (state.layers.trees.on ? flatness : 0);
  forest.visible = forest.size.value > 0.01;
  wind.update(deltaS, state.playhead);
  labels.update();
  if (!probeQueued) {
    probeQueued = true;
    queueMicrotask(() => {
      probeQueued = false;
      updateProbe();
    });
  }
  compass.style.setProperty("--bearing", `${-stage.bearing}deg`);
  updateScale();
});

const NICE = [100, 200, 500, 1000, 2000, 5000, 10_000, 20_000];
function updateScale(): void {
  const metresPerPixel = stage.distance / stage.pixelsPerMetre;
  const metres = NICE.findLast((m) => m / metresPerPixel <= 110) ?? NICE[0]!;
  scaleBar.style.width = `${metres / metresPerPixel}px`;
  scaleLabel.textContent = metres >= 1000 ? `${metres / 1000} km` : `${metres} m`;
}

window.addEventListener("keydown", (event) => {
  if (event.target instanceof HTMLInputElement || event.target instanceof HTMLButtonElement) return;
  if (event.key === " ") {
    event.preventDefault();
    store.update((state) => ({ ...state, playing: !state.playing }));
  } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    const direction = event.key === "ArrowLeft" ? -1 : 1;
    store.update((state) => ({ ...state, playing: false, playhead: neighbourPass(state.playhead, direction) }));
  }
});

if (import.meta.env.DEV) Object.assign(window, { plumb: { stage, store, plan, findings, incident } });
console.info(`Bobcat Fire: ${plan.count.toLocaleString()} trees, ${steps.length} passes, centre ${centre.join(", ")}`);
