// The patient's most recent vitals on the demographics screen (UI8.38), as
// OpenEMR's `summary/vitals_fragment.php` shows its newest vitals form,
// read from FHIR `Observation` with category `vital-signs` (FH7.60, FH7.61):
// the standard API has vitals only encounter by encounter.
import { FHIR, get, type Reply } from "./api.ts";
import { words } from "./allergies.ts";

type Concept = { text?: string; coding?: { system?: string; code?: string; display?: string }[] };
type Quantity = { value?: number; unit?: string; code?: string };
type Component = { code?: Concept; valueQuantity?: Quantity };
type Resource = {
  id: string;
  code?: Concept;
  effectiveDateTime?: string;
  valueQuantity?: Quantity;
  component?: Component[];
};
type Bundle = { entry?: { resource: Resource }[] };

/** One measurement as the summary shows it. */
export type Reading = { id: string; date: string; name: string; value: string };

/** The vital signs panel names its members and has no value of its own (FH7.60). */
const PANEL = "85353-1";
/** Blood pressure, whose value is its two components (FH7.60). */
const PRESSURE = "85354-9";
const SYSTOLIC = "8480-6";
const DIASTOLIC = "8462-4";

const codeOf = (concept: Concept | undefined): string => concept?.coding?.find((c) => c.code)?.code ?? "";
const amount = (q: Quantity | undefined): string => (q?.value === undefined ? "" : [String(q.value), q.unit ?? ""].join(" ").trim());

/** A measurement's value: blood pressure as "systolic/diastolic unit", else its quantity; "" when not recorded. */
export function readingOf(r: Resource): string {
  if (codeOf(r.code) === PRESSURE) {
    const part = (code: string) => r.component?.find((c) => codeOf(c.code) === code)?.valueQuantity;
    const [high, low] = [part(SYSTOLIC), part(DIASTOLIC)];
    if (high?.value === undefined && low?.value === undefined) {
      return "";
    }
    return `${high?.value ?? ""}/${low?.value ?? ""} ${high?.unit ?? low?.unit ?? ""}`.trim();
  }
  return amount(r.valueQuantity);
}

/**
 * The measurements recorded at the newest time any was, without the panel
 * and without those not recorded (FH7.60 answers fifteen for each form, each
 * missing one with a data-absent reason). An empty list when none was.
 */
export function latest(resources: Resource[]): Reading[] {
  const readings = resources
    .filter((r) => codeOf(r.code) !== PANEL)
    .map((r) => ({ id: r.id, date: r.effectiveDateTime ?? "", name: words(r.code) || "Unknown", value: readingOf(r) }))
    .filter((r) => r.value !== "" && r.date !== "");
  const newest = readings.reduce((best, r) => (r.date > best ? r.date : best), "");
  return readings.filter((r) => r.date === newest);
}

/** The patient's most recent vitals (UI8.38). */
export async function latestVitals(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Reading[]>> {
  const reply = await get<Bundle>("/Observation", { patient: patientUuid, category: "vital-signs" }, fetcher, FHIR);
  return reply.kind === "done" ? { kind: "done", value: latest((reply.value.entry ?? []).map((e) => e.resource)) } : reply;
}

/** "2025-03-04 09:35" from a FHIR moment. */
export const whenOf = (date: string): string => date.slice(0, 16).replace("T", " ");
