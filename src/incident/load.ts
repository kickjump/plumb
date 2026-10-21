import { parseIncident, type IncidentFile } from "./data.ts";
import { Heightfield } from "./heightfield.ts";
import { SeverityField } from "./severity.ts";

/** An incident snapshot with its binary grids decoded. */
export interface LoadedIncident {
  readonly incident: IncidentFile;
  readonly field: Heightfield;
  readonly context: Heightfield;
  readonly burnSeverity: SeverityField;
}

/**
 * Fetches `incident.json` and the grids it names from `base` (a URL ending in `/`).
 * Used by the web app and the reenactment renderer alike.
 */
export async function loadIncident(base: string): Promise<LoadedIncident> {
  const get = async (file: string): Promise<Response> => {
    const response = await fetch(`${base}${file}`);
    if (!response.ok) throw new Error(`${file} failed to load: HTTP ${response.status}`);
    return response;
  };
  const incident = parseIncident(await (await get("incident.json")).json());
  const [fieldBytes, contextBytes, severityBytes] = await Promise.all([
    get(incident.elevation.file).then((r) => r.arrayBuffer()),
    get(incident.contextElevation.file).then((r) => r.arrayBuffer()),
    get(incident.burnSeverity.file).then((r) => r.arrayBuffer()),
  ]);
  return {
    incident,
    field: Heightfield.decode(incident.elevation, fieldBytes),
    context: Heightfield.decode(incident.contextElevation, contextBytes),
    burnSeverity: SeverityField.decode(incident.burnSeverity, severityBytes),
  };
}
