/**
 * Prints SQL that loads the bundled cases (../cases/<id>/case.json) into D1.
 *
 *   node scripts/seed.ts > .wrangler/seed.sql
 *   wrangler d1 execute plumb --local --file .wrangler/seed.sql
 */
import { readdir, readFile } from "node:fs/promises";

const CASES = new URL("../../cases/", import.meta.url);

function sql(text: string): string {
  return `'${text.replaceAll("'", "''")}'`;
}

function isCase(value: unknown): value is { id: string; title: string } {
  return typeof value === "object" && value !== null && "id" in value && "title" in value;
}

const statements: string[] = [];
for (const entry of (await readdir(CASES, { withFileTypes: true }))
  .filter((e) => e.isDirectory())
  .sort((a, b) => a.name.localeCompare(b.name))) {
  const text = await readFile(new URL(`${entry.name}/case.json`, CASES), "utf8");
  const parsed: unknown = JSON.parse(text);
  if (!isCase(parsed)) throw new Error(`${entry.name}/case.json is not a case`);
  // World files are local to the repository; the platform stores the case's evidence and claims.
  statements.push(
    `INSERT OR REPLACE INTO cases (id, title, body) VALUES (${sql(parsed.id)}, ${sql(parsed.title)}, ${sql(JSON.stringify(parsed))});`,
  );
}
console.log(statements.join("\n"));
