import type { IncidentFile } from "../data.ts";
import { compassPoint } from "../heightfield.ts";
import {
  formatAcres,
  formatDistance,
  PIXEL_M,
  type ClaimCheck,
  type Exposure,
  type Findings,
  type SeverityFindings,
} from "../findings.ts";
import { SEVERITY_CLASSES, type SeverityClassInfo } from "../severity.ts";
import { formatMoment, weatherAt, zoneName } from "../time.ts";

export const LAYER_IDS = [
  "relief",
  "imagery",
  "trees",
  "burn",
  "severity",
  "spread",
  "hotspots",
  "fireline",
  "wind",
  "roads",
  "contours",
  "labels",
  "sun",
] as const;
export type LayerId = (typeof LAYER_IDS)[number];

export interface LayerSetting {
  readonly on: boolean;
  /** 0‥1, or for relief 0‥2 (vertical exaggeration). */
  readonly amount: number;
}

export type LayerSettings = Readonly<Record<LayerId, LayerSetting>>;

interface LayerDefinition {
  readonly id: LayerId;
  readonly name: string;
  readonly source: string;
  readonly swatch: string;
  /** Slider range; layers without one are on/off only. */
  readonly max?: number;
}

function layersFor(incident: IncidentFile): readonly LayerDefinition[] {
  const day = (time: number): string =>
    new Date(time).toLocaleDateString("en-GB", { day: "numeric", month: "short", timeZone: incident.timeZone });
  const span = (times: readonly number[]): string => {
    const from = day(Math.min(...times));
    const to = day(Math.max(...times));
    return from === to ? from : `${from}–${to}`;
  };
  const { before, after } = incident.burnSeverity;
  return [
    { id: "relief", name: "Relief (3D)", source: "Terrain tiles, 40 m", swatch: "relief", max: 2 },
    { id: "imagery", name: "Aerial imagery", source: "Sentinel-2, 2016", swatch: "imagery", max: 1 },
    { id: "trees", name: "Trees", source: "Stylised from slope and height", swatch: "trees" },
    { id: "burn", name: "Burn scar", source: "FEDS perimeters", swatch: "burn", max: 1 },
    {
      id: "severity",
      name: "Burn severity (dNBR)",
      source: `Sentinel-2, ${span(before)} → ${span(after)}`,
      swatch: "severity",
      max: 1,
    },
    { id: "spread", name: "Spread and embers", source: "Daily lines, next-pass hatching", swatch: "spread", max: 1 },
    { id: "hotspots", name: "Hot spots", source: "VIIRS 375 m pixels", swatch: "hotspots", max: 1 },
    { id: "fireline", name: "Active fire line", source: "FEDS fire line", swatch: "fireline" },
    { id: "wind", name: "Wind", source: "ERA5 reanalysis", swatch: "wind", max: 1 },
    { id: "roads", name: "Roads, trails, water", source: "OpenStreetMap", swatch: "roads", max: 1 },
    { id: "contours", name: "Contours", source: "100 m interval", swatch: "contours", max: 1 },
    { id: "labels", name: "Labels", source: "Peaks, places, events", swatch: "labels" },
    { id: "sun", name: "Sun at playhead", source: "Real light, day and night", swatch: "sun" },
  ];
}

export const DEFAULT_LAYERS: LayerSettings = {
  relief: { on: true, amount: 1.2 },
  imagery: { on: true, amount: 0.2 },
  trees: { on: true, amount: 1 },
  burn: { on: true, amount: 0.92 },
  severity: { on: false, amount: 0.85 },
  spread: { on: true, amount: 1 },
  hotspots: { on: true, amount: 1 },
  fireline: { on: true, amount: 1 },
  wind: { on: true, amount: 0.55 },
  roads: { on: true, amount: 0.85 },
  contours: { on: true, amount: 0.35 },
  labels: { on: true, amount: 1 },
  sun: { on: false, amount: 1 },
};

export type SidebarTab = "layers" | "claims" | "places" | "sources";

export interface SidebarHandlers {
  readonly onLayer: (id: LayerId, setting: LayerSetting) => void;
  readonly onClaim: (check: ClaimCheck) => void;
  readonly onPlace: (exposure: Exposure) => void;
}

const VERDICT_LABEL = {
  consistent: "Holds",
  strained: "Strained",
  inconsistent: "Breaks",
  unverifiable: "Can't test",
} as const;

/** "Unburned", or "Moderate-high severity". */
function severityLabel(entry: SeverityClassInfo): string {
  return entry.id === "unburned" ? entry.name : `${entry.name} severity`;
}

function swatchStyle(entry: SeverityClassInfo): string {
  return `background: rgb(${entry.colour.join(" ")})`;
}

function escape(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** Right-hand panel: tabs over layers, claims, places and sources, then live readouts. */
export class Sidebar {
  readonly element = document.createElement("aside");
  private readonly weather: HTMLElement;
  private readonly layerRows = new Map<
    LayerId,
    { checkbox: HTMLInputElement; slider: HTMLInputElement | null; value: HTMLElement | null }
  >();

  constructor(
    private readonly incident: IncidentFile,
    private readonly findings: Findings,
    layers: LayerSettings,
    private readonly handlers: SidebarHandlers,
  ) {
    this.element.className = "sidebar";
    this.element.setAttribute("aria-label", "Incident panel");
    const tz = zoneName(incident.steps[0]!.pass, incident.timeZone);
    const first = incident.steps[0]!;
    const last = incident.steps.at(-1)!;
    const official = incident.claims.find((claim) => claim.id === "final-size");
    const reported = incident.claims.find((claim) => claim.id === "reported-start");

    this.element.innerHTML = `
      <div class="tabs" role="tablist">
        ${(["layers", "claims", "places", "sources"] as const)
          .map(
            (tab, i) =>
              `<button role="tab" class="tab" id="tab-${tab}" aria-controls="panel-${tab}" aria-selected="${i === 0}" data-tab="${tab}">${tab[0]!.toUpperCase()}${tab.slice(1)}</button>`,
          )
          .join("")}
      </div>
      <div class="sidebar__scroll">
        <section class="panel" role="tabpanel" id="panel-layers" aria-labelledby="tab-layers"></section>
        <section class="panel" role="tabpanel" id="panel-claims" aria-labelledby="tab-claims" hidden></section>
        <section class="panel" role="tabpanel" id="panel-places" aria-labelledby="tab-places" hidden></section>
        <section class="panel" role="tabpanel" id="panel-sources" aria-labelledby="tab-sources" hidden></section>
      </div>
      <section class="card" aria-label="Incident overview">
        <h2 class="card__title">Incident</h2>
        <dl class="facts">
          <dt>Reported start</dt><dd>${reported ? `${formatMoment(reported.time, incident.timeZone)} ${tz}` : "—"}</dd>
          <dt>First seen from orbit</dt><dd>≈ ${formatMoment(first.pass, incident.timeZone)} ${tz}</dd>
          <dt>Satellite passes</dt><dd>${incident.steps.length}, to ${formatMoment(last.pass, incident.timeZone)}</dd>
          <dt>Satellite outline</dt><dd>${formatAcres(last.areaKm2)}</dd>
          <dt>Official final size</dt><dd>${official?.areaKm2 ? formatAcres(official.areaKm2) : "—"}</dd>
        </dl>
      </section>
      <section class="card card--weather" aria-label="Weather at the playhead">
        <h2 class="card__title">Weather at the fire <span class="card__note">ERA5, hourly</span></h2>
        <div class="weather"></div>
      </section>`;

    this.weather = this.element.querySelector(".weather")!;
    this.renderLayers(layers);
    this.renderClaims(findings.checks, findings.severity);
    this.renderPlaces(findings.exposures);
    this.renderSources();
    this.bindTabs();
  }

  private bindTabs(): void {
    const tabs = [...this.element.querySelectorAll<HTMLButtonElement>("[data-tab]")];
    const select = (tab: HTMLButtonElement): void => {
      for (const other of tabs) {
        const selected = other === tab;
        other.setAttribute("aria-selected", String(selected));
        other.tabIndex = selected ? 0 : -1;
        this.element.querySelector<HTMLElement>(`#panel-${other.dataset.tab}`)!.hidden = !selected;
      }
    };
    tabs.forEach((tab, i) => {
      tab.tabIndex = i === 0 ? 0 : -1;
      tab.addEventListener("click", () => select(tab));
      tab.addEventListener("keydown", (event) => {
        if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
        const next = tabs[(i + (event.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length]!;
        select(next);
        next.focus();
      });
    });
  }

  private renderLayers(settings: LayerSettings): void {
    const panel = this.element.querySelector("#panel-layers")!;
    for (const layer of layersFor(this.incident)) {
      const setting = settings[layer.id];
      const row = document.createElement("div");
      row.className = "layer";
      const percent = (amount: number): string => `${Math.round(amount * 100)}%`;
      row.innerHTML = `
        <label class="layer__toggle">
          <input type="checkbox" ${setting.on ? "checked" : ""} />
          <span class="swatch swatch--${layer.swatch}" aria-hidden="true"></span>
          <span class="layer__text"><span class="layer__name">${layer.name}</span><span class="layer__source" title="${layer.source}">${layer.source}</span></span>
        </label>
        ${
          layer.max === undefined
            ? ""
            : `<input class="layer__slider" type="range" min="0" max="${layer.max * 100}" step="5" value="${Math.round(setting.amount * 100)}" aria-label="${layer.name} ${layer.id === "relief" ? "exaggeration" : "opacity"}" />
               <span class="layer__value mono">${percent(setting.amount)}</span>`
        }`;
      const checkbox = row.querySelector<HTMLInputElement>("input[type=checkbox]")!;
      const slider = row.querySelector<HTMLInputElement>(".layer__slider");
      const value = row.querySelector<HTMLElement>(".layer__value");
      const emit = (): void => {
        const amount = slider ? Number(slider.value) / 100 : setting.amount;
        if (value) value.textContent = percent(amount);
        row.classList.toggle("is-off", !checkbox.checked);
        this.handlers.onLayer(layer.id, { on: checkbox.checked, amount });
      };
      if (layer.id === "severity") {
        const legend = document.createElement("ul");
        legend.className = "legend";
        legend.setAttribute("aria-label", "USGS dNBR severity classes");
        legend.innerHTML = SEVERITY_CLASSES.map(
          (entry) =>
            `<li><span class="legend__swatch" style="${swatchStyle(entry)}" aria-hidden="true"></span>${entry.name}${entry.id === "unburned" ? " <small>(inside outline)</small>" : ""}</li>`,
        ).join("");
        row.append(legend);
      }
      checkbox.addEventListener("change", emit);
      slider?.addEventListener("input", emit);
      row.classList.toggle("is-off", !setting.on);
      this.layerRows.set(layer.id, { checkbox, slider, value });
      panel.append(row);
    }
  }

  /** Reflects layer changes made elsewhere, such as the 2D/3D switch. */
  syncLayer(id: LayerId, setting: LayerSetting): void {
    const row = this.layerRows.get(id);
    if (!row) return;
    row.checkbox.checked = setting.on;
    if (row.slider) row.slider.value = String(Math.round(setting.amount * 100));
    if (row.value) row.value.textContent = `${Math.round(setting.amount * 100)}%`;
  }

  private renderClaims(checks: readonly ClaimCheck[], severity: SeverityFindings): void {
    const panel = this.element.querySelector("#panel-claims")!;
    panel.innerHTML = `<p class="panel__intro">What was said, tested against what the satellites saw. A claim that holds is not proven, only not contradicted.</p>`;
    const { outline, gapKm2 } = severity;
    const islandsKm2 = outline.unburnedKm2 - outline.edgeUnburnedKm2;
    const percent = (part: number, whole: number): string => `${Math.round((part / whole) * 100)}%`;
    const insight = document.createElement("article");
    insight.className = "insight";
    insight.innerHTML = `
      <h3 class="insight__title">Ground check: unburned inside the outline</h3>
      <p class="insight__figure">Sentinel-2 dNBR finds <strong>${formatAcres(outline.unburnedKm2)}</strong> of the satellite outline unburned, ${percent(outline.unburnedKm2, outline.insideKm2)} of it.</p>
      <ul class="insight__split">
        <li><strong>${formatAcres(outline.edgeUnburnedKm2)}</strong> lie within one ${PIXEL_M} m pixel of the edge, where coarse pixels overshoot${
          gapKm2 !== null && gapKm2 > 0
            ? `: ${percent(outline.edgeUnburnedKm2, gapKm2)} of the gap of ${formatAcres(gapKm2)} to the official size.`
            : "."
        }</li>
        <li><strong>${formatAcres(islandsKm2)}</strong> are islands further in. A ground perimeter encloses those too, so official acreage counts them as well.</li>
      </ul>
      <p class="insight__note">dNBR sees 20 m pixels, so it resolves islands the 375 m outline swallows. Below dNBR 0.1, lightly scorched understorey under intact canopy can also read as unburned.${
        outline.noDataKm2 > 0.01
          ? ` ${formatAcres(outline.noDataKm2)} of the outline was masked and is not counted.`
          : ""
      }</p>`;
    panel.append(insight);
    for (const check of checks) {
      const item = document.createElement("article");
      item.className = `claim claim--${check.verdict}`;
      item.innerHTML = `
        <button class="claim__head">
          <span class="verdict verdict--${check.verdict}">${VERDICT_LABEL[check.verdict]}</span>
          <span class="claim__time mono">${formatMoment(check.claim.time, this.incident.timeZone)}</span>
        </button>
        <p class="claim__text">“${escape(check.claim.text)}”</p>
        <p class="claim__finding">${escape(check.finding)}</p>
        <a class="claim__source" href="${escape(check.claim.source.url)}" target="_blank" rel="noreferrer">${escape(check.claim.source.name)}</a>`;
      item.querySelector("button")!.addEventListener("click", () => this.handlers.onClaim(check));
      panel.append(item);
    }
  }

  private renderPlaces(exposures: readonly Exposure[]): void {
    const panel = this.element.querySelector("#panel-places")!;
    panel.innerHTML = `<p class="panel__intro">Named places within 3 km of the final edge: when the fire reached them, or how close it came, and how badly the ground there burned.</p>`;
    const observatory = this.findings.severity.observatory;
    if (observatory) {
      const claimed = this.incident.claims.find((claim) => claim.id === "observatory-500ft")?.distanceM ?? undefined;
      const insight = document.createElement("article");
      insight.className = "insight";
      const nearest = observatory.nearestBurntM;
      const where =
        nearest === null
          ? "No ground within 2 km of it reads as burnt."
          : nearest < 1
            ? "The ground under it reads as burnt."
            : `Ground that dNBR calls burnt starts ${formatDistance(nearest)} away${
                claimed === undefined
                  ? "."
                  : `, ${nearest <= claimed ? "inside" : "beyond"} the ${formatDistance(claimed)} (500 ft) in the claim.`
              }`;
      insight.innerHTML = `
        <h3 class="insight__title">Mount Wilson Observatory, after the fire</h3>
        <p class="insight__figure">${
          observatory.severity
            ? `<span class="legend__swatch" style="${swatchStyle(observatory.severity)}" aria-hidden="true"></span><strong>${severityLabel(observatory.severity)}</strong> at the observatory (dNBR ${observatory.dnbr.toFixed(2)}).`
            : "The scenes are masked at the observatory."
        } ${where}</p>
        <p class="insight__note">One 40 m cell, averaged from 20 m Sentinel-2 pixels. Domes, roofs and paving have little plant cover to lose, so they read low whatever happened around them.</p>`;
      panel.append(insight);
    }
    const list = document.createElement("ol");
    list.className = "places";
    for (const exposure of exposures) {
      const step = this.incident.steps[exposure.burnedStep ?? exposure.closestStep]!;
      const item = document.createElement("li");
      item.innerHTML = `
        <button class="place">
          <span class="place__name">${escape(exposure.place.name)}</span>
          <span class="place__status ${exposure.burnedStep === null ? "" : "place__status--burned"}">${
            exposure.burnedStep === null ? `${formatDistance(exposure.closestM)} away at closest` : "Inside the outline"
          }</span>
          <span class="place__time mono">${formatMoment(step.pass, this.incident.timeZone)}</span>
          ${
            exposure.severity
              ? `<span class="place__severity"><span class="legend__swatch" style="${swatchStyle(exposure.severity)}" aria-hidden="true"></span>${severityLabel(exposure.severity)} <span class="mono">dNBR ${exposure.dnbr.toFixed(2)}</span></span>`
              : `<span class="place__severity">Severity unknown (masked)</span>`
          }
        </button>`;
      item.querySelector("button")!.addEventListener("click", () => this.handlers.onPlace(exposure));
      list.append(item);
    }
    panel.append(list);
  }

  private renderSources(): void {
    const panel = this.element.querySelector("#panel-sources")!;
    panel.innerHTML = `
      <p class="panel__intro">Every layer comes from an open source, snapshotted so anyone can reproduce these findings.</p>
      <ul class="sources">${this.incident.sources
        .map(
          (source) =>
            `<li><a href="${escape(source.url)}" target="_blank" rel="noreferrer">${escape(source.name)}</a><span>${escape(source.licence ?? "")}</span></li>`,
        )
        .join("")}</ul>
      <h3 class="panel__heading">Method notes</h3>
      <ul class="notes">
        <li>FEDS groups detections into local solar half-days. Pass times here are estimated to about ±1 hour.</li>
        <li>Where and when ground burned between two passes is unknown. The hatched area is what the next pass will show.</li>
        <li>Satellite outlines run large: each 375 m pixel along the edge counts as burnt.</li>
        <li>Burn severity is dNBR from Sentinel-2 B08 and B12 at 20 m, averaged onto the 40 m terrain grid and binned with the USGS thresholds. Each pixel uses the clear pass nearest the fire on each side; where cloud forced an earlier or later pass, a faint straight-edged step can show. Cloud, cloud shadow, water and snow are left out. Late-October sun is lower than early-September sun, so deep north-facing shade can nudge dNBR up a little.</li>
        <li>Trees are drawn from slope, aspect and height, not from a survey.</li>
      </ul>`;
  }

  renderWeather(time: number): void {
    const reading = weatherAt(this.incident.weather, time);
    const direction = compassPoint(reading.windFrom);
    this.weather.innerHTML = `
      <div class="reading"><span class="reading__label">Wind</span><span class="reading__value">${reading.windMs.toFixed(1)} <small>m/s</small></span><span class="reading__note">from ${direction} <span class="arrow" style="--bearing:${reading.windFrom + 180}deg" aria-hidden="true">↑</span></span></div>
      <div class="reading"><span class="reading__label">Gusts</span><span class="reading__value">${reading.gustMs.toFixed(1)} <small>m/s</small></span></div>
      <div class="reading"><span class="reading__label">Temp</span><span class="reading__value">${Math.round(reading.temperatureC)} <small>°C</small></span></div>
      <div class="reading"><span class="reading__label">Humidity</span><span class="reading__value">${Math.round(reading.humidityPct)} <small>%</small></span></div>`;
  }
}
