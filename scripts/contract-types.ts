/**
 * Generates `src/contract.ts` from the JSON Schemas in `schemas/`, which are in
 * turn generated from the Rust types in `crates/plumb-core/src/model.rs`.
 * TypeScript never defines contract shapes by hand.
 *
 *   node scripts/contract-types.ts          # write src/contract.ts
 *   node scripts/contract-types.ts --check  # fail if it is stale
 */
import { readFile, readdir, writeFile } from "node:fs/promises";
import { compile, type JSONSchema } from "json-schema-to-typescript";
import { format, resolveConfig } from "prettier";

const SCHEMAS = new URL("../schemas/", import.meta.url);
const OUTPUT = new URL("../src/contract.ts", import.meta.url);
const HEADER = `/**
 * Plumb contract types, generated from schemas/*.schema.json by
 * scripts/contract-types.ts. Do not edit by hand: change the Rust types in
 * crates/plumb-core/src/model.rs and regenerate.
 */
/* eslint-disable */
`;

function isSchema(value: unknown): value is JSONSchema {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Rewrites the two draft 2020-12 habits of schemars that json-schema-to-typescript
 * mistranslates: tuple `prefixItems` (draft-07 spells them as an `items` array) and
 * keywords beside `$ref` (field docs), which make it mint a copy of the type per field.
 */
function normalise(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(normalise);
  if (typeof value !== "object" || value === null) return value;
  const entries = Object.entries(value).map(([key, inner]) => [key, normalise(inner)] as const);
  const node = Object.fromEntries(entries);
  if ("$ref" in node) return { $ref: node.$ref };
  if ("prefixItems" in node) {
    const { prefixItems, ...rest } = node;
    return { ...rest, items: prefixItems, additionalItems: false };
  }
  return node;
}

const files = (await readdir(SCHEMAS)).filter((name) => name.endsWith(".schema.json")).sort();
const seen = new Set<string>();
const chunks: string[] = [];
for (const file of files) {
  const schema = normalise(JSON.parse(await readFile(new URL(file, SCHEMAS), "utf8")));
  if (!isSchema(schema)) throw new Error(`${file} is not a JSON Schema object`);
  const typescript = await compile(schema, file, {
    bannerComment: "",
    additionalProperties: false,
    strictIndexSignatures: true,
  });
  // Shared definitions appear in several root schemas; keep the first copy of each.
  // Split before each declaration, keeping its doc comment with it.
  for (const declaration of typescript.split(/(?<!\*\/)\n(?=(?:\/\*\*(?:(?!\*\/)[\s\S])*\*\/\n+)?export )/)) {
    const name = /^export (?:interface|type) (\w+)/m.exec(declaration)?.[1];
    if (!name || seen.has(name)) continue;
    seen.add(name);
    chunks.push(declaration.trim());
  }
}

const config = await resolveConfig(OUTPUT);
const text = await format(`${HEADER}\n${chunks.join("\n\n")}\n`, { ...config, parser: "typescript" });

if (process.argv.includes("--check")) {
  const current = await readFile(OUTPUT, "utf8").catch(() => "");
  if (current !== text) {
    console.error("src/contract.ts is stale: run `pnpm contract`");
    process.exit(1);
  }
} else {
  await writeFile(OUTPUT, text);
  console.log(`Wrote ${OUTPUT.pathname} (${seen.size} types)`);
}
