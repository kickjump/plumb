import { defineConfig } from "vitest/config";

export default defineConfig({
  // MapLibre v6 ships its worker as a separate ES module. It is bundled through
  // `?worker&url` (see src/main.ts), so pre-bundling must not relocate the package.
  optimizeDeps: { exclude: ["maplibre-gl"] },
  worker: { format: "es" },
  build: { target: "es2023" },
  // Suites with their own runtimes run separately: `pnpm test:wasm`, and `platform/` (Workers).
  test: { exclude: ["**/node_modules/**", "tests/wasm/**", "platform/**"] },
});
