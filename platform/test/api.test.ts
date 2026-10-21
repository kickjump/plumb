import { exports } from "cloudflare:workers";
import { describe, expect, it } from "vitest";
import type { Case, Evidence } from "../../src/contract.ts";
import { bytes, PHOTO_JPG } from "./fixtures.ts";

const BASE = "https://plumb.test";

async function sha256(data: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", data);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function base64url(text: string): string {
  return btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

async function upload(data: Uint8Array, headers: Record<string, string> = {}): Promise<Response> {
  return exports.default.fetch(`${BASE}/v1/evidence`, {
    method: "POST",
    body: data,
    headers: {
      "content-type": "image/jpeg",
      "content-length": String(data.length),
      "x-plumb-case": "binnenrotte",
      "x-plumb-sha256": await sha256(data),
      ...headers,
    },
  });
}

function isEvidence(value: unknown): value is Evidence {
  return typeof value === "object" && value !== null && "sha256" in value && "provenance" in value;
}

function isCase(value: unknown): value is Case {
  return typeof value === "object" && value !== null && "claims" in value && Array.isArray(value.claims);
}

async function caseAt(path: string): Promise<Case> {
  const body: unknown = await (await exports.default.fetch(`${BASE}${path}`)).json();
  if (!isCase(body)) throw new Error(`Not a case: ${JSON.stringify(body).slice(0, 200)}`);
  return body;
}

async function evidenceOf(response: Response): Promise<Evidence> {
  const body: unknown = await response.json();
  if (!isEvidence(body)) throw new Error(`Not evidence: ${JSON.stringify(body)}`);
  return body;
}

describe("evidence uploads", () => {
  it("stores a photo once by hash, reads its metadata and keeps its position private", async () => {
    const photo = bytes(PHOTO_JPG);
    const declared = base64url(JSON.stringify({ time: { at: Date.UTC(2026, 2, 14, 13, 2, 0), uncertaintyS: 60 } }));
    const response = await upload(photo, { "x-plumb-declared": declared });
    expect(response.status).toBe(201);
    const record = await evidenceOf(response);
    expect(record.sha256).toBe(await sha256(photo));
    expect(record.provenance?.find((r) => r.rung === "integrity")?.status).toBe("pass");
    expect(record.provenance?.find((r) => r.rung === "metadata")?.status).toBe("pass");
    expect(record.extracted?.device).toBe("Plumb Fixture");
    expect(JSON.stringify(record)).not.toContain("51.92");

    const again = await upload(photo);
    expect(again.status).toBe(200);
    expect((await evidenceOf(again)).duplicateOf).toBe(record.sha256);

    const listed: unknown = await (await exports.default.fetch(`${BASE}/v1/cases/binnenrotte/evidence`)).json();
    expect(JSON.stringify(listed)).toContain(record.sha256);
  });

  it("serves only a stripped public copy", async () => {
    const photo = bytes(PHOTO_JPG);
    const record = await evidenceOf(await upload(photo));
    const file = await exports.default.fetch(`${BASE}/v1/evidence/${record.sha256}/file`);
    expect(file.status).toBe(200);
    const served = new Uint8Array(await file.arrayBuffer());
    expect(served.length).toBeLessThan(photo.length);
    expect(new TextDecoder("latin1").decode(served)).not.toContain("Plumb");
  });

  it("rejects a body that does not match its declared hash", async () => {
    const photo = bytes(PHOTO_JPG);
    const response = await upload(photo, { "x-plumb-sha256": "0".repeat(64) });
    expect(response.status).toBe(422);
    expect(await response.text()).toContain("not the declared");
    const missing = await exports.default.fetch(`${BASE}/v1/evidence/${"0".repeat(64)}`);
    expect(missing.status).toBe(404);
  });

  it("explains bad requests", async () => {
    const photo = bytes(PHOTO_JPG);
    expect((await upload(photo, { "x-plumb-case": "nowhere" })).status).toBe(404);
    expect((await upload(photo, { "content-type": "application/x-msdownload" })).status).toBe(415);
    expect((await upload(photo, { "x-plumb-sha256": "abc" })).status).toBe(400);
    expect((await upload(photo, { "x-plumb-declared": base64url('{"time":"soon"}') })).status).toBe(422);
  });
});

describe("cases and claims", () => {
  it("lists and opens cases", async () => {
    const list: unknown = await (await exports.default.fetch(`${BASE}/v1/cases`)).json();
    expect(JSON.stringify(list)).toContain("binnenrotte");
    const opened = await caseAt("/v1/cases/binnenrotte");
    expect(opened.claims.length).toBeGreaterThan(0);
    expect((await exports.default.fetch(`${BASE}/v1/cases/nowhere`)).status).toBe(404);
  });

  it("accepts a claim from a post, validated against the contract", async () => {
    const claim = {
      id: "post-1",
      statement: "Saw him at Blaak at 14:06",
      source: "source:bridge",
      assertion: {
        type: "presence",
        subject: "suspect",
        place: { position: [4.4867, 51.9196], uncertaintyM: 50 },
        time: { at: Date.UTC(2026, 2, 14, 13, 6), uncertaintyS: 120 },
        arrival: "foot",
      },
    };
    const post = (body: unknown): Promise<Response> =>
      exports.default.fetch(`${BASE}/v1/cases/binnenrotte/claims`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      });
    expect((await post(claim)).status).toBe(201);
    expect((await post(claim)).status).toBe(409);
    expect((await post({ ...claim, id: "post-2", source: "source:nobody" })).status).toBe(422);
    expect((await post({ ...claim, id: "post-3", assertion: { type: "teleport" } })).status).toBe(422);
    const opened = await caseAt("/v1/cases/binnenrotte");
    expect(opened.claims.some((c) => c.id === "post-1")).toBe(true);
  });
});
