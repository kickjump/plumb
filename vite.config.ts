import { defineConfig } from "vitest/config";

export default defineConfig({
  // MapLibre v6 ships its worker as a separate ES module. It is bundled through
  // `?worker&url` (see src/main.ts), so pre-bundling must not relocate the package.
  optimizeDeps: { exclude: ["maplibre-gl"] },
  worker: { format: "es" },
  build: { target: "es2023" },
  // The WASM parity suite needs `pnpm wasm` first; it runs through `pnpm test:wasm`.
  test: { exclude: ["**/node_modules/**", "tests/wasm/**"] },
});
