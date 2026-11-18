import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { isRenderJob, renderJob } from "../../render/render.ts";
import type { RenderJob } from "../../src/contract.ts";

const ROOT = new URL("../../", import.meta.url);

/** The 3D wildfire stage needs no network, so these renders are fully reproducible. */
function bobcatJob(output: string): RenderJob {
  const scene: unknown = JSON.parse(
    execFileSync("cargo", ["run", "-q", "-p", "plumb-cli", "--", "--cases", "cases", "scene", "bobcat/reported"], {
      cwd: ROOT,
      encoding: "utf8",
    }),
  );
  const job: unknown = { scene, output };
  if (!isRenderJob(job)) throw new Error("plumb scene did not produce a render job");
  // Small frames keep the suite quick; the drawing is resolution-independent.
  return { ...job, scene: { ...job.scene, size: [640, 360] } };
}

describe("the reenactment renderer", () => {
  let work = "";
  beforeAll(async () => {
    work = await mkdtemp(join(tmpdir(), "plumb-render-test-"));
  });
  afterAll(async () => {
    await rm(work, { recursive: true, force: true });
  });

  it("draws the same pixels for the same frame", async () => {
    const hash = async (name: string): Promise<string> => {
      const path = await renderJob(bobcatJob(join(work, name)), { still: 240 });
      return createHash("sha256").update(readFileSync(path)).digest("hex");
    };
    expect(await hash("a.png")).toBe(await hash("b.png"));
  });

  it("encodes a playable MP4 at the scene's size and frame rate", async () => {
    const output = await renderJob(bobcatJob(join(work, "clip.mp4")), { frames: [0, 60] });
    const probe = execFileSync(
      "ffprobe",
      [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,codec_name,nb_frames",
        "-of",
        "json",
        output,
      ],
      { encoding: "utf8" },
    );
    expect(JSON.parse(probe)).toMatchObject({
      streams: [{ codec_name: "h264", width: 640, height: 360, nb_frames: "60" }],
    });
  });
});
