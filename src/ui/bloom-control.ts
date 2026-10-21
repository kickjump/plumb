import { duration, escapeHtml } from "../format.ts";
import { PACE_SPEED, type Pace } from "../physics/movement.ts";
import type { BloomRequest } from "../store.ts";

const PACES: readonly Pace[] = ["walk", "jog", "run"];
const BUDGET_STEP_S = 30;

interface BloomHandlers {
  readonly onGrow: (pace: Pace, budgetS: number) => void;
  readonly onClose: () => void;
}

/** Floating control to flood the streets outward from the selected pin. */
export class BloomControl {
  readonly element = document.createElement("div");
  private pace: Pace = "run";
  private budgetS = 180;
  private originId: string | undefined;
  private readonly now: HTMLElement;

  constructor(private readonly handlers: BloomHandlers) {
    this.element.className = "bloomctl panel";
    this.element.hidden = true;
    this.element.innerHTML = `
      <div class="bloomctl__title"><span class="label">Reach from</span><strong></strong></div>
      <div class="bloomctl__paces" role="group" aria-label="Pace">${PACES.map((p) => `<button type="button" data-pace="${p}">${p} <em>${PACE_SPEED[p]} m/s</em></button>`).join("")}</div>
      <div class="bloomctl__budget">
        <button type="button" data-budget="-1" aria-label="Less time">−</button>
        <span class="mono bloomctl__value"></span>
        <button type="button" data-budget="1" aria-label="More time">+</button>
      </div>
      <button type="button" class="solid-button bloomctl__grow">Grow</button>
      <span class="mono bloomctl__now" aria-live="off"></span>
      <button type="button" class="bloomctl__close" aria-label="Close reach">×</button>`;
    this.now = this.element.querySelector(".bloomctl__now")!;

    this.element.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      const pace = target.closest<HTMLElement>("[data-pace]");
      const budget = target.closest<HTMLElement>("[data-budget]");
      if (pace) {
        this.pace = pace.dataset.pace as Pace;
        this.grow();
      } else if (budget) {
        this.budgetS = Math.max(BUDGET_STEP_S, this.budgetS + Number(budget.dataset.budget) * BUDGET_STEP_S);
        this.grow();
      } else if (target.closest(".bloomctl__grow")) {
        this.grow();
      } else if (target.closest(".bloomctl__close")) {
        handlers.onClose();
      }
      this.renderControls();
    });
  }

  /** Show for a sighting; `suggestedBudgetS` is the time until the next claimed sighting. */
  show(originId: string, label: string, suggestedBudgetS: number | undefined, bloom: BloomRequest | null): void {
    if (originId !== this.originId) {
      this.originId = originId;
      this.budgetS = suggestedBudgetS && suggestedBudgetS > 0 ? Math.round(suggestedBudgetS) : 180;
      this.now.textContent = "";
    }
    if (bloom) {
      this.pace = bloom.pace;
      this.budgetS = bloom.budgetS;
    }
    this.element.hidden = false;
    this.element.querySelector("strong")!.innerHTML = escapeHtml(label);
    this.renderControls();
  }

  hide(): void {
    this.element.hidden = true;
    this.originId = undefined;
  }

  progress(seconds: number, budgetS: number): void {
    this.now.textContent = `${duration(seconds)} / ${duration(budgetS)}`;
  }

  private grow(): void {
    this.handlers.onGrow(this.pace, this.budgetS);
  }

  private renderControls(): void {
    for (const button of this.element.querySelectorAll<HTMLElement>("[data-pace]")) {
      button.setAttribute("aria-pressed", String(button.dataset.pace === this.pace));
    }
    this.element.querySelector(".bloomctl__value")!.textContent = duration(this.budgetS);
  }
}
