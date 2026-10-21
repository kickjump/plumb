import type { Bbox, Polygon } from "./data.ts";

/** Marks a cell no satellite perimeter ever covered. */
export const NEVER = 0xffff;

/**
 * For each cell, the index of the first fire step whose perimeter covers the
 * cell centre: when the satellites first saw it burnt. Row 0 is the north edge.
 */
export interface ArrivalGrid {
  readonly width: number;
  readonly height: number;
  readonly bbox: Bbox;
  readonly steps: Uint16Array;
}

/**
 * Scan-converts each step's perimeter (in order) onto the grid with the even–odd
 * rule. Edge crossings are bucketed per row first, so the cost follows the
 * perimeter length rather than grid area × edge count.
 */
export function rasterizeArrival(
  bbox: Bbox,
  width: number,
  height: number,
  perimeters: readonly (readonly Polygon[])[],
): ArrivalGrid {
  const [west, south, east, north] = bbox;
  const cellW = (east - west) / width;
  const cellH = (north - south) / height;
  const steps = new Uint16Array(width * height).fill(NEVER);

  perimeters.forEach((polygons, stepIndex) => {
    for (const polygon of polygons) {
      const crossings: number[][] = [];
      for (const ring of polygon) {
        for (let i = 1; i < ring.length; i++) {
          const [x0, y0] = ring[i - 1]!;
          const [x1, y1] = ring[i]!;
          if (y0 === y1) continue;
          // Rows whose centre line lies in [min(y), max(y)) cross this edge once.
          const rowA = (north - Math.max(y0, y1)) / cellH - 0.5;
          const rowB = (north - Math.min(y0, y1)) / cellH - 0.5;
          const first = Math.max(0, Math.ceil(rowA));
          const last = Math.min(height - 1, Math.ceil(rowB) - 1);
          for (let row = first; row <= last; row++) {
            const y = north - (row + 0.5) * cellH;
            const x = x0 + ((y - y0) / (y1 - y0)) * (x1 - x0);
            (crossings[row] ??= []).push((x - west) / cellW - 0.5);
          }
        }
      }
      crossings.forEach((xs, row) => {
        xs.sort((a, b) => a - b);
        for (let i = 0; i + 1 < xs.length; i += 2) {
          const from = Math.max(0, Math.ceil(xs[i]!));
          const to = Math.min(width - 1, Math.floor(xs[i + 1]!));
          for (let col = from; col <= to; col++) {
            const cell = row * width + col;
            if (steps[cell] === NEVER) steps[cell] = stepIndex;
          }
        }
      });
    }
  });

  return { width, height, bbox, steps };
}

/** The arrival step at fractional grid coordinates (`u`, `v` in 0‥1), or `NEVER`. */
export function arrivalAt(grid: ArrivalGrid, u: number, v: number): number {
  if (u < 0 || u >= 1 || v < 0 || v >= 1) return NEVER;
  const col = Math.floor(u * grid.width);
  const row = Math.floor(v * grid.height);
  return grid.steps[row * grid.width + col] ?? NEVER;
}
