import type { Grade, SceneSpec } from "../contract.ts";
import { GRADE_COLOUR, phaseAt, type Phase } from "./timeline.ts";

const GRADE_WORD: Record<Grade, string> = {
  holds: "Holds",
  strained: "Strained",
  breaks: "Breaks",
  unverifiable: "Can't test",
};

/**
 * The zone's local abbreviation (PDT, CET) where a locale knows one, else its GMT offset.
 * en-US abbreviates only American zones and en-GB only European ones, so try both.
 */
export function zoneLabel(timeZone: string, time: number): string {
  const name = (locale: string): string =>
    new Intl.DateTimeFormat(locale, { timeZone, timeZoneName: "short" })
      .formatToParts(time)
      .find((part) => part.type === "timeZoneName")?.value ?? timeZone;
  const american = name("en-US");
  return american.startsWith("GMT") ? name("en-GB") : american;
}

function escape(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/**
 * Everything drawn over the map: title, captions, clock, legend, the closing verdict
 * card, and the watermark that is on every frame without exception.
 */
export class Overlay {
  readonly element = document.createElement("div");
  private readonly caption: HTMLElement;
  private readonly clock: HTMLElement;
  private readonly clockFormat: Intl.DateTimeFormat;
  private shownCaption = "";
  private shownPhase: Phase | null = null;

  constructor(private readonly spec: SceneSpec) {
    this.element.className = "overlay";
    const verdict = spec.verdict;
    this.element.innerHTML = `
      <div class="title-card">
        <p class="eyebrow">Plumb reenactment · ${escape(spec.caseId)}</p>
        <h1>${escape(spec.title)}</h1>
        <p class="title-card__note">Drawn from the simulation: every movement is what the evidence allows.</p>
      </div>
      <div class="clock mono"></div>
      <div class="caption"></div>
      <ul class="legend">
        ${(["holds", "strained", "breaks"] as const)
          .map((g) => `<li><span style="background:${GRADE_COLOUR[g]}"></span>${GRADE_WORD[g]}</li>`)
          .join("")}
      </ul>
      <section class="verdict verdict--${verdict.grade}">
        <p class="verdict__grade" style="color:${GRADE_COLOUR[verdict.grade]}">${GRADE_WORD[verdict.grade]}</p>
        <h2>${escape(verdict.headline)}</h2>
        <ol>${verdict.reasons.map((r) => `<li>${escape(r)}</li>`).join("")}</ol>
        ${
          verdict.assumptions.length > 0
            ? `<p class="verdict__assume">Assuming: ${verdict.assumptions.map(escape).join(" · ")}</p>`
            : ""
        }
      </section>
      <p class="watermark">${escape(spec.watermark)}</p>`;
    this.caption = this.element.querySelector(".caption")!;
    this.clock = this.element.querySelector(".clock")!;
    this.clockFormat = new Intl.DateTimeFormat("en-US", {
      timeZone: spec.timeZone,
      day: "numeric",
      month: "short",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
    });
  }

  update(seconds: number, time: number): void {
    const phase = phaseAt(this.spec, seconds);
    if (phase !== this.shownPhase) {
      this.element.dataset.phase = phase;
      this.shownPhase = phase;
    }
    this.clock.textContent = `${this.clockFormat.format(time)} ${zoneLabel(this.spec.timeZone, time)}`;
    const caption = this.spec.captions.find((c) => seconds >= c.fromS && seconds < c.toS)?.text ?? "";
    if (caption !== this.shownCaption) {
      this.caption.textContent = caption;
      this.caption.classList.toggle("is-empty", caption === "");
      this.shownCaption = caption;
    }
  }
}
