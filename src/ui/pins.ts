import { Marker, type Map as MapLibreMap } from "maplibre-gl";
import type { Sighting, SoundClip } from "../case.ts";
import { clock, escapeHtml } from "../format.ts";
import type { LngLat } from "../geo.ts";
import { PIN_LIFT } from "./threads.ts";

const BOB_SVG = `<svg viewBox="0 0 20 28" aria-hidden="true"><path d="M10 1 L10 5 M4 5 H16 L10 27 Z" /></svg>`;

interface PinHandlers {
  readonly onMove: (id: string, position: LngLat) => void;
  readonly onSelect: (id: string) => void;
}

/** Draggable plumb-bob pins for sightings, hung above their ground point. */
export class Pins {
  private readonly markers = new Map<string, { marker: Marker; element: HTMLElement }>();
  private readonly cameras = new Map<string, Marker>();
  private suppressClickUntil = 0;

  constructor(
    private readonly map: MapLibreMap,
    private readonly handlers: PinHandlers,
  ) {}

  update(sightings: readonly Sighting[], utcOffsetMinutes: number, selectedId: string | undefined): void {
    for (const sighting of sightings) {
      let entry = this.markers.get(sighting.id);
      if (!entry) entry = this.create(sighting);
      const { marker, element } = entry;
      if (!marker.isDraggable() || !element.classList.contains("is-dragging")) {
        marker.setLngLat([sighting.position[0], sighting.position[1]]);
      }
      element.classList.toggle("is-excluded", !sighting.included);
      element.classList.toggle("is-selected", sighting.id === selectedId);
      element.dataset.kind = sighting.kind;
      const time = element.querySelector<HTMLElement>(".pin__time");
      if (time) time.textContent = clock(sighting.time, utcOffsetMinutes);
    }
  }

  /** Small camera markers for flash-to-bang witnesses. */
  updateCameras(clips: readonly SoundClip[]): void {
    for (const clip of clips) {
      let marker = this.cameras.get(clip.id);
      if (!marker) {
        const element = document.createElement("div");
        element.className = "camera";
        element.innerHTML = `<span class="camera__dot"></span><span class="camera__label">${escapeHtml(clip.title)}<em>${clip.delayS.toFixed(2)} s flash→bang</em></span>`;
        marker = new Marker({ element, anchor: "center" })
          .setLngLat([clip.position[0], clip.position[1]])
          .addTo(this.map);
        this.cameras.set(clip.id, marker);
      }
      marker.getElement().classList.toggle("is-excluded", !clip.included);
    }
  }

  private create(sighting: Sighting): { marker: Marker; element: HTMLElement } {
    const element = document.createElement("div");
    element.className = "pin";
    element.style.setProperty("--lift", `${PIN_LIFT}px`);
    element.innerHTML = `
      <span class="pin__ground"></span>
      <span class="pin__string"></span>
      <button class="pin__bob" type="button" aria-label="${escapeHtml(sighting.title)}">${BOB_SVG}</button>
      <span class="pin__label"><span class="pin__name">${escapeHtml(sighting.label)}</span><span class="pin__time"></span></span>`;

    const marker = new Marker({ element, anchor: "bottom", draggable: true })
      .setLngLat([sighting.position[0], sighting.position[1]])
      .addTo(this.map);

    marker.on("dragstart", () => element.classList.add("is-dragging"));
    marker.on("drag", () => {
      const { lng, lat } = marker.getLngLat();
      this.handlers.onMove(sighting.id, [lng, lat]);
    });
    marker.on("dragend", () => {
      element.classList.remove("is-dragging");
      this.suppressClickUntil = performance.now() + 250;
    });
    element.addEventListener("click", (event) => {
      event.stopPropagation();
      if (performance.now() < this.suppressClickUntil) return;
      this.handlers.onSelect(sighting.id);
    });

    const entry = { marker, element };
    this.markers.set(sighting.id, entry);
    return entry;
  }
}
