import type { Analysis, LegAnalysis } from "../analysis.ts";
import type { CaseFile } from "../case.ts";
import { clock, duration, escapeHtml, metres, speed } from "../format.ts";
import { gaitFor, maxSpeed, MODE_LABEL, MODES, type Mode } from "../physics/movement.ts";
import { TENSION_COLOUR } from "../map/overlays.ts";
import type { Selection } from "../store.ts";

interface FindingsHandlers {
  readonly onSelectLeg: (toId: string) => void;
  readonly onMode: (toId: string, mode: Mode) => void;
  readonly onShare: () => void;
}

/** Ratio at which the tension meter is full. */
const METER_MAX = 1.5;

/** Right rail: the verdict, then one card per test the physics ran. */
export class FindingsPanel {
  readonly element = document.createElement("aside");
  private readonly verdict: HTMLElement;
  private readonly cards: HTMLElement;
  readonly askSlot: HTMLElement;

  constructor(handlers: FindingsHandlers) {
    this.element.className = "findings panel";
    this.element.setAttribute("aria-label", "Findings");
    this.element.innerHTML = `
      <header class="findings__head">
        <span class="label">Findings</span>
        <button class="ghost-button" type="button" data-share>Copy case link</button>
      </header>
      <div class="findings__scroll">
        <div class="verdict" aria-live="polite"></div>
        <div class="findings__cards"></div>
      </div>
      <div class="findings__ask"></div>`;
    this.verdict = this.element.querySelector(".verdict")!;
    this.cards = this.element.querySelector(".findings__cards")!;
    this.askSlot = this.element.querySelector(".findings__ask")!;

    this.element.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      if (target.closest("[data-share]")) {
        handlers.onShare();
        return;
      }
      const mode = target.closest<HTMLElement>("[data-mode]");
      if (mode) {
        handlers.onMode(mode.dataset.to ?? "", mode.dataset.mode as Mode);
        return;
      }
      const leg = target.closest<HTMLElement>("[data-leg]");
      if (leg) handlers.onSelectLeg(leg.dataset.leg ?? "");
    });
  }

  flashShared(message: string): void {
    const button = this.element.querySelector<HTMLElement>("[data-share]");
    if (!button) return;
    button.textContent = message;
    window.setTimeout(() => (button.textContent = "Copy case link"), 1800);
  }

  render(file: CaseFile, analysis: Analysis, selection: Selection | null): void {
    this.verdict.innerHTML = verdictHtml(analysis);
    const selectedLeg = selection?.kind === "leg" ? selection.toId : undefined;
    this.cards.innerHTML = [
      ...analysis.legs.map((leg) => legCard(leg, leg.to.id === selectedLeg)),
      soundCard(analysis),
      ...analysis.shadows.map((shadow) => {
        const window = shadow.windows[0];
        const offset = file.utcOffsetMinutes;
        const span = window
          ? `${clock(window.start, offset, false)}–${clock(window.end, offset, false)}`
          : "never that day";
        const headline = shadow.consistent ? "Shadows agree with the caption" : "The caption’s clock is wrong";
        return `
          <article class="card" style="--colour:#f7d474">
            <header><span class="card__title">${headline}</span><span class="tension-word">${shadow.consistent ? "holds" : "misdated"}</span></header>
            <p>At ${clock(shadow.sighting.time, offset, false)} the sun would cast shadows towards <b>${Math.round(shadow.expectedBearing)}°</b> on that spot. In the clip they point <b>${shadow.clip.measuredBearing}° ± ${shadow.clip.toleranceDegrees}°</b>.</p>
            <p>The sun only does that <b>${span}</b>${shadow.consistent ? "." : `, so the footage was filmed about <b>${duration(Math.abs(shadow.offset) / 1000)}</b> ${shadow.offset > 0 ? "later" : "earlier"} than claimed.`}</p>
          </article>`;
      }),
      crowdCard(analysis),
    ].join("");
  }
}

function verdictHtml(analysis: Analysis): string {
  const broken = analysis.legs.filter((leg) => leg.physics.tension === "broken");
  const strained = analysis.legs.filter((leg) => leg.physics.tension === "strained");
  const misdated = analysis.shadows.filter((s) => !s.consistent);

  let headline: string;
  let sub: string;
  if (analysis.legs.length === 0) {
    headline = "Nothing to test yet.";
    sub = "Switch on at least two sightings to string a timeline between them.";
  } else if (broken.length > 0) {
    // A sighting at both ends of every broken leg is the likeliest single culprit.
    const suspects = analysis.track.filter((s) => broken.every((leg) => leg.from.id === s.id || leg.to.id === s.id));
    const where =
      suspects.length === 1
        ? escapeHtml(suspects[0]!.label)
        : broken.length === 1
          ? `${escapeHtml(broken[0]!.from.label)} → ${escapeHtml(broken[0]!.to.label)}`
          : `${broken.length} places`;
    headline = `The story snaps ${suspects.length === 1 || broken.length > 1 ? "at" : "between"} <em>${where}</em>.`;
    sub =
      "Someone moved faster than a body can, or one of these claims is false. Switch evidence off to find the version that holds.";
  } else if (strained.length > 0) {
    headline = "It holds — <em>only just</em>.";
    sub = "Every movement is possible, but at least one needs an all-out effort.";
  } else {
    headline = "Every thread <em>holds</em>.";
    sub = "This version of events fits the streets, the clock and the crowd.";
  }
  if (misdated.length > 0)
    sub += ` ${misdated.length === 1 ? "One clip’s" : "Some clips’"} own shadows contradict ${misdated.length === 1 ? "its" : "their"} caption.`;
  return `<p class="verdict__headline">${headline}</p><p class="verdict__sub">${sub}</p>`;
}

function legCard(leg: LegAnalysis, selected: boolean): string {
  const { physics, mode } = leg;
  const fill = Math.min(1, physics.ratio / METER_MAX) * 100;
  const modes = MODES.map(
    (m) =>
      `<button type="button" data-mode="${m}" data-to="${leg.to.id}" aria-pressed="${m === mode}">${MODE_LABEL[m]}</button>`,
  ).join("");
  return `
    <article class="card leg ${selected ? "is-selected" : ""}" data-leg="${leg.to.id}" data-tension="${physics.tension}" style="--colour:${TENSION_COLOUR[physics.tension]}">
      <header>
        <span class="card__title">${escapeHtml(leg.from.label)} <i>→</i> ${escapeHtml(leg.to.label)}</span>
        <span class="tension-word">${physics.tension}</span>
      </header>
      <div class="meter" role="img" aria-label="Uses ${Math.round(physics.ratio * 100)}% of the fastest possible pace">
        <span class="meter__fill" style="width:${fill}%"></span>
        <i style="left:${(0.6 / METER_MAX) * 100}%"></i><i style="left:${(0.85 / METER_MAX) * 100}%"></i><i class="meter__limit" style="left:${(1 / METER_MAX) * 100}%"></i>
      </div>
      <dl class="stats">
        <div><dt>Route</dt><dd>${metres(physics.routeLength)}</dd></div>
        <div><dt>Time given</dt><dd>${duration(physics.available)}</dd></div>
        <div><dt>Needs</dt><dd>${speed(physics.requiredSpeed)}</dd></div>
        <div><dt>Fastest</dt><dd>${duration(physics.minimumTime)}</dd></div>
      </dl>
      <div class="modes" role="group" aria-label="How they travelled">${modes}</div>
      <p class="card__note">${legNote(leg)}</p>
    </article>`;
}

function legNote(leg: LegAnalysis): string {
  const { physics, mode } = leg;
  const limit = maxSpeed(mode, physics.routeLength);
  const needed = speed(physics.requiredSpeed);
  if (physics.available <= 0) return "The second sighting is timed before the first.";
  if (mode === "foot") {
    if (physics.tension === "broken")
      return `That needs <b>${needed}</b> for ${metres(physics.routeLength)}. A fit adult manages about ${speed(limit)} over that distance. Not on foot.`;
    return `That is <b>${gaitFor(physics.requiredSpeed)}</b> (${needed}). ${physics.tension === "strained" ? "Possible only flat-out, with no stops." : "Well within a fit adult’s reach."}`;
  }
  const label = MODE_LABEL[mode].toLowerCase();
  if (physics.tension === "broken")
    return `Even ${label} averaging ${speed(limit)} through town can’t cover ${metres(physics.routeLength)} in ${duration(physics.available)}.`;
  return `By ${label} this averages ${needed}. Easy, if the vehicle or train was there when they were.`;
}

function soundCard(analysis: Analysis): string {
  if (analysis.sounds.length === 0) return "";
  const rows = analysis.sounds
    .map(
      (s) =>
        `<li><span>${escapeHtml(s.clip.title)}</span><span class="mono">${metres(s.range.radius)} ± ${Math.round(s.range.uncertainty)} m</span><span class="mono ${s.consistent ? "ok" : "bad"}">${s.consistent ? "fits" : `off ${metres(Math.abs(s.distanceToSite - s.range.radius))}`}</span></li>`,
    )
    .join("");
  const fix = analysis.ringFix;
  const agrees = fix !== undefined && fix.missDistance < 60;
  const headline = !fix ? "One ring, many places" : agrees ? "Two rings, one blast" : "The rings point elsewhere";
  const body = !fix
    ? "A single flash-to-bang delay fixes a distance, not a place. Add a second camera to cross the rings."
    : `The rings cross <b>${metres(fix.missDistance)}</b> from the claimed blast site${agrees ? ", so the location in the call log stands." : "."}`;
  return `
    <article class="card" style="--colour:#8ab4ff">
      <header><span class="card__title">${headline}</span><span class="tension-word">${agrees ? "holds" : "check"}</span></header>
      <ul class="rows">${rows}</ul>
      <p>${body}</p>
    </article>`;
}

function crowdCard(analysis: Analysis): string {
  const { crowd } = analysis;
  if (!crowd.zone.included) return "";
  const percent = Math.round(crowd.speedFactor * 100);
  const insight =
    crowd.density < 0.5
      ? "Crowds barely slow anyone below about 0.5 people per m². You would need a far denser market to matter."
      : `At this density everyone moves at about ${percent}% of free speed. A runner fares worse than this walking model suggests.`;
  return `
    <article class="card" style="--colour:#f4a62a">
      <header><span class="card__title">${crowd.zone.people.toLocaleString("en-GB")} people in ${(crowd.area / 10_000).toFixed(1)} ha</span><span class="tension-word">${percent}% speed</span></header>
      <p>${crowd.density.toFixed(2)} people/m². ${insight}</p>
      <p class="card__cite">Weidmann (1993) pedestrian fundamental diagram.</p>
    </article>`;
}
