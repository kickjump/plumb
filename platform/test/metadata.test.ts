import { describe, expect, it } from "vitest";
import { metadataRung, readMetadata, stripJpeg, stripPng } from "../src/metadata.ts";
import { bytes, PHOTO_JPG, PLAIN_PNG } from "./fixtures.ts";

const BLAST: [number, number] = [4.487061, 51.921067];
const CAPTURED = Date.UTC(2026, 2, 14, 13, 2, 30);

describe("embedded metadata", () => {
  it("reads a zoned capture time, the device and a private position", async () => {
    const read = await readMetadata(bytes(PHOTO_JPG));
    expect(read.extracted.time?.at).toBe(CAPTURED);
    expect(read.extracted.device).toBe("Plumb Fixture");
    expect(read.place?.position[0]).toBeCloseTo(BLAST[0], 5);
    expect(read.place?.position[1]).toBeCloseTo(BLAST[1], 5);
    expect(read.extracted).not.toHaveProperty("place");
  });

  it("grades metadata against what the uploader declared", async () => {
    const read = await readMetadata(bytes(PHOTO_JPG));
    expect(metadataRung(read, {}).status).toBe("inconclusive");
    expect(metadataRung(read, { time: { at: CAPTURED + 30_000 }, place: { position: BLAST } }).status).toBe("pass");
    const wrong = metadataRung(read, { time: { at: CAPTURED + 3_600_000 } });
    expect(wrong.status).toBe("fail");
    expect(wrong.note).toContain("60 min");
  });

  it("finds nothing in a file without metadata", async () => {
    const read = await readMetadata(new Uint8Array([1, 2, 3]));
    expect(read).toEqual({ extracted: {}, place: null });
  });
});

describe("stripping before anything is served", () => {
  it("removes EXIF, GPS and comments from a JPEG and keeps it a JPEG", async () => {
    const stripped = stripJpeg(bytes(PHOTO_JPG));
    const read = await readMetadata(stripped);
    expect(read.place).toBeNull();
    expect(read.extracted).toEqual({});
    expect(new TextDecoder("latin1").decode(stripped)).not.toContain("private note");
    expect([stripped[0], stripped[1], stripped.at(-2), stripped.at(-1)]).toEqual([0xff, 0xd8, 0xff, 0xd9]);
  });

  it("removes text chunks from a PNG", () => {
    const original = bytes(PLAIN_PNG);
    expect(new TextDecoder("latin1").decode(original)).toContain("secret");
    const stripped = stripPng(original);
    expect(new TextDecoder("latin1").decode(stripped)).not.toContain("secret");
    expect(new TextDecoder("latin1").decode(stripped.subarray(-8, -4))).toBe("IEND");
  });

  it("refuses files that are not what they claim", () => {
    expect(() => stripJpeg(bytes(PLAIN_PNG))).toThrow(/Not a JPEG/);
    expect(() => stripPng(bytes(PHOTO_JPG))).toThrow(/Not a PNG/);
  });
});
