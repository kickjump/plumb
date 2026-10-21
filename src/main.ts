/**
 * Picks the case to open from `?case=`. Each case is its own module with its own
 * styles, so only one is ever loaded.
 */
const CASES = {
  bobcat: () => import("./incident/app.ts"),
  binnenrotte: () => import("./rotterdam.ts"),
} as const;

type CaseId = keyof typeof CASES;

function isCaseId(value: string | null): value is CaseId {
  return value !== null && Object.hasOwn(CASES, value);
}

const requested = new URLSearchParams(location.search).get("case");
await CASES[isCaseId(requested) ? requested : "bobcat"]();

export {};
