import type { FireStep, WeatherGrid } from "./data.ts";

const HOUR_MS = 3_600_000;

/**
 * Converts a time into a fractional step index: exactly `k` at step `k`'s
 * satellite pass, linear between passes, and negative before the first pass.
 * Everything that renders the fire reads this, so "between passes" stays
 * explicit rather than being smoothed into an invented spread.
 */
export function stepAt(steps: readonly FireStep[], time: number): number {
  const first = steps[0];
  const second = steps[1];
  if (!first) return -1;
  if (time <= first.pass) {
    const interval = second ? second.pass - first.pass : 12 * HOUR_MS;
    return (time - first.pass) / interval;
  }
  for (let k = 1; k < steps.length; k++) {
    const pass = steps[k]!.pass;
    if (time <= pass) {
      const previous = steps[k - 1]!.pass;
      return k - 1 + (time - previous) / (pass - previous);
    }
  }
  return steps.length - 1;
}

/** The pass that last observed the fire at `time`, or `null` before the first. */
export function lastPassBefore(steps: readonly FireStep[], time: number): number | null {
  let found: number | null = null;
  steps.forEach((step, k) => {
    if (step.pass <= time) found = k;
  });
  return found;
}

export interface WindSample {
  /** Eastward, m/s. */
  readonly u: number;
  /** Northward, m/s. */
  readonly v: number;
}

/**
 * Reanalysis wind at `u`, `v` (fractions across the incident box, `v` from the
 * north) and `time`, bilinear in space between grid centres and linear in time.
 */
export function windAt(grid: WeatherGrid, time: number, u: number, v: number): WindSample {
  const nx = grid.lngs.length;
  const ny = grid.lats.length;
  const hour = Math.min(Math.max((time - grid.start) / HOUR_MS, 0), grid.hours - 1);
  const h0 = Math.floor(hour);
  const h1 = Math.min(h0 + 1, grid.hours - 1);
  const th = hour - h0;
  // Grid points sit at cell centres: (i + 0.5) / n.
  const gx = Math.min(Math.max(u * nx - 0.5, 0), nx - 1);
  const gy = Math.min(Math.max(v * ny - 0.5, 0), ny - 1);
  const x0 = Math.floor(gx);
  const y0 = Math.floor(gy);
  const x1 = Math.min(x0 + 1, nx - 1);
  const y1 = Math.min(y0 + 1, ny - 1);
  const tx = gx - x0;
  const ty = gy - y0;
  const sample = (field: readonly number[], h: number): number => {
    const at = (x: number, y: number): number => field[h * nx * ny + y * nx + x] ?? 0;
    const top = at(x0, y0) * (1 - tx) + at(x1, y0) * tx;
    const bottom = at(x0, y1) * (1 - tx) + at(x1, y1) * tx;
    return top * (1 - ty) + bottom * ty;
  };
  return {
    u: sample(grid.u, h0) * (1 - th) + sample(grid.u, h1) * th,
    v: sample(grid.v, h0) * (1 - th) + sample(grid.v, h1) * th,
  };
}

export interface WeatherReading {
  readonly windMs: number;
  /** Compass bearing the wind blows *from*. */
  readonly windFrom: number;
  readonly gustMs: number;
  readonly temperatureC: number;
  readonly humidityPct: number;
}

/** Hourly conditions at the centre of the incident box. */
export function weatherAt(grid: WeatherGrid, time: number): WeatherReading {
  const hour = Math.round(Math.min(Math.max((time - grid.start) / HOUR_MS, 0), grid.hours - 1));
  const wind = windAt(grid, grid.start + hour * HOUR_MS, 0.5, 0.5);
  return {
    windMs: Math.hypot(wind.u, wind.v),
    windFrom: ((Math.atan2(-wind.u, -wind.v) * 180) / Math.PI + 360) % 360,
    gustMs: grid.gustMs[hour] ?? Number.NaN,
    temperatureC: grid.temperatureC[hour] ?? Number.NaN,
    humidityPct: grid.humidityPct[hour] ?? Number.NaN,
  };
}

const formatters = new Map<string, Intl.DateTimeFormat>();

function formatter(timeZone: string, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${timeZone}|${JSON.stringify(options)}`;
  let found = formatters.get(key);
  if (!found) {
    found = new Intl.DateTimeFormat("en-US", { timeZone, ...options });
    formatters.set(key, found);
  }
  return found;
}

/** "Sep 18, 14:20" in the incident's own time zone. */
export function formatMoment(time: number, timeZone: string): string {
  return formatter(timeZone, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(time);
}

export function formatDay(time: number, timeZone: string): string {
  return formatter(timeZone, { month: "short", day: "numeric" }).format(time);
}

export function formatClock(time: number, timeZone: string): string {
  return formatter(timeZone, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(time);
}

/** "PDT", for labelling times. */
export function zoneName(time: number, timeZone: string): string {
  const parts = formatter(timeZone, { timeZoneName: "short" }).formatToParts(time);
  return parts.find((part) => part.type === "timeZoneName")?.value ?? timeZone;
}

/** Local midnight of each day touched by `[start, end]`. */
export function localMidnights(start: number, end: number, timeZone: string): number[] {
  const days: number[] = [];
  const offsetAt = (time: number): number => {
    const parts = formatter(timeZone, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).formatToParts(time);
    const get = (type: string): number => Number(parts.find((p) => p.type === type)?.value);
    const asUtc = Date.UTC(get("year"), get("month") - 1, get("day"), get("hour"), get("minute"));
    return asUtc - Math.floor(time / 60_000) * 60_000;
  };
  let cursor = start - ((((start + offsetAt(start)) % 86_400_000) + 86_400_000) % 86_400_000);
  while (cursor <= end) {
    if (cursor >= start) days.push(cursor);
    const next = cursor + 26 * HOUR_MS;
    cursor = next - ((((next + offsetAt(next)) % 86_400_000) + 86_400_000) % 86_400_000);
  }
  return days;
}
