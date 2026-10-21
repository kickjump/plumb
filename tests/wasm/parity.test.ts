import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { describe, expect, it } from "vitest";
import { analyse, Router } from "../../src/analysis.ts";
import { BINNENROTTE } from "../../src/case.ts";
import type { Account, Case, Comparison, Verdict } from "../../src/contract.ts";
import type { RawStreetGraph } from "../../src/graph.ts";

interface PlumbWasm {
  test_account(caseJson: string, accountJson: string, streets?: string, incident?: string): string;
  compare_accounts(caseJson: string, accountsJson: string, streets?: string, incident?: string): string;
  engine_version(): string;
}

function isPlumbWasm(value: unknown): value is PlumbWasm {
  return typeof value === "object" && value !== null && "test_account" in value && "compare_accounts" in value;
}

const loaded: unknown = createRequire(import.meta.url)("../../pkg/plumb-wasm/plumb_wasm.js");
if (!isPlumbWasm(loaded)) throw new Error("pkg/plumb-wasm is missing or stale: run `pnpm wasm`");
const wasm = loaded;

const read = (path: string): string => readFileSync(new URL(path, import.meta.url), "utf8");
const streets = read("../../public/data/rotterdam-centre.streets.json");
const caseJson = read("../../cases/binnenrotte/case.json");
const viral = read("../../cases/binnenrotte/accounts/viral.json");
const police = read("../../cases/binnenrotte/accounts/police.json");

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStreetGraph(value: unknown): value is RawStreetGraph {
  return isRecord(value) && Array.isArray(value.nodes) && Array.isArray(value.edges) && Array.isArray(value.bbox);
}

function isVerdict(value: unknown): value is Verdict {
  return isRecord(value) && typeof value.grade === "string" && Array.isArray(value.checks);
}

function isComparison(value: unknown): value is Comparison {
  return isRecord(value) && Array.isArray(value.ranking);
}

function isAccount(value: unknown): value is Account {
  return isRecord(value) && typeof value.id === "string" && Array.isArray(value.accepts);
}

function isCase(value: unknown): value is Case {
  return isRecord(value) && typeof value.id === "string" && Array.isArray(value.claims);
}

function parse<T>(json: string, guard: (value: unknown) => value is T): T {
  const value: unknown = JSON.parse(json);
  if (!guard(value)) throw new Error(`Unexpected shape: ${json.slice(0, 120)}`);
  return value;
}

describe("plumb-core in WASM", () => {
  const typescript = analyse(BINNENROTTE, new Router(parse(streets, isStreetGraph)));
  const verdict = parse(wasm.test_account(caseJson, viral, streets), isVerdict);

  it("routes each leg exactly as the TypeScript engine does", () => {
    const legs = verdict.checks.filter((check) => check.kind === "movement");
    expect(legs.map((check) => check.id)).toEqual(
      typescript.legs.map((leg) => `movement:${leg.from.id}->${leg.to.id}`),
    );
    legs.forEach((check, i) => {
      const leg = typescript.legs[i]!;
      expect(check.measurements?.routeLength?.value).toBeCloseTo(leg.physics.routeLength, 6);
      expect(check.measurements?.ratio?.value).toBeCloseTo(leg.physics.ratio, 9);
    });
    expect(verdict.grade).toBe("breaks");
  });

  it("dates the viral clip's shadows like the TypeScript engine", () => {
    const shadow = verdict.checks.find((check) => check.kind === "shadow");
    expect((shadow?.measurements?.offset?.value ?? 0) * 1000).toBe(typescript.shadows[0]!.offset);
  });

  it("ranks the police account first and rejects bad input", () => {
    const accounts: Account[] = [parse(viral, isAccount), parse(police, isAccount)];
    const comparison = parse(wasm.compare_accounts(caseJson, JSON.stringify(accounts), streets), isComparison);
    expect(comparison.ranking[0]?.accountId).toBe("police");
    expect(() => wasm.test_account(caseJson, "{}", streets)).toThrow(/not valid contract JSON/);
    expect(parse(caseJson, isCase).id).toBe("binnenrotte");
    expect(wasm.engine_version()).toMatch(/^\d+\.\d+\.\d+$/);
  });
});
