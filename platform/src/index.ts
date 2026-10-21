/**
 * Plumb's public evidence API. Uploads are stored once, by SHA-256, and weighed on the
 * verification ladder; nothing an uploader says is trusted on its own, and nothing that
 * could locate them is served.
 */
import { Validator, type Schema } from "@cfworker/json-schema";
import { Hono, type Context } from "hono";
import type { Case, Claim, Declared, Evidence, EvidenceKind } from "../../src/contract.ts";
import caseSchema from "../../schemas/case.schema.json";
import { METADATA_WINDOW, metadataRung, readMetadata, stripJpeg, stripPng } from "./metadata.ts";

/** Largest upload accepted, bytes. Matches the CLI's limit. Not exported: workerd treats every
 * export of the main module as a handler. */
const MAX_BYTES = 100 * 1024 * 1024;
/** Largest image the platform will strip and serve publicly, bytes. */
const MAX_PUBLIC_IMAGE_BYTES = 20 * 1024 * 1024;

const MEDIA_KINDS: Record<string, EvidenceKind> = {
  "image/jpeg": "image",
  "image/png": "image",
  "image/webp": "image",
  "image/heic": "image",
  "video/mp4": "video",
  "video/quicktime": "video",
  "video/webm": "video",
  "audio/mpeg": "audio",
  "audio/wav": "audio",
  "image/tiff": "satellite",
  "application/pdf": "document",
  "text/html": "article",
  "application/json": "post",
  "application/octet-stream": "document",
};

/**
 * Checks a value against a contract type's generated JSON Schema: one source of truth with
 * the Rust engine. `errors` explains a failure in terms of the input.
 */
interface Contract<T> {
  is(value: unknown): value is T;
  errors(value: unknown): string;
}

function isSchema(value: unknown): value is Schema {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function toSchema(value: unknown): Schema {
  if (!isSchema(value)) throw new Error("schemas/case.schema.json is not a schema object");
  return value;
}

const CASE_SCHEMA = toSchema(caseSchema);

function contract<T>(definition: string | null): Contract<T> {
  const validator = new Validator(
    definition === null ? CASE_SCHEMA : { $ref: `#/$defs/${definition}`, $defs: caseSchema.$defs },
    "2020-12",
    false,
  );
  return {
    is: (value): value is T => validator.validate(value).valid,
    errors: (value) =>
      validator
        .validate(value)
        .errors.map((e) => `${e.instanceLocation} ${e.error}`)
        .join("; "),
  };
}

const CaseContract = contract<Case>(null);
const ClaimContract = contract<Claim>("Claim");
const DeclaredContract = contract<Declared>("Declared");
const EvidenceContract = contract<Evidence>("Evidence");

/** Parses stored JSON, refusing anything that no longer matches the contract. */
function stored<T>(text: string, shape: Contract<T>, what: string): T {
  const value: unknown = JSON.parse(text);
  if (!shape.is(value)) throw new Error(`Stored ${what} no longer matches the contract: ${shape.errors(value)}`);
  return value;
}

type Env = { Bindings: Cloudflare.Env };
type AppContext = Context<Env>;

class ApiError extends Error {
  constructor(
    readonly status: 400 | 403 | 404 | 409 | 411 | 413 | 415 | 422 | 429,
    message: string,
  ) {
    super(message);
  }
}

function fail(c: AppContext, error: ApiError): Response {
  return c.json({ error: error.message }, error.status);
}

function decodeDeclared(header: string | undefined): Declared {
  if (!header) return {};
  let value: unknown;
  try {
    value = JSON.parse(
      new TextDecoder().decode(
        Uint8Array.from(atob(header.replace(/-/g, "+").replace(/_/g, "/")), (ch) => ch.charCodeAt(0)),
      ),
    );
  } catch {
    throw new ApiError(400, "x-plumb-declared must be base64url-encoded JSON");
  }
  if (!DeclaredContract.is(value)) throw new ApiError(422, `declared: ${DeclaredContract.errors(value)}`);
  return value;
}

async function limitWrites(c: AppContext): Promise<void> {
  const key = c.req.header("cf-connecting-ip") ?? "unknown";
  const { success } = await c.env.WRITES.limit({ key });
  if (!success) throw new ApiError(429, "Too many uploads from this address; try again in a minute.");
}

async function loadCase(c: AppContext, id: string): Promise<Case> {
  const row = await c.env.DB.prepare("SELECT body FROM cases WHERE id = ?").bind(id).first<{ body: string }>();
  if (!row) throw new ApiError(404, `No case ${id}`);
  return stored(row.body, CaseContract, `case ${id}`);
}

async function evidenceRecord(c: AppContext, sha256: string): Promise<Evidence | null> {
  const row = await c.env.DB.prepare("SELECT body FROM evidence WHERE sha256 = ?")
    .bind(sha256)
    .first<{ body: string }>();
  return row ? stored(row.body, EvidenceContract, `evidence ${sha256}`) : null;
}

/** Streams the body into R2 while hashing it; deletes the object if the hash disagrees. */
async function store(c: AppContext, sha256: string, length: number, mediaType: string): Promise<void> {
  const body = c.req.raw.body;
  if (!body) throw new ApiError(400, "Empty body");
  const [toHash, toStore] = body.tee();
  const digest = new crypto.DigestStream("SHA-256");
  const sized = new FixedLengthStream(length);
  const key = `evidence/${sha256}`;
  const [hash] = await Promise.all([
    toHash.pipeTo(digest).then(() => digest.digest),
    toStore.pipeTo(sized.writable),
    c.env.EVIDENCE.put(key, sized.readable, { httpMetadata: { contentType: mediaType } }),
  ]);
  const actual = [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, "0")).join("");
  if (actual !== sha256) {
    await c.env.EVIDENCE.delete(key);
    throw new ApiError(422, `Body hashes to ${actual}, not the declared ${sha256}`);
  }
}

const app = new Hono<Env>();

app.onError((error, c) => {
  if (error instanceof ApiError) return fail(c, error);
  console.error(JSON.stringify({ message: "unhandled", error: String(error), path: c.req.path }));
  return c.json({ error: "Internal error" }, 500);
});

app.get("/v1/cases", async (c) => {
  const { results } = await c.env.DB.prepare("SELECT id, title FROM cases ORDER BY id").all<{
    id: string;
    title: string;
  }>();
  return c.json({ cases: results });
});

app.get("/v1/cases/:id", async (c) => {
  const id = c.req.param("id");
  const base = await loadCase(c, id);
  const evidence = await c.env.DB.prepare("SELECT body FROM evidence WHERE case_id = ? ORDER BY received_at")
    .bind(id)
    .all<{ body: string }>();
  const claims = await c.env.DB.prepare("SELECT body FROM claims WHERE case_id = ? ORDER BY received_at")
    .bind(id)
    .all<{ body: string }>();
  const merged: Case = {
    ...base,
    evidence: [...(base.evidence ?? []), ...evidence.results.map((r) => stored(r.body, EvidenceContract, "evidence"))],
    claims: [...base.claims, ...claims.results.map((r) => stored(r.body, ClaimContract, "claim"))],
  };
  return c.json(merged);
});

app.get("/v1/cases/:id/evidence", async (c) => {
  const id = c.req.param("id");
  await loadCase(c, id);
  const { results } = await c.env.DB.prepare("SELECT body FROM evidence WHERE case_id = ? ORDER BY received_at")
    .bind(id)
    .all<{ body: string }>();
  return c.json({ evidence: results.map((r) => stored(r.body, EvidenceContract, "evidence")) });
});

app.post("/v1/cases/:id/claims", async (c) => {
  await limitWrites(c);
  const caseId = c.req.param("id");
  const found = await loadCase(c, caseId);
  const value: unknown = await c.req.json().catch(() => {
    throw new ApiError(400, "Body must be JSON");
  });
  if (!ClaimContract.is(value)) throw new ApiError(422, ClaimContract.errors(value));
  const claim = value;
  if (!found.sources.some((source) => source.id === claim.source)) {
    throw new ApiError(
      422,
      `Claim cites unknown source ${claim.source}; sources: ${found.sources.map((s) => s.id).join(", ")}`,
    );
  }
  if (found.claims.some((existing) => existing.id === claim.id))
    throw new ApiError(409, `Claim ${claim.id} already exists`);
  const inserted = await c.env.DB.prepare(
    "INSERT OR IGNORE INTO claims (case_id, id, received_at, body) VALUES (?, ?, ?, ?)",
  )
    .bind(caseId, claim.id, Date.now(), JSON.stringify(claim))
    .run();
  if (inserted.meta.changes === 0) throw new ApiError(409, `Claim ${claim.id} already exists`);
  return c.json(claim, 201);
});

app.post("/v1/evidence", async (c) => {
  await limitWrites(c);
  const caseId = c.req.header("x-plumb-case");
  const sha256 = c.req.header("x-plumb-sha256")?.toLowerCase();
  const mediaType = (c.req.header("content-type") ?? "application/octet-stream").split(";")[0]!.trim();
  const length = Number(c.req.header("content-length"));
  if (!caseId) throw new ApiError(400, "x-plumb-case is required");
  if (!sha256 || !/^[0-9a-f]{64}$/.test(sha256)) throw new ApiError(400, "x-plumb-sha256 must be 64 hex characters");
  if (!Number.isInteger(length) || length <= 0) throw new ApiError(411, "content-length is required");
  if (length > MAX_BYTES) throw new ApiError(413, `Uploads are limited to ${MAX_BYTES} bytes`);
  const kind = MEDIA_KINDS[mediaType];
  if (!kind) throw new ApiError(415, `Unsupported media type ${mediaType}`);
  const declared = decodeDeclared(c.req.header("x-plumb-declared"));
  await loadCase(c, caseId);

  const existing = await evidenceRecord(c, sha256);
  if (existing) {
    await c.req.raw.body?.cancel();
    return c.json({ ...existing, duplicateOf: sha256 }, 200);
  }

  await store(c, sha256, length, mediaType);
  const head = await c.env.EVIDENCE.get(`evidence/${sha256}`, { range: { offset: 0, length: METADATA_WINDOW } });
  const metadata =
    kind === "image" && head
      ? await readMetadata(new Uint8Array(await head.arrayBuffer()))
      : { extracted: {}, place: null };
  const record: Evidence = {
    sha256,
    kind,
    mediaType,
    bytes: length,
    caseId,
    receivedAt: Date.now(),
    declared,
    extracted: metadata.extracted,
    provenance: [
      { rung: "integrity", status: "pass", note: `SHA-256 verified on receipt; stored once as evidence/${sha256}.` },
      kind === "image"
        ? metadataRung(metadata, declared)
        : { rung: "metadata", status: "not-run", note: `Metadata reading for ${kind} is not built yet.` },
      { rung: "physics", status: "not-run", note: "Shadow and scale checks run in the engine, not on upload yet." },
      { rung: "corroboration", status: "not-run", note: "Not yet compared with satellites, weather or other uploads." },
      { rung: "recycling", status: "not-run", note: "Not yet searched for earlier copies." },
      {
        rung: "synthetic",
        status: "not-run",
        note: "No synthetic-media detector runs yet; it would never decide alone.",
      },
    ],
  };
  await c.env.DB.prepare(
    "INSERT INTO evidence (sha256, case_id, received_at, body, private_place) VALUES (?, ?, ?, ?, ?)",
  )
    .bind(
      sha256,
      caseId,
      record.receivedAt,
      JSON.stringify(record),
      metadata.place ? JSON.stringify(metadata.place) : null,
    )
    .run();
  console.log(JSON.stringify({ message: "evidence stored", sha256, caseId, kind, bytes: length }));
  return c.json(record, 201);
});

app.get("/v1/evidence/:sha256", async (c) => {
  const record = await evidenceRecord(c, c.req.param("sha256").toLowerCase());
  if (!record) throw new ApiError(404, "No such evidence");
  return c.json(record);
});

/** The public copy: images with location and other metadata removed. Nothing else is served. */
app.get("/v1/evidence/:sha256/file", async (c) => {
  const sha256 = c.req.param("sha256").toLowerCase();
  const record = await evidenceRecord(c, sha256);
  if (!record) throw new ApiError(404, "No such evidence");
  const strip = record.mediaType === "image/jpeg" ? stripJpeg : record.mediaType === "image/png" ? stripPng : null;
  if (!strip) {
    throw new ApiError(
      415,
      `Public copies of ${record.mediaType} are not served until their metadata can be stripped.`,
    );
  }
  if (record.bytes > MAX_PUBLIC_IMAGE_BYTES) throw new ApiError(413, "Image too large to serve publicly");
  const object = await c.env.EVIDENCE.get(`evidence/${sha256}`);
  if (!object) throw new ApiError(404, "Evidence file is missing");
  const cleaned = strip(new Uint8Array(await object.arrayBuffer()));
  return new Response(cleaned, {
    headers: { "content-type": record.mediaType, "cache-control": "public, max-age=86400, immutable" },
  });
});

app.notFound((c) => c.json({ error: "Not found" }, 404));

export default app;
