import type { Analysis } from "../analysis.ts";
import type { CaseFile } from "../case.ts";
import { clock, degrees, escapeHtml } from "../format.ts";
import { TENSION_COLOUR } from "../map/overlays.ts";
import type { SunPosition } from "../physics/sun.ts";

const SNAP_MS = 5000;

interface TapeHandlers {
  readonly onScrub: (time: number) => void;
  readonly onRetime: (id: string, time: number) => void;
  readonly onTogglePlay: () => void;
}

/**
 * The time tape: a scrubbable strip for the incident window. Sighting knobs can
 * be dragged to re-time a claim ("what if he left two minutes earlier?"), and
 * the bars between them carry each leg's tension.
 */
export class Tape {
  readonly element = document.createElement("section");
  private readonly track: HTMLElement;
  private readonly legs: HTMLElement;
  private readonly knobs: HTMLElement;
  private readonly playhead: HTMLElement;
  private readonly readout: HTMLElement;
  private readonly sun: HTMLElement;
  private readonly hint: HTMLElement;
  private readonly play: HTMLButtonElement;
  private file: CaseFile | undefined;

  constructor(private readonly handlers: TapeHandlers) {
    this.element.className = "tape panel";
    this.element.setAttribute("aria-label", "Timeline");
    this.element.innerHTML = `
      <button class="tape__play" type="button" aria-label="Play timeline"><span></span></button>
      <div class="tape__body">
        <div class="tape__track" role="slider" tabindex="0" aria-label="Time">
          <div class="tape__ticks"></div>
          <div class="tape__legs"></div>
          <div class="tape__knobs"></div>
          <div class="tape__playhead"><span class="tape__readout"></span></div>
        </div>
      </div>
      <div class="tape__side">
        <div class="tape__sun"></div>
        <div class="tape__hint"></div>
      </div>`;
    this.track = this.element.querySelector(".tape__track")!;
    this.legs = this.element.querySelector(".tape__legs")!;
    this.knobs = this.element.querySelector(".tape__knobs")!;
    this.playhead = this.element.querySelector(".tape__playhead")!;
    this.readout = this.element.querySelector(".tape__readout")!;
    this.sun = this.element.querySelector(".tape__sun")!;
    this.hint = this.element.querySelector(".tape__hint")!;
    this.play = this.element.querySelector(".tape__play")!;

    this.play.addEventListener("click", () => handlers.onTogglePlay());
    this.track.addEventListener("pointerdown", (event) => {
      if ((event.target as HTMLElement).closest(".tape__knob")) return;
      this.track.setPointerCapture(event.pointerId);
      handlers.onScrub(this.timeAt(event.clientX));
      const move = (e: PointerEvent): void => handlers.onScrub(this.timeAt(e.clientX));
      const up = (): void => {
        this.track.removeEventListener("pointermove", move);
        this.track.removeEventListener("pointerup", up);
      };
      this.track.addEventListener("pointermove", move);
      this.track.addEventListener("pointerup", up);
    });
    this.track.addEventListener("keydown", (event) => {
      const now = Number(this.track.getAttribute("aria-valuenow"));
      const step = event.shiftKey ? 30_000 : SNAP_MS;
      if (event.key === "ArrowRight") handlers.onScrub(now + step);
      else if (event.key === "ArrowLeft") handlers.onScrub(now - step);
      else return;
      event.preventDefault();
    });
  }

  render(file: CaseFile, analysis: Analysis, playhead: number, playing: boolean, sun: SunPosition): void {
    if (this.file?.window !== file.window) this.renderTicks(file);
    this.file = file;
    const { start, end } = file.window;

    this.play.classList.toggle("is-playing", playing);
    this.play.setAttribute("aria-label", playing ? "Pause timeline" : "Play timeline");
    this.playhead.style.left = `${this.percent(playhead)}%`;
    this.readout.textContent = clock(playhead, file.utcOffsetMinutes);
    this.track.setAttribute("aria-valuemin", String(start));
    this.track.setAttribute("aria-valuemax", String(end));
    this.track.setAttribute("aria-valuenow", String(playhead));
    this.track.setAttribute("aria-valuetext", clock(playhead, file.utcOffsetMinutes));

    this.legs.innerHTML = analysis.legs
      .map((leg) => {
        const left = this.percent(leg.from.time);
        const width = Math.max(0, this.percent(leg.to.time) - left);
        const fill = Math.min(1, leg.physics.ratio) * 100;
        return `<div class="tape__leg" data-tension="${leg.physics.tension}" style="left:${left}%;width:${width}%;--colour:${TENSION_COLOUR[leg.physics.tension]};--fill:${fill}%"></div>`;
      })
      .join("");

    this.renderKnobs(file);

    const arrow = sun.azimuth;
    this.sun.innerHTML = `
      <svg viewBox="-20 -20 40 40" class="sundial" aria-hidden="true">
        <circle r="17" />
        <line y1="-17" y2="-13" />
        <g transform="rotate(${arrow})"><line y2="-14" class="sundial__ray" /><circle cy="-14" r="2.6" class="sundial__sun" /></g>
        <g transform="rotate(${arrow + 180})"><line y2="${-Math.min(16, 6 / Math.tan(Math.max(sun.altitude, 1) * (Math.PI / 180)))}" class="sundial__shadow" /></g>
      </svg>
      <div><span class="label">Sun</span><span class="mono">${degrees(sun.azimuth)} az · ${degrees(sun.altitude)} alt</span></div>`;

    const outside = analysis.shadows.flatMap((s) => s.windows).find((w) => w.start > end || w.end < start);
    this.hint.innerHTML = outside
      ? `<span class="label">Clip shadows say</span><span class="mono sun">${clock(outside.start, file.utcOffsetMinutes, false)}–${clock(outside.end, file.utcOffsetMinutes, false)} ${outside.start > end ? "→" : "←"}</span>`
      : "";
  }

  private renderTicks(file: CaseFile): void {
    const ticks = this.element.querySelector<HTMLElement>(".tape__ticks")!;
    const { start, end } = file.window;
    const html: string[] = [];
    for (let t = start; t <= end; t += 60_000) {
      html.push(
        `<span class="tape__tick" style="left:${((t - start) / (end - start)) * 100}%"><em>${clock(t, file.utcOffsetMinutes, false)}</em></span>`,
      );
    }
    ticks.innerHTML = html.join("");
  }

  private renderKnobs(file: CaseFile): void {
    const existing = new Map(
      [...this.knobs.children].map((el) => [(el as HTMLElement).dataset.id ?? "", el as HTMLElement]),
    );
    for (const sighting of file.sightings) {
      let knob = existing.get(sighting.id);
      if (!knob) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "tape__knob";
        button.dataset.id = sighting.id;
        button.innerHTML = `<span class="tape__knob-label">${escapeHtml(sighting.label)}</span>`;
        this.attachKnob(button, sighting.id);
        this.knobs.append(button);
        knob = button;
      }
      knob.style.left = `${this.percent(sighting.time)}%`;
      knob.dataset.kind = sighting.kind;
      knob.classList.toggle("is-excluded", !sighting.included);
      knob.setAttribute(
        "aria-label",
        `${sighting.label} at ${clock(sighting.time, file.utcOffsetMinutes)}. Arrow keys re-time.`,
      );
      knob.title = `${sighting.title} — drag to re-time`;
    }
  }

  private attachKnob(knob: HTMLElement, id: string): void {
    knob.addEventListener("pointerdown", (event) => {
      event.stopPropagation();
      knob.setPointerCapture(event.pointerId);
      knob.classList.add("is-dragging");
      const move = (e: PointerEvent): void => this.handlers.onRetime(id, this.snapped(this.timeAt(e.clientX)));
      const up = (): void => {
        knob.classList.remove("is-dragging");
        knob.removeEventListener("pointermove", move);
        knob.removeEventListener("pointerup", up);
      };
      knob.addEventListener("pointermove", move);
      knob.addEventListener("pointerup", up);
    });
    knob.addEventListener("keydown", (event) => {
      const sighting = this.file?.sightings.find((s) => s.id === id);
      if (!sighting) return;
      const step = event.shiftKey ? 30_000 : SNAP_MS;
      if (event.key === "ArrowRight") this.handlers.onRetime(id, sighting.time + step);
      else if (event.key === "ArrowLeft") this.handlers.onRetime(id, sighting.time - step);
      else return;
      event.preventDefault();
    });
  }

  private snapped(time: number): number {
    return Math.round(time / SNAP_MS) * SNAP_MS;
  }

  private percent(time: number): number {
    if (!this.file) return 0;
    const { start, end } = this.file.window;
    return Math.max(0, Math.min(100, ((time - start) / (end - start)) * 100));
  }

  private timeAt(clientX: number): number {
    if (!this.file) return 0;
    const rect = this.track.getBoundingClientRect();
    const fraction = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const { start, end } = this.file.window;
    return start + fraction * (end - start);
  }
}
