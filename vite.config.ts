import { defineConfig } from "vitest/config";

export default defineConfig({
  // MapLibre v6 ships its worker as a separate ES module. It is bundled through
  // `?worker&url` (see src/main.ts), so pre-bundling must not relocate the package.
  optimizeDeps: { exclude: ["maplibre-gl"] },
  worker: { format: "es" },
  build: {
    target: "es2023",
    // The reenactment page is a second entry, driven headless by render/render.ts.
    rollupOptions: { input: { main: "index.html", render: "render.html" } },
  },
  // Suites with their own tools or runtimes run separately: `pnpm test:wasm`,
  // `pnpm test:render`, and `platform/` (Workers).
  test: { exclude: ["**/node_modules/**", "tests/wasm/**", "tests/render/**", "platform/**"] },
});
