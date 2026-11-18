/**
 * Renders a reenactment: a RenderJob (see schemas/render-job.schema.json) in, an MP4 out.
 *
 *   node render/render.ts job.json                 # the whole video
 *   node render/render.ts job.json --frames 0:60   # a slice, for quick checks
 *   node render/render.ts job.json --still 120 --out frame.png
 *
 * It builds the render page, serves it with the scene's stage data, steps headless
 * Chromium through every frame and encodes them with ffmpeg. Set PLUMB_CHROMIUM to use
 * a specific Chromium build.
 */
import { spawn } from "node:child_process";
import { createReadStream } from "node:fs";
import { mkdtemp, readFile, rm, stat } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, normalize, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { build } from "vite";
import type { RenderJob, SceneSpec } from "../src/contract.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));

const MEDIA_TYPES: Record<string, string> = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".css": "text/css",
  ".json": "application/json",
  ".bin": "application/octet-stream",
  ".wasm": "application/wasm",
  ".svg": "image/svg+xml",
  ".png": "image/png",
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Checks the fields the renderer relies on; the rest is the engine's contract. */
export function isRenderJob(value: unknown): value is RenderJob {
  if (!isRecord(value) || typeof value.output !== "string" || !isRecord(value.scene)) return false;
  const scene = value.scene;
  return (
    typeof scene.watermark === "string" &&
    scene.watermark.length > 0 &&
    typeof scene.durationS === "number" &&
    typeof scene.fps === "number" &&
    Array.isArray(scene.size) &&
    isRecord(scene.stage) &&
    isRecord(scene.verdict) &&
    Array.isArray(scene.camera) &&
    Array.isArray(scene.actors)
  );
}

/** The directory the page may fetch stage data from, as `/stage/…`. */
function stageDirectory(scene: SceneSpec): string {
  return dirname(scene.stage.type === "streets" ? scene.stage.streets : scene.stage.incident);
}

function serve(site: string, stage: string): Promise<{ server: Server; origin: string }> {
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://localhost");
    const [base, relative] = url.pathname.startsWith("/stage/")
      ? [stage, url.pathname.slice("/stage/".length)]
      : [site, url.pathname === "/" ? "render.html" : url.pathname.slice(1)];
    const path = normalize(join(base, decodeURIComponent(relative)));
    if (!path.startsWith(base + sep) && path !== base) {
      response.writeHead(403).end();
      return;
    }
    stat(path).then(
      (info) => {
        if (!info.isFile()) throw new Error("not a file");
        response.writeHead(200, { "Content-Type": MEDIA_TYPES[extname(path)] ?? "application/octet-stream" });
        createReadStream(path).pipe(response);
      },
      () => response.writeHead(404).end(),
    );
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      resolve({ server, origin: `http://127.0.0.1:${port}` });
    });
  });
}

function run(command: string, args: readonly string[]): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { stdio: ["ignore", "ignore", "pipe"] });
    let stderr = "";
    child.stderr.on("data", (chunk: Buffer) => (stderr += chunk.toString()));
    child.on("error", reject);
    child.on("close", (code) =>
      code === 0 ? resolve() : reject(new Error(`${command} exited ${code}: ${stderr.slice(-2000)}`)),
    );
  });
}

export interface RenderOptions {
  /** Half-open frame range to render; the whole video by default. */
  readonly frames?: readonly [number, number];
  /** Render only this frame, as a PNG at `output`. */
  readonly still?: number;
}

/** Renders `job`, writing the MP4 (or the still PNG) to `job.output`. */
export async function renderJob(job: RenderJob, options: RenderOptions = {}): Promise<string> {
  const work = await mkdtemp(join(tmpdir(), "plumb-render-"));
  const site = join(work, "site");
  const frames = join(work, "frames");
  await build({ root: ROOT, logLevel: "warn", build: { outDir: site, emptyOutDir: true } });
  const { server, origin } = await serve(site, resolve(stageDirectory(job.scene)));
  const browser = await chromium.launch({
    executablePath: process.env.PLUMB_CHROMIUM,
    args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
  });
  try {
    const [width, height] = job.scene.size;
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(`${origin}/render.html`);
    await page.waitForFunction(() => document.documentElement.dataset.ready === "true");
    const { frames: total } = await page.evaluate(([scene, base]) => window.__plumbRender.load(scene, { base }), [
      job.scene,
      `${origin}/stage/`,
    ] as const);
    if (errors.length > 0) throw new Error(`The render page failed: ${errors.join("; ")}`);
    const app = page.locator("#app");

    if (options.still !== undefined) {
      await page.evaluate((n) => window.__plumbRender.frame(n), options.still);
      await app.screenshot({ path: job.output });
      return job.output;
    }

    const [first, end] = options.frames ?? [0, total];
    await run("mkdir", ["-p", frames]);
    for (let n = first; n < Math.min(end, total); n++) {
      await page.evaluate((frame) => window.__plumbRender.frame(frame), n);
      // High-quality JPEG frames capture and encode several times faster than PNG at 1080p.
      await app.screenshot({
        path: join(frames, `frame_${String(n - first).padStart(5, "0")}.jpg`),
        type: "jpeg",
        quality: 95,
      });
      if (errors.length > 0) throw new Error(`Frame ${n} failed: ${errors.join("; ")}`);
    }
    await run("ffmpeg", [
      "-y",
      "-loglevel",
      "error",
      "-framerate",
      String(job.scene.fps),
      "-i",
      join(frames, "frame_%05d.jpg"),
      "-c:v",
      "libx264",
      "-pix_fmt",
      "yuv420p",
      "-crf",
      "18",
      "-movflags",
      "+faststart",
      job.output,
    ]);
    return job.output;
  } finally {
    await browser.close();
    server.close();
    await rm(work, { recursive: true, force: true });
  }
}

function parseArgs(argv: readonly string[]): { jobPath: string; options: RenderOptions; out: string | undefined } {
  const [jobPath, ...rest] = argv;
  if (!jobPath) throw new Error("usage: node render/render.ts job.json [--frames a:b] [--still n --out file.png]");
  let frames: [number, number] | undefined;
  let still: number | undefined;
  let out: string | undefined;
  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i];
    const value = rest[++i];
    if (value === undefined) throw new Error(`${flag} needs a value`);
    if (flag === "--frames") {
      const [a, b] = value.split(":").map(Number);
      if (!Number.isInteger(a) || !Number.isInteger(b)) throw new Error("--frames takes start:end");
      frames = [a!, b!];
    } else if (flag === "--still") {
      still = Number(value);
    } else if (flag === "--out") {
      out = value;
    } else {
      throw new Error(`unknown flag ${flag}`);
    }
  }
  return { jobPath, options: { frames, still }, out };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { jobPath, options, out } = parseArgs(process.argv.slice(2));
  const job: unknown = JSON.parse(await readFile(jobPath, "utf8"));
  if (!isRenderJob(job)) throw new Error(`${jobPath} is not a render job`);
  const output = await renderJob(out ? { ...job, output: out } : job, options);
  console.log(`Rendered ${output}`);
}
