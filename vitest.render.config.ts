import { defineConfig } from "vitest/config";

/** The renderer suite drives headless Chromium and ffmpeg; it runs through `pnpm test:render`. */
export default defineConfig({
  test: { include: ["tests/render/**/*.test.ts"], testTimeout: 300_000, hookTimeout: 60_000 },
});
