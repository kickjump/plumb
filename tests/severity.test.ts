import { describe, expect, it } from "vitest";
import type { Bbox, BurnSeverityGrid, Polygon } from "../src/incident/data.ts";
import { nearestBurnt } from "../src/incident/findings.ts";
import { LocalFrame } from "../src/incident/geometry.ts";
import {
  accumulatedMeans,
  accumulateRaster,
  createAccumulator,
  distanceFromOutside,
  dnbr,
  encodeDnbr,
  nbr,
  outlineSeverity,
  SEVERITY_NO_DATA,
  SEVERITY_SCALE,
  severityClass,
  SeverityField,
  type ProjectedRaster,
} from "../src/incident/severity.ts";

const BOX: Bbox = [0, 0, 0.01, 0.01];
const frame = new LocalFrame(BOX);
/** The local frame stands in for UTM: metres east and north of the box centre. */
const project = frame.toMetres.bind(frame);

describe("NBR and dNBR", () => {
  it("contrasts near-infrared against shortwave infrared", () => {
    expect(nbr(0.4, 0.1)).toBeCloseTo(0.6);
    expect(nbr(0.1, 0.3)).toBeCloseTo(-0.5);
    expect(nbr(0.2, 0.2)).toBe(0);
  });

  it("is undefined without signal or with negative reflectance", () => {
    expect(nbr(0, 0)).toBeNaN();
    expect(nbr(-0.01, 0.2)).toBeNaN();
    expect(nbr(0.3, -0.01)).toBeNaN();
  });

  it("is positive where vegetation was lost", () => {
    const healthy = { nir: 0.4, swir2: 0.1 };
    const burnt = { nir: 0.15, swir2: 0.3 };
    expect(dnbr(healthy, burnt)).toBeCloseTo(0.6 - -1 / 3);
    expect(dnbr(healthy, healthy)).toBe(0);
    expect(dnbr(burnt, healthy)).toBeLessThan(0);
  });

  it("bins with the USGS thresholds, each class starting at its bound", () => {
    const ids = [-0.5, 0, 0.099, 0.1, 0.269, 0.27, 0.44, 0.659, 0.66, 1.3].map((v) => severityClass(v)?.id);
    expect(ids).toEqual([
      "unburned",
      "unburned",
      "unburned",
      "low",
      "low",
      "moderate-low",
      "moderate-high",
      "moderate-high",
      "high",
      "high",
    ]);
    expect(severityClass(Number.NaN)).toBeNull();
  });
});

describe("severity storage", () => {
  it("quantises to Int8, clamping and marking no data", () => {
    const encoded = encodeDnbr(new Float32Array([0.444, -0.106, 2, -2, Number.NaN]));
    expect(Array.from(encoded)).toEqual([44, -11, 127, -127, SEVERITY_NO_DATA]);
  });

  it("round-trips through the snapshot format with row 0 at the north edge", () => {
    const values = new Float32Array([0.5, Number.NaN, -0.2, 0.7]);
    const grid: BurnSeverityGrid = {
      file: "burn-severity.bin",
      bbox: BOX,
      width: 2,
      height: 2,
      scale: SEVERITY_SCALE,
      noData: SEVERITY_NO_DATA,
      before: [0],
      after: [1],
      scenes: [],
    };
    const field = SeverityField.decode(grid, encodeDnbr(values).buffer);
    expect(field.at([0.0025, 0.0075])).toBeCloseTo(0.5);
    expect(field.at([0.0075, 0.0075])).toBeNaN();
    expect(field.at([0.0025, 0.0025])).toBeCloseTo(-0.2);
    expect(field.at([0.0075, 0.0025])).toBeCloseTo(0.7);
    expect(field.at([0.02, 0.005])).toBeNaN();
    expect(() => SeverityField.decode({ ...grid, width: 3 }, encodeDnbr(values).buffer)).toThrow(/expected 6/);
  });
});

/** A raster in local metres covering the box with `pixel`-sized cells, valued by `value(x, y)` at pixel centres. */
function rasterOver(pixel: number, value: (x: number, y: number) => number): ProjectedRaster {
  const originX = -frame.widthM / 2 - pixel;
  const originY = frame.heightM / 2 + pixel;
  const width = Math.ceil(frame.widthM / pixel) + 2;
  const height = Math.ceil(frame.heightM / pixel) + 2;
  const values = new Float32Array(width * height);
  for (let r = 0; r < height; r++) {
    for (let c = 0; c < width; c++) {
      values[r * width + c] = value(originX + (c + 0.5) * pixel, originY - (r + 0.5) * pixel);
    }
  }
  return { originX, originY, pixel, width, height, values };
}

describe("resampling onto the lng/lat grid", () => {
  const size = 10;
  const cellX = frame.widthM / size;
  const cellY = frame.heightM / size;
  const centre = (col: number, row: number): [number, number] => [
    -frame.widthM / 2 + (col + 0.5) * cellX,
    frame.heightM / 2 - (row + 0.5) * cellY,
  ];

  it("averages the pixels inside each cell's footprint, row 0 at the north edge", () => {
    const target = createAccumulator(BOX, size, size);
    // A linear field averages to its value at the cell centre, give or take half a pixel.
    accumulateRaster(
      target,
      rasterOver(10, (x, y) => x + 1000 * y),
      project,
    );
    const means = accumulatedMeans(target);
    for (const [col, row] of [
      [0, 0],
      [9, 0],
      [4, 7],
      [9, 9],
    ] as const) {
      const [x, y] = centre(col, row);
      expect(means[row * size + col]).toBeCloseTo(x + 1000 * y, -4);
      expect(Math.abs(means[row * size + col]! - (x + 1000 * y))).toBeLessThan(5 + 1000 * 5);
    }
    // About (111 m / 10 m)² pixels per cell.
    expect(target.counts[44]).toBeGreaterThanOrEqual(100);
    expect(target.counts[44]).toBeLessThanOrEqual(144);
  });

  it("skips no-data pixels and leaves cells with none as NaN", () => {
    const target = createAccumulator(BOX, size, size);
    accumulateRaster(
      target,
      rasterOver(10, (x) => (x < 0 ? Number.NaN : 1)),
      project,
    );
    const means = accumulatedMeans(target);
    expect(means[3 * size + 2]).toBeNaN();
    expect(means[3 * size + 7]).toBe(1);
  });

  it("merges overlapping rasters as one mean", () => {
    const target = createAccumulator(BOX, size, size);
    accumulateRaster(
      target,
      rasterOver(10, () => 0.2),
      project,
    );
    accumulateRaster(
      target,
      rasterOver(10, () => 0.6),
      project,
    );
    expect(accumulatedMeans(target)[55]).toBeCloseTo(0.4);
  });

  it("takes the nearest pixel when cells are smaller than pixels", () => {
    const fine = 40;
    const target = createAccumulator(BOX, fine, fine);
    const pixel = 500;
    accumulateRaster(
      target,
      rasterOver(pixel, (x, y) => Math.floor(x / pixel) * 10 + Math.floor(y / pixel)),
      project,
    );
    const means = accumulatedMeans(target);
    expect(means.every((value) => !Number.isNaN(value))).toBe(true);
    const fineCell = frame.widthM / fine;
    const x = -frame.widthM / 2 + 0.5 * fineCell;
    const y = frame.heightM / 2 - 0.5 * fineCell;
    const raster = rasterOver(pixel, () => 0);
    const col = Math.floor((x - raster.originX) / pixel);
    const row = Math.floor((raster.originY - y) / pixel);
    const pixelX = raster.originX + (col + 0.5) * pixel;
    const pixelY = raster.originY - (row + 0.5) * pixel;
    expect(means[0]).toBe(Math.floor(pixelX / pixel) * 10 + Math.floor(pixelY / pixel));
  });
});

describe("severity inside an outline", () => {
  const size = 10;
  // West half high severity, east half unburned, one masked cell.
  const values = new Float32Array(size * size).map((_, i) => (i % size < size / 2 ? 0.8 : 0));
  values[size + 1] = Number.NaN;
  const field = new SeverityField(BOX, size, size, values);
  // The outline covers the inner 8 × 8 cells.
  const inner: Polygon = [
    [
      [0.001, 0.001],
      [0.009, 0.001],
      [0.009, 0.009],
      [0.001, 0.009],
      [0.001, 0.001],
    ],
  ];

  it("splits the outline's area by class and counts masked ground apart", () => {
    const cellKm2 = (frame.widthM * frame.heightM * 1e-6) / (size * size);
    const cellX = frame.widthM / size;
    const result = outlineSeverity(field, [inner], cellX * 1.5);
    expect(result.insideKm2).toBeCloseTo(64 * cellKm2);
    expect(result.unburnedKm2).toBeCloseTo(32 * cellKm2);
    expect(result.byClassKm2.high).toBeCloseTo(31 * cellKm2);
    expect(result.noDataKm2).toBeCloseTo(cellKm2);
    // Unburned cells on the outline's outer ring: the east column (8) and the
    // rest of the top and bottom rows (3 + 3).
    expect(result.edgeUnburnedKm2).toBeCloseTo(14 * cellKm2);
  });

  it("measures distance from the edge of a mask", () => {
    // A 5 × 5 block inside a 7 × 7 grid: the centre is three cells from outside.
    const width = 7;
    const inside = (i: number): boolean => i % width > 0 && i % width < 6 && i >= width && i < width * 6;
    const distance = distanceFromOutside(inside, width, width, 10, 20);
    expect(distance[0]).toBe(0);
    expect(distance[width + 1]).toBe(10);
    expect(distance[3 * width + 1]).toBe(10);
    // Three cells from the west and east edges (30 m), and from north and south (60 m).
    expect(distance[3 * width + 3]).toBe(30);
    expect(distance[2 * width + 3]).toBe(30);
  });

  it("measures the distance to the nearest burnt cell", () => {
    const cellX = frame.widthM / size;
    // From the centre of the first unburned column, the burnt column is one cell west.
    expect(nearestBurnt(field, [0.0055, 0.0055], 2000)).toBeCloseTo(cellX, 0);
    expect(nearestBurnt(field, [0.0025, 0.0045], 2000)).toBe(0);
    expect(nearestBurnt(field, [0.0095, 0.005], 100)).toBeNull();
  });
});
