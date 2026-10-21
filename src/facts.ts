import type { Analysis } from "./analysis.ts";
import type { CaseFile } from "./case.ts";
import { clock } from "./format.ts";
import { MODE_LABEL } from "./physics/movement.ts";

/**
 * Plain-text summary of everything the engine computed, handed to a language
 * model as its only source of truth. The model explains and asks; it never
 * does the physics.
 */
export function factSheet(file: CaseFile, analysis: Analysis): string {
  const t = (ms: number): string => clock(ms, file.utcOffsetMinutes);
  const lines: string[] = [
    `CASE ${file.id}: ${file.title}, ${file.place}, ${file.dateLabel}. Air ${file.temperatureC}°C.`,
    `NOTE: ${file.disclaimer}`,
    "",
    "SIGHTINGS (claims that the subject was somewhere at a time):",
    ...file.sightings.map(
      (s) =>
        `- ${s.label} [${s.included ? "included" : "excluded by investigator"}] at ${t(s.time)}: ${s.title}. Source: ${s.source}. Position ${s.position[1].toFixed(5)}, ${s.position[0].toFixed(5)}. Arrived by: ${MODE_LABEL[s.arrival]}.`,
    ),
    "",
    "MOVEMENT TESTS (fastest street route between consecutive included sightings):",
    ...analysis.legs.map((leg) => {
      const p = leg.physics;
      return `- ${leg.from.label} -> ${leg.to.label} by ${MODE_LABEL[leg.mode]}: route ${Math.round(p.routeLength)} m, time available ${Math.round(p.available)} s, required average ${p.requiredSpeed.toFixed(2)} m/s, fastest plausible ${Math.round(p.minimumTime)} s, ratio ${p.ratio.toFixed(2)} => ${p.tension.toUpperCase()}.`;
    }),
    "",
    "SOUND (flash-to-bang distance rings around cameras):",
    ...analysis.sounds.map(
      (s) =>
        `- ${s.clip.title}: delay ${s.clip.delayS} s ± ${s.clip.delayUncertaintyS} s => ${Math.round(s.range.radius)} m ± ${Math.round(s.range.uncertainty)} m at ${s.range.speed.toFixed(1)} m/s. Claimed site is ${Math.round(s.distanceToSite)} m away => ${s.consistent ? "consistent" : "inconsistent"}.`,
    ),
    analysis.ringFix
      ? `- Rings intersect ${Math.round(analysis.ringFix.missDistance)} m from the claimed site.`
      : "- Fewer than two rings, or they do not intersect.",
    "",
    "LIGHT (shadow chronolocation):",
    ...analysis.shadows.map((s) => {
      const windows = s.windows.map((w) => `${t(w.start)}-${t(w.end)}`).join(", ") || "none";
      return `- ${s.clip.title} (for ${s.sighting.label}, claimed ${t(s.sighting.time)}): measured shadow bearing ${s.clip.measuredBearing}° ± ${s.clip.toleranceDegrees}°; at the claimed time the sun would give ${s.expectedBearing.toFixed(1)}°. Matching times that day: ${windows}. ${s.consistent ? "Consistent." : `Off by ${Math.round(Math.abs(s.offset) / 60_000)} minutes.`}`;
    }),
    "",
    "CROWD:",
    `- ${analysis.crowd.zone.title}: ${analysis.crowd.zone.included ? `${analysis.crowd.zone.people} people over ${Math.round(analysis.crowd.area)} m² = ${analysis.crowd.density.toFixed(2)}/m², walking speed factor ${analysis.crowd.speedFactor.toFixed(2)}` : "excluded"}.`,
    "",
    "MODELS: on-foot limit is a fit untrained adult's all-out average (6.5 m/s over 100 m, decaying as distance^-0.12); bicycle 8 m/s and metro/car 13 m/s urban averages. Crowd slow-down uses Weidmann (1993). Sun from NOAA equations. Sound speed 331.3·sqrt(1+T/273.15).",
  ];
  return lines.join("\n");
}
