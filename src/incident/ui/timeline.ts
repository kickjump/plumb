import type { IncidentFile } from "../data.ts";
import { acres, type Findings, type KeyEvent } from "../findings.ts";
import { formatClock, formatDay, formatMoment, localMidnights, weatherAt } from "../time.ts";

export const PLAYBACK_SPEEDS = [1, 2, 4] as const;
export type PlaybackSpeed = (typeof PLAYBACK_SPEEDS)[number];

export interface TimelineHandlers {
  readonly onScrub: (time: number) => void;
  readonly onTogglePlay: () => void;
  readonly onSpeed: (speed: PlaybackSpeed) => void;
  readonly onStep: (direction: -1 | 1) => void;
  readonly onEvent: (event: KeyEvent) => void;
}

interface Series {
  readonly title: string;
  readonly unit: string;
  readonly points: readonly (readonly [time: number, value: number])[];
  readonly style: "line" | "step" | "bars";
  /** Extra marks drawn over the series, such as claimed values. */
  readonly marks?: readonly (readonly [time: number, value: number, label: string])[];
}

const SVG = "http://www.w3.org/2000/svg";
const CHART_W = 300;
const CHART_H = 64;

function svg<K extends keyof SVGElementTagNameMap>(
  name: K,
  attributes: Record<string, string | number>,
): SVGElementTagNameMap[K] {
  const element = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
  return element;
}

function compact(value: number): string {
  if (value >= 10_000) return `${Math.round(value / 1000)}k`;
  if (value >= 1000) return `${(value / 1000).toFixed(1)}k`;
  return `${Math.round(value)}`;
}

/** Bottom dock: transport, a time track with passes and events, and small charts. */
export class Timeline {
  readonly element = document.createElement("section");
  readonly start: number;
  readonly end: number;
  private readonly track: HTMLElement;
  private readonly playhead: HTMLElement;
  private readonly playheadLabel: HTMLElement;
  private readonly playButton: HTMLButtonElement;
  private readonly speedButton: HTMLButtonElement;
  private readonly cursors: SVGLineElement[] = [];
  private readonly eventList: HTMLElement;
  private speed: PlaybackSpeed = 1;

  constructor(
    private readonly incident: IncidentFile,
    private readonly findings: Findings,
    private readonly handlers: TimelineHandlers,
  ) {
    const { steps, timeZone } = incident;
    const firstClaim = Math.min(...incident.claims.map((c) => c.time));
    this.start = Math.min(steps[0]!.pass, firstClaim) - 2 * 3_600_000;
    this.end = steps.at(-1)!.pass + 6 * 3_600_000;

    this.element.className = "timeline";
    this.element.setAttribute("aria-label", "Timeline");
    this.element.innerHTML = `
      <div class="timeline__head">
        <span class="eyebrow">Timeline</span>
        <div class="transport">
          <button class="icon-button" data-step="-1" aria-label="Previous satellite pass">${icon("prev")}</button>
          <button class="icon-button icon-button--primary" data-play aria-label="Play">${icon("play")}</button>
          <button class="icon-button" data-step="1" aria-label="Next satellite pass">${icon("next")}</button>
          <button class="chip" data-speed aria-label="Playback speed">1×</button>
        </div>
        <span class="timeline__range mono">${formatMoment(this.start, timeZone)} → ${formatMoment(this.end, timeZone)}</span>
      </div>
      <div class="timeline__body">
        <div class="timeline__main">
          <div class="track" role="slider" tabindex="0" aria-label="Playhead" aria-valuemin="${this.start}" aria-valuemax="${this.end}">
            <div class="track__days"></div>
            <div class="track__passes"></div>
            <div class="track__events"></div>
            <div class="track__playhead"><span class="track__label mono"></span></div>
          </div>
          <div class="charts"></div>
        </div>
        <aside class="events">
          <div class="events__head"><span class="eyebrow">Key events</span></div>
          <ol class="events__list"></ol>
        </aside>
      </div>`;

    this.track = this.element.querySelector(".track")!;
    this.playhead = this.element.querySelector(".track__playhead")!;
    this.playheadLabel = this.element.querySelector(".track__label")!;
    this.playButton = this.element.querySelector("[data-play]")!;
    this.speedButton = this.element.querySelector("[data-speed]")!;
    this.eventList = this.element.querySelector(".events__list")!;

    this.drawDays();
    this.drawPasses();
    this.drawEvents();
    this.drawCharts();
    this.bind();
  }

  private x(time: number): number {
    return (time - this.start) / (this.end - this.start);
  }

  private drawDays(): void {
    const days = this.element.querySelector(".track__days")!;
    for (const midnight of localMidnights(this.start, this.end, this.incident.timeZone)) {
      const tick = document.createElement("span");
      tick.className = "track__day";
      tick.style.left = `${this.x(midnight) * 100}%`;
      tick.textContent = formatDay(midnight, this.incident.timeZone);
      days.append(tick);
    }
  }

  private drawPasses(): void {
    const passes = this.element.querySelector(".track__passes")!;
    this.incident.steps.forEach((step, k) => {
      const tick = document.createElement("span");
      tick.className = "track__pass";
      tick.style.left = `${this.x(step.pass) * 100}%`;
      tick.style.setProperty("--growth", String(Math.min(1, Math.sqrt((this.findings.growthKm2[k] ?? 0) / 80))));
      tick.title = `Satellite pass ≈ ${formatMoment(step.pass, this.incident.timeZone)}`;
      passes.append(tick);
    });
  }

  private drawEvents(): void {
    const marks = this.element.querySelector(".track__events")!;
    for (const event of this.findings.events) {
      const mark = document.createElement("button");
      mark.className = `track__event track__event--${event.kind}`;
      mark.style.left = `${this.x(event.time) * 100}%`;
      mark.setAttribute("aria-label", `${event.title}, ${formatMoment(event.time, this.incident.timeZone)}`);
      mark.addEventListener("click", (e) => {
        e.stopPropagation();
        this.handlers.onEvent(event);
      });
      marks.append(mark);

      const item = document.createElement("li");
      item.innerHTML = `
        <button class="event event--${event.kind}">
          <span class="event__dot" aria-hidden="true"></span>
          <span class="event__title">${event.title}</span>
          <span class="event__time mono">${formatMoment(event.time, this.incident.timeZone)}</span>
        </button>`;
      item.querySelector("button")!.addEventListener("click", () => this.handlers.onEvent(event));
      item.querySelector("button")!.title = event.detail;
      this.eventList.append(item);
    }
  }

  private drawCharts(): void {
    const { steps, weather, claims } = this.incident;
    const hours = Array.from({ length: weather.hours }, (_, h) => weather.start + h * 3_600_000).filter(
      (t) => t >= this.start && t <= this.end,
    );
    const series: Series[] = [
      {
        title: "Burned area",
        unit: "acres",
        style: "step",
        points: steps.map((step) => [step.pass, acres(step.areaKm2)] as const),
        marks: claims
          .filter((claim) => claim.areaKm2 !== null)
          .map((claim) => [claim.time, acres(claim.areaKm2 ?? 0), claim.text] as const),
      },
      {
        title: "Growth per pass",
        unit: "acres",
        style: "bars",
        points: steps.map((step, k) => [step.pass, acres(this.findings.growthKm2[k] ?? 0)] as const),
      },
      {
        title: "Fire power",
        unit: "MW per pixel",
        style: "bars",
        points: steps.map((step) => [step.pass, step.meanFrpMw] as const),
      },
      {
        title: "Wind at the fire",
        unit: "m/s",
        style: "line",
        points: hours.map((t) => [t, weatherAt(weather, t).windMs] as const),
      },
    ];
    const charts = this.element.querySelector(".charts")!;
    for (const s of series) charts.append(this.chart(s));
  }

  private chart(series: Series): HTMLElement {
    const figure = document.createElement("figure");
    figure.className = "chart";
    const max = Math.max(...series.points.map(([, v]) => v), ...(series.marks ?? []).map(([, v]) => v), 1);
    figure.innerHTML = `<figcaption><span>${series.title}</span><span class="chart__unit">${series.unit} · max ${compact(max)}</span></figcaption>`;
    const root = svg("svg", { viewBox: `0 0 ${CHART_W} ${CHART_H}`, preserveAspectRatio: "none", role: "img" });
    root.setAttribute("aria-label", `${series.title}, up to ${compact(max)} ${series.unit}`);
    const x = (t: number): number => this.x(t) * CHART_W;
    const y = (v: number): number => CHART_H - 2 - (v / max) * (CHART_H - 8);

    root.append(svg("line", { x1: 0, x2: CHART_W, y1: CHART_H - 1.5, y2: CHART_H - 1.5, class: "chart__axis" }));
    if (series.style === "bars") {
      const width = Math.max(1.2, (CHART_W / series.points.length) * 0.5);
      for (const [t, v] of series.points) {
        if (v <= 0) continue;
        root.append(
          svg("rect", { x: x(t) - width / 2, y: y(v), width, height: CHART_H - 2 - y(v), class: "chart__bar" }),
        );
      }
    } else {
      let d = "";
      series.points.forEach(([t, v], i) => {
        const px = x(t).toFixed(1);
        const py = y(v).toFixed(1);
        if (i === 0) d += `M${px},${py}`;
        else if (series.style === "step") d += `H${px}V${py}`;
        else d += `L${px},${py}`;
      });
      const last = series.points.at(-1);
      const first = series.points[0];
      if (first && last) {
        root.append(svg("path", { d: `${d}V${CHART_H - 2}H${x(first[0]).toFixed(1)}Z`, class: "chart__area" }));
      }
      root.append(svg("path", { d, class: "chart__line" }));
    }
    for (const [t, v, label] of series.marks ?? []) {
      const mark = svg("circle", { cx: x(t), cy: y(v), r: 3.2, class: "chart__mark" });
      const title = svg("title", {});
      title.textContent = `Claim: ${label}`;
      mark.append(title);
      root.append(mark);
    }
    const cursor = svg("line", { x1: 0, x2: 0, y1: 0, y2: CHART_H, class: "chart__cursor" });
    this.cursors.push(cursor);
    root.append(cursor);
    figure.append(root);
    return figure;
  }

  private bind(): void {
    const timeAt = (clientX: number): number => {
      const rect = this.track.getBoundingClientRect();
      const fraction = Math.min(Math.max((clientX - rect.left) / rect.width, 0), 1);
      return this.start + fraction * (this.end - this.start);
    };
    this.track.addEventListener("pointerdown", (event) => {
      this.track.setPointerCapture(event.pointerId);
      this.handlers.onScrub(timeAt(event.clientX));
      const move = (e: PointerEvent): void => this.handlers.onScrub(timeAt(e.clientX));
      const up = (): void => {
        this.track.removeEventListener("pointermove", move);
        this.track.removeEventListener("pointerup", up);
        this.track.removeEventListener("pointercancel", up);
      };
      this.track.addEventListener("pointermove", move);
      this.track.addEventListener("pointerup", up);
      this.track.addEventListener("pointercancel", up);
    });
    this.track.addEventListener("keydown", (event) => {
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        this.handlers.onStep(event.key === "ArrowLeft" ? -1 : 1);
      }
    });
    this.playButton.addEventListener("click", () => this.handlers.onTogglePlay());
    for (const button of this.element.querySelectorAll<HTMLButtonElement>("[data-step]")) {
      button.addEventListener("click", () => this.handlers.onStep(button.dataset.step === "-1" ? -1 : 1));
    }
    this.speedButton.addEventListener("click", () => {
      const next = PLAYBACK_SPEEDS[(PLAYBACK_SPEEDS.indexOf(this.speed) + 1) % PLAYBACK_SPEEDS.length]!;
      this.handlers.onSpeed(next);
    });
  }

  render(time: number, playing: boolean, speed: PlaybackSpeed): void {
    const fraction = this.x(time);
    this.playhead.style.left = `${fraction * 100}%`;
    this.playheadLabel.textContent = `${formatDay(time, this.incident.timeZone)}, ${formatClock(time, this.incident.timeZone)}`;
    this.track.setAttribute("aria-valuenow", String(time));
    this.track.setAttribute("aria-valuetext", formatMoment(time, this.incident.timeZone));
    for (const cursor of this.cursors) {
      cursor.setAttribute("x1", String(fraction * CHART_W));
      cursor.setAttribute("x2", String(fraction * CHART_W));
    }
    this.playButton.innerHTML = icon(playing ? "pause" : "play");
    this.playButton.setAttribute("aria-label", playing ? "Pause" : "Play");
    this.speed = speed;
    this.speedButton.textContent = `${speed}×`;
  }
}

export function icon(name: "play" | "pause" | "prev" | "next"): string {
  const paths = {
    play: "M5 3.5v9l8-4.5z",
    pause: "M4.5 3.5h2.5v9H4.5zM9 3.5h2.5v9H9z",
    prev: "M4 3.5h1.6v9H4zM13 3.5v9L6.5 8z",
    next: "M10.4 3.5H12v9h-1.6zM3 3.5v9L9.5 8z",
  } as const;
  return `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${paths[name]}"/></svg>`;
}
