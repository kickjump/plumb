import { defineConfig } from "vitest/config";

/** Runs only the WASM parity suite, after `pnpm wasm` has built `pkg/plumb-wasm`. */
export default defineConfig({ test: { include: ["tests/wasm/**/*.test.ts"] } });
