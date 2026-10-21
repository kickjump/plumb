/** Local wall-clock time for a case, ignoring the viewer's own timezone. */
export function clock(epochMs: number, utcOffsetMinutes: number, withSeconds = true): string {
  const local = new Date(epochMs + utcOffsetMinutes * 60_000);
  const hh = String(local.getUTCHours()).padStart(2, "0");
  const mm = String(local.getUTCMinutes()).padStart(2, "0");
  if (!withSeconds) return `${hh}:${mm}`;
  return `${hh}:${mm}:${String(local.getUTCSeconds()).padStart(2, "0")}`;
}

/** `3m 20s`, `45s`, `1h 42m`. */
export function duration(seconds: number): string {
  if (!Number.isFinite(seconds)) return "∞";
  const sign = seconds < 0 ? "−" : "";
  const s = Math.round(Math.abs(seconds));
  if (s < 60) return `${sign}${s}s`;
  if (s < 3600) return `${sign}${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
  return `${sign}${Math.floor(s / 3600)}h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}m`;
}

export function metres(m: number): string {
  if (!Number.isFinite(m)) return "—";
  return m < 1000 ? `${Math.round(m)} m` : `${(m / 1000).toFixed(2)} km`;
}

export function speed(metresPerSecond: number): string {
  if (!Number.isFinite(metresPerSecond)) return "∞";
  return `${metresPerSecond.toFixed(1)} m/s`;
}

export function degrees(value: number): string {
  return `${Math.round(value)}°`;
}

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };

export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ESCAPES[c]!);
}
