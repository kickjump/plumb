import { applyD1Migrations, type D1Migration } from "cloudflare:test";
import { env } from "cloudflare:workers";
import binnenrotte from "../../cases/binnenrotte/case.json";

declare global {
  namespace Cloudflare {
    interface Env {
      TEST_MIGRATIONS: D1Migration[];
    }
    interface GlobalProps {
      mainModule: typeof import("../src/index.ts");
    }
  }
}

await applyD1Migrations(env.DB, env.TEST_MIGRATIONS);
await env.DB.prepare("INSERT OR REPLACE INTO cases (id, title, body) VALUES (?, ?, ?)")
  .bind(binnenrotte.id, binnenrotte.title, JSON.stringify(binnenrotte))
  .run();
