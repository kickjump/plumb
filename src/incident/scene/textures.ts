import {
  CanvasTexture,
  ClampToEdgeWrapping,
  DataTexture,
  DataUtils,
  HalfFloatType,
  LinearFilter,
  LinearMipmapLinearFilter,
  RedFormat,
  RGBAFormat,
  SRGBColorSpace,
  UnsignedByteType,
  type Texture,
} from "three";
import { NEVER, rasterizeArrival, type ArrivalGrid } from "../arrival.ts";
import type { Bbox, IncidentFile, Line, Polygon, Position } from "../data.ts";
import type { Heightfield } from "../heightfield.ts";
import { severityClass, type SeverityField } from "../severity.ts";
import { ARRIVAL_NEVER } from "./terrain.ts";

/** Largest terrain gradient the normal texture keeps (rise over run, ≈ 63°). */
const MAX_GRADIENT = 2;

/**
 * Terrain gradients at full DEM resolution, so shading stays crisp however
 * coarse the mesh is. R = ∂h/∂east, G = ∂h/∂south, mapped from ±2 into 0‥255.
 * Row 0 is the north edge, matching `flipY = false`.
 */
export function gradientTexture(field: Heightfield): DataTexture {
  const { width, height, metres, cellX, cellY } = field;
  const data = new Uint8Array(width * height * 4);
  const at = (x: number, y: number): number =>
    metres[Math.min(Math.max(y, 0), height - 1) * width + Math.min(Math.max(x, 0), width - 1)]!;
  const encode = (gradient: number): number =>
    Math.round((Math.min(Math.max(gradient, -MAX_GRADIENT), MAX_GRADIENT) / (2 * MAX_GRADIENT) + 0.5) * 255);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      data[i] = encode((at(x + 1, y) - at(x - 1, y)) / (2 * cellX));
      data[i + 1] = encode((at(x, y + 1) - at(x, y - 1)) / (2 * cellY));
      data[i + 3] = 255;
    }
  }
  const texture = new DataTexture(data, width, height, RGBAFormat, UnsignedByteType);
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearFilter;
  texture.needsUpdate = true;
  return texture;
}

/**
 * Arrival steps as half floats, so linear filtering draws smooth isochrones.
 * "Never" becomes `ARRIVAL_NEVER`, which half floats can hold exactly.
 */
export function arrivalTexture(grid: ArrivalGrid): DataTexture {
  const data = new Uint16Array(grid.steps.length);
  for (let i = 0; i < data.length; i++) {
    const step = grid.steps[i]!;
    data[i] = DataUtils.toHalfFloat(step === NEVER ? ARRIVAL_NEVER : step);
  }
  const texture = new DataTexture(data, grid.width, grid.height, RedFormat, HalfFloatType);
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearFilter;
  texture.needsUpdate = true;
  return texture;
}

/**
 * USGS severity classes as premultiplied colour, so linear filtering stays
 * clean at class edges. Burnt classes are opaque everywhere; unburned ground is
 * shown only inside the satellite outline, where it is the evidence that the
 * outline runs large, and is transparent elsewhere. Masked cells are transparent.
 */
export function severityTexture(field: SeverityField, outline: readonly Polygon[]): DataTexture {
  const { width, height } = field;
  const inside = rasterizeArrival(field.bbox, width, height, [outline]);
  const data = new Uint8Array(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const entry = severityClass(field.dnbr[i]!);
    if (!entry) continue;
    const alpha = entry.id !== "unburned" ? 1 : inside.steps[i] === NEVER ? 0 : 0.9;
    data[i * 4] = Math.round(entry.colour[0] * alpha);
    data[i * 4 + 1] = Math.round(entry.colour[1] * alpha);
    data[i * 4 + 2] = Math.round(entry.colour[2] * alpha);
    data[i * 4 + 3] = Math.round(alpha * 255);
  }
  // Raw sRGB bytes: the shader un-premultiplies, then decodes.
  const texture = new DataTexture(data, width, height, RGBAFormat, UnsignedByteType);
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearFilter;
  texture.needsUpdate = true;
  return texture;
}

const MAP_TEXTURE_WIDTH = 3072;

/**
 * Roads, trails and water painted into separate channels (R, G, B) of one
 * texture, so the terrain shader drapes them crisply at any relief and each
 * layer keeps its own opacity.
 */
export function mapTexture(incident: IncidentFile, bbox: Bbox): CanvasTexture {
  const [west, south, east, north] = bbox;
  const aspect = (north - south) / ((east - west) * Math.cos((((north + south) / 2) * Math.PI) / 180));
  const width = MAP_TEXTURE_WIDTH;
  const height = Math.round(width * aspect);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D is unavailable");
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, width, height);
  ctx.globalCompositeOperation = "lighter";
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  const toPixel = ([lng, lat]: Position): [number, number] => [
    ((lng - west) / (east - west)) * width,
    ((north - lat) / (north - south)) * height,
  ];
  const trace = (line: Line): void => {
    line.forEach((point, i) => {
      const [x, y] = toPixel(point);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
  };
  const stroke = (lines: readonly Line[], colour: string, lineWidth: number, dash: number[] = []): void => {
    ctx.beginPath();
    for (const line of lines) trace(line);
    ctx.strokeStyle = colour;
    ctx.lineWidth = lineWidth;
    ctx.setLineDash(dash);
    ctx.stroke();
  };

  stroke(incident.roads, "#ff0000", 2.6);
  stroke(incident.trails, "#00ff00", 1.4, [5, 4]);
  stroke(incident.rivers, "#0000ff", 1.6);
  ctx.setLineDash([]);
  ctx.beginPath();
  for (const lake of incident.lakes) for (const ring of lake) trace(ring);
  ctx.fillStyle = "#0000ff";
  ctx.fill("evenodd");

  const texture = new CanvasTexture(canvas);
  texture.flipY = false;
  texture.generateMipmaps = true;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.anisotropy = 8;
  return texture;
}

const IMAGERY_ZOOM = 12;
const IMAGERY_TILES = "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/g";

/**
 * Sentinel-2 cloudless imagery (2016, CC BY 4.0) for the box, reprojected
 * from Web Mercator rows to the box's even lat/lng rows. Resolves once every
 * tile has arrived; a failed tile rejects, and the caller keeps the plain terrain.
 */
export async function imageryTexture(bbox: Bbox, signal: AbortSignal): Promise<Texture> {
  const [west, south, east, north] = bbox;
  const n = 2 ** IMAGERY_ZOOM;
  const tileX = (lng: number): number => ((lng + 180) / 360) * n;
  const tileY = (lat: number): number => {
    const r = (lat * Math.PI) / 180;
    return ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n;
  };
  const x0 = Math.floor(tileX(west));
  const x1 = Math.floor(tileX(east));
  const y0 = Math.floor(tileY(north));
  const y1 = Math.floor(tileY(south));

  const mosaic = document.createElement("canvas");
  mosaic.width = (x1 - x0 + 1) * 256;
  mosaic.height = (y1 - y0 + 1) * 256;
  const mosaicCtx = mosaic.getContext("2d");
  if (!mosaicCtx) throw new Error("Canvas 2D is unavailable");
  const jobs: Promise<void>[] = [];
  for (let x = x0; x <= x1; x++) {
    for (let y = y0; y <= y1; y++) {
      jobs.push(
        fetch(`${IMAGERY_TILES}/${IMAGERY_ZOOM}/${y}/${x}.jpg`, { signal, mode: "cors" })
          .then((response) => {
            if (!response.ok) throw new Error(`Imagery tile ${x}/${y}: HTTP ${response.status}`);
            return response.blob();
          })
          .then((blob) => createImageBitmap(blob))
          .then((bitmap) => {
            mosaicCtx.drawImage(bitmap, (x - x0) * 256, (y - y0) * 256);
            bitmap.close();
          }),
      );
    }
  }
  await Promise.all(jobs);

  const left = (tileX(west) - x0) * 256;
  const right = (tileX(east) - x0) * 256;
  const width = Math.round(right - left);
  const height = Math.round(
    width * ((north - south) / ((east - west) * Math.cos((((north + south) / 2) * Math.PI) / 180))),
  );
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D is unavailable");
  for (let row = 0; row < height; row++) {
    const lat = north - ((row + 0.5) / height) * (north - south);
    const sourceY = (tileY(lat) - y0) * 256;
    ctx.drawImage(mosaic, left, sourceY, right - left, 1, 0, row, width, 1);
  }

  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.flipY = false;
  texture.wrapS = ClampToEdgeWrapping;
  texture.wrapT = ClampToEdgeWrapping;
  texture.anisotropy = 8;
  return texture;
}
