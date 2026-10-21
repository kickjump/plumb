import type { Analysis } from "../analysis.ts";
import type { CaseFile } from "../case.ts";
import { clock, escapeHtml, metres } from "../format.ts";
import type { LngLat } from "../geo.ts";
import type { Selection } from "../store.ts";

export type EvidenceKind = "sighting" | "sound" | "shadow" | "crowd";

interface EvidenceHandlers {
  readonly onToggle: (kind: EvidenceKind, id: string) => void;
  readonly onFocus: (position: LngLat, sightingId?: string) => void;
  readonly onCrowd: (people: number) => void;
}

const KIND_LABEL = { call: "Call log", cctv: "CCTV", social: "Social", statement: "Statement" } as const;

/** Left rail: the case header and every piece of evidence, each switchable on and off. */
export class EvidencePanel {
  readonly element = document.createElement("aside");
  private readonly groups: HTMLElement;
  private readonly crowdSlider: HTMLInputElement;
  private readonly crowdReadout: HTMLElement;
  private readonly crowdItem: HTMLElement;

  constructor(file: CaseFile, handlers: EvidenceHandlers) {
    this.element.className = "evidence panel";
    this.element.setAttribute("aria-label", "Evidence");
    this.element.innerHTML = `
      <header class="case">
        <p class="case__meta mono">Case ${escapeHtml(file.id)} · ${escapeHtml(file.place)} · ${escapeHtml(file.dateLabel)}</p>
        <h1 class="case__title">${escapeHtml(file.title)}</h1>
        <p class="case__disclaimer">${escapeHtml(file.disclaimer)}</p>
      </header>
      <div class="evidence__scroll">
        <div class="evidence__groups"></div>
        <section class="group">
          <h2 class="label">Crowd</h2>
          <div class="item item--crowd" data-kind="crowd">
            <button class="item__toggle" type="button" data-toggle="crowd" data-id="${escapeHtml(file.crowd.id)}"></button>
            <div class="item__body">
              <span class="item__title">${escapeHtml(file.crowd.title)}</span>
              <span class="item__source">${escapeHtml(file.crowd.source)}</span>
              <label class="crowd">
                <span class="visually-hidden">People in the market</span>
                <input type="range" min="0" max="80000" step="500" value="${file.crowd.people}" />
              </label>
              <span class="item__meta mono crowd__readout"></span>
            </div>
          </div>
        </section>
      </div>`;
    this.groups = this.element.querySelector(".evidence__groups")!;
    this.crowdSlider = this.element.querySelector(".crowd input")!;
    this.crowdReadout = this.element.querySelector(".crowd__readout")!;
    this.crowdItem = this.element.querySelector(".item--crowd")!;

    this.crowdSlider.addEventListener("input", () => handlers.onCrowd(Number(this.crowdSlider.value)));
    this.element.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      const toggle = target.closest<HTMLElement>("[data-toggle]");
      if (toggle) {
        handlers.onToggle(toggle.dataset.toggle as EvidenceKind, toggle.dataset.id ?? "");
        return;
      }
      const focus = target.closest<HTMLElement>("[data-focus]");
      if (focus) {
        const [lng, lat] = (focus.dataset.focus ?? "").split(",").map(Number);
        if (lng !== undefined && lat !== undefined) handlers.onFocus([lng, lat], focus.dataset.sighting);
      }
    });
  }

  render(file: CaseFile, analysis: Analysis, selection: Selection | null): void {
    const selectedSighting = selection?.kind === "sighting" ? selection.id : undefined;
    const offset = file.utcOffsetMinutes;

    const sightings = file.sightings
      .map(
        (s) => `
        <li class="item ${s.included ? "" : "is-off"} ${s.id === selectedSighting ? "is-selected" : ""}" data-kind="${s.kind}">
          ${toggle("sighting", s.id, s.included, s.title)}
          <button class="item__body" type="button" data-focus="${s.position.join(",")}" data-sighting="${s.id}">
            <span class="item__kicker mono">${clock(s.time, offset)} · ${KIND_LABEL[s.kind]}</span>
            <span class="item__title">${escapeHtml(s.title)}</span>
            <span class="item__source">${escapeHtml(s.source)}</span>
          </button>
        </li>`,
      )
      .join("");

    const sounds = file.sounds
      .map((clip) => {
        const result = analysis.sounds.find((s) => s.clip.id === clip.id);
        const meta = result
          ? `${clip.delayS.toFixed(2)} s → ${metres(result.range.radius)} ± ${Math.round(result.range.uncertainty)} m`
          : `${clip.delayS.toFixed(2)} s`;
        return `
        <li class="item ${clip.included ? "" : "is-off"}" data-kind="sound">
          ${toggle("sound", clip.id, clip.included, clip.title)}
          <button class="item__body" type="button" data-focus="${clip.position.join(",")}">
            <span class="item__kicker mono">Flash → bang</span>
            <span class="item__title">${escapeHtml(clip.title)}</span>
            <span class="item__source">${escapeHtml(clip.source)}</span>
            <span class="item__meta mono">${meta}</span>
          </button>
        </li>`;
      })
      .join("");

    const shadows = file.shadows
      .map((clip) => {
        const sighting = file.sightings.find((s) => s.id === clip.sightingId);
        return `
        <li class="item ${clip.included ? "" : "is-off"}" data-kind="shadow">
          ${toggle("shadow", clip.id, clip.included, clip.title)}
          <button class="item__body" type="button" ${sighting ? `data-focus="${sighting.position.join(",")}"` : ""}>
            <span class="item__kicker mono">Shadow bearing</span>
            <span class="item__title">${escapeHtml(clip.title)}</span>
            <span class="item__source">${escapeHtml(clip.source)}</span>
            <span class="item__meta mono">${clip.measuredBearing}° ± ${clip.toleranceDegrees}°</span>
          </button>
        </li>`;
      })
      .join("");

    this.groups.innerHTML = `
      <section class="group"><h2 class="label">Sightings <span class="count">${analysis.track.length}/${file.sightings.length}</span></h2><ul>${sightings}</ul></section>
      <section class="group"><h2 class="label">Sound</h2><ul>${sounds}</ul></section>
      <section class="group"><h2 class="label">Light</h2><ul>${shadows}</ul></section>`;

    const { crowd } = analysis;
    const toggleButton = this.crowdItem.querySelector<HTMLElement>(".item__toggle")!;
    toggleButton.setAttribute("aria-pressed", String(file.crowd.included));
    toggleButton.setAttribute("aria-label", `${file.crowd.included ? "Exclude" : "Include"} ${file.crowd.title}`);
    this.crowdItem.classList.toggle("is-off", !file.crowd.included);
    if (document.activeElement !== this.crowdSlider) this.crowdSlider.value = String(file.crowd.people);
    this.crowdSlider.disabled = !file.crowd.included;
    this.crowdReadout.textContent = `${file.crowd.people.toLocaleString("en-GB")} people · ${crowd.density.toFixed(2)}/m² · ${Math.round(crowd.speedFactor * 100)}% speed`;
  }
}

function toggle(kind: EvidenceKind, id: string, on: boolean, title: string): string {
  return `<button class="item__toggle" type="button" data-toggle="${kind}" data-id="${escapeHtml(id)}" aria-pressed="${on}" aria-label="${on ? "Exclude" : "Include"} ${escapeHtml(title)}"></button>`;
}
