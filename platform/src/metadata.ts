/**
 * Embedded metadata: read for the verification ladder, then stripped before any copy is
 * served publicly. Capture positions identify where an uploader stood, so they never leave
 * the platform.
 */
import exifr from "exifr";
import type { Declared, Extracted, Place, RungResult, When } from "../../src/contract.ts";

/** Bytes read from the start of a file to find its metadata. */
export const METADATA_WINDOW = 512 * 1024;

export interface ReadMetadata {
  /** Safe to publish: time and device. */
  readonly extracted: Extracted;
  /** Capture position: kept private. */
  readonly place: Place | null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** "+02:00" → minutes east of UTC. */
function offsetMinutes(offset: unknown): number | null {
  if (typeof offset !== "string") return null;
  const match = /^([+-])(\d{2}):(\d{2})$/.exec(offset);
  if (!match) return null;
  const sign = match[1] === "-" ? -1 : 1;
  return sign * (Number(match[2]) * 60 + Number(match[3]));
}

/**
 * EXIF capture time is wall-clock time without a zone. It is only an instant when the
 * camera also wrote `OffsetTimeOriginal`; otherwise it is reported as unknown.
 */
function captureTime(tags: Record<string, unknown>): When | null {
  const raw = tags.DateTimeOriginal;
  const offset = offsetMinutes(tags.OffsetTimeOriginal ?? tags.OffsetTime);
  if (!(raw instanceof Date) || offset === null) return null;
  // Workers run in UTC, so exifr revives a zoneless EXIF time as that wall-clock time in UTC.
  return { at: raw.getTime() - offset * 60_000, uncertaintyS: 1 };
}

export async function readMetadata(bytes: Uint8Array): Promise<ReadMetadata> {
  let tags: unknown;
  try {
    tags = await exifr.parse(bytes, { gps: true, tiff: true, exif: true, reviveValues: true });
  } catch {
    // Not a format exifr understands, or no metadata block at all.
    tags = undefined;
  }
  if (!isRecord(tags)) return { extracted: {}, place: null };
  const make = typeof tags.Make === "string" ? tags.Make.trim() : "";
  const model = typeof tags.Model === "string" ? tags.Model.trim() : "";
  const device = [make, model].filter(Boolean).join(" ");
  const time = captureTime(tags);
  const latitude = tags.latitude;
  const longitude = tags.longitude;
  const place: Place | null =
    typeof latitude === "number" &&
    typeof longitude === "number" &&
    Number.isFinite(latitude) &&
    Number.isFinite(longitude)
      ? { position: [longitude, latitude], uncertaintyM: 30 }
      : null;
  return {
    extracted: { ...(time ? { time } : {}), ...(device ? { device } : {}) },
    place,
  };
}

const METRES_PER_DEGREE = 111_320;

function metresBetween(a: Place, b: Place): number {
  const cos = Math.cos((((a.position[1] + b.position[1]) / 2) * Math.PI) / 180);
  return Math.hypot(
    (a.position[0] - b.position[0]) * METRES_PER_DEGREE * cos,
    (a.position[1] - b.position[1]) * METRES_PER_DEGREE,
  );
}

/** How embedded metadata compares with what the uploader declared. */
export function metadataRung(read: ReadMetadata, declared: Declared): RungResult {
  const { extracted, place } = read;
  const contradictions: string[] = [];
  const agreements: string[] = [];
  if (extracted.time && declared.time) {
    const gapS = Math.abs(extracted.time.at - declared.time.at) / 1000;
    const allowed = (declared.time.uncertaintyS ?? 0) + (extracted.time.uncertaintyS ?? 0) + 60;
    (gapS <= allowed ? agreements : contradictions).push(
      `capture time is ${Math.round(gapS / 60)} min from the declared time`,
    );
  }
  if (place && declared.place) {
    const gapM = metresBetween(place, declared.place);
    const allowed = (declared.place.uncertaintyM ?? 0) + (place.uncertaintyM ?? 0) + 50;
    (gapM <= allowed ? agreements : contradictions).push(
      `capture position is ${Math.round(gapM)} m from the declared place`,
    );
  }
  if (contradictions.length > 0) {
    return { rung: "metadata", status: "fail", note: `Metadata disagrees: ${contradictions.join("; ")}.` };
  }
  if (agreements.length > 0) {
    return { rung: "metadata", status: "pass", note: `Metadata agrees: ${agreements.join("; ")}.` };
  }
  const found = [
    extracted.time ? "a zoned capture time" : "",
    extracted.device ? "a device" : "",
    place ? "a position (kept private)" : "",
  ].filter(Boolean);
  return {
    rung: "metadata",
    status: "inconclusive",
    note:
      found.length > 0 ? `Found ${found.join(", ")}, but nothing declared to compare.` : "No usable embedded metadata.",
  };
}

/**
 * A JPEG without its APP1 (EXIF, XMP), APP13 (IPTC) and comment segments. Image data and
 * colour profiles are kept, so the picture looks the same.
 */
export function stripJpeg(bytes: Uint8Array): Uint8Array {
  if (bytes[0] !== 0xff || bytes[1] !== 0xd8) throw new Error("Not a JPEG");
  const out: Uint8Array[] = [bytes.subarray(0, 2)];
  let i = 2;
  while (i + 4 <= bytes.length) {
    if (bytes[i] !== 0xff) throw new Error(`Malformed JPEG at byte ${i}`);
    const marker = bytes[i + 1]!;
    // Start of scan: the rest is entropy-coded image data.
    if (marker === 0xda) {
      out.push(bytes.subarray(i));
      break;
    }
    const length = (bytes[i + 2]! << 8) | bytes[i + 3]!;
    const end = i + 2 + length;
    if (length < 2 || end > bytes.length) throw new Error(`Malformed JPEG segment at byte ${i}`);
    const strip = marker === 0xe1 || marker === 0xed || marker === 0xfe;
    if (!strip) out.push(bytes.subarray(i, end));
    i = end;
  }
  const total = out.reduce((sum, part) => sum + part.length, 0);
  const result = new Uint8Array(total);
  let offset = 0;
  for (const part of out) {
    result.set(part, offset);
    offset += part.length;
  }
  return result;
}

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const PNG_METADATA_CHUNKS = new Set(["eXIf", "tEXt", "iTXt", "zTXt", "tIME"]);

/** A PNG without its EXIF, text and timestamp chunks. */
export function stripPng(bytes: Uint8Array): Uint8Array {
  if (!PNG_SIGNATURE.every((b, i) => bytes[i] === b)) throw new Error("Not a PNG");
  const out: Uint8Array[] = [bytes.subarray(0, 8)];
  let i = 8;
  while (i + 12 <= bytes.length) {
    const length = ((bytes[i]! << 24) | (bytes[i + 1]! << 16) | (bytes[i + 2]! << 8) | bytes[i + 3]!) >>> 0;
    const type = String.fromCharCode(bytes[i + 4]!, bytes[i + 5]!, bytes[i + 6]!, bytes[i + 7]!);
    const end = i + 12 + length;
    if (end > bytes.length) throw new Error(`Malformed PNG chunk at byte ${i}`);
    if (!PNG_METADATA_CHUNKS.has(type)) out.push(bytes.subarray(i, end));
    i = end;
    if (type === "IEND") break;
  }
  const result = new Uint8Array(out.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of out) {
    result.set(part, offset);
    offset += part.length;
  }
  return result;
}
