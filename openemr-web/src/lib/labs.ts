// A patient's laboratory results (UI8.32), from FHIR `Observation` with
// category `laboratory` (FH7.65, FH7.66): the standard API has no list of them.
import { FHIR, get, type Reply } from "./api.ts";
import { words } from "./allergies.ts";

/** A result as the list shows one. */
export type LabResult = { id: string; date: string; test: string; value: string; range: string; flag: string; status: string };

type Concept = { text?: string; coding?: { display?: string; code?: string }[] };
type Quantity = { value?: number; unit?: string };
type Resource = {
  id: string;
  status?: string;
  code?: Concept;
  effectiveDateTime?: string;
  valueQuantity?: Quantity;
  valueCodeableConcept?: Concept;
  valueString?: string;
  interpretation?: Concept[];
  referenceRange?: { low?: Quantity; high?: Quantity; text?: string }[];
};
type Bundle = { entry?: { resource: Resource }[] };

/** The words for a result's status (FH7.67). */
const STATUS: Record<string, string> = {
  final: "Final",
  preliminary: "Preliminary",
  corrected: "Corrected",
  cancelled: "Cancelled",
  "entered-in-error": "Entered in error",
  unknown: "Unknown",
};

const amount = (q: Quantity | undefined): string => (q?.value === undefined ? "" : [String(q.value), q.unit ?? ""].join(" ").trim());

/** The value as written: a quantity with its unit, a concept's words, or text (FH7.66). */
export function valueOf(r: Pick<Resource, "valueQuantity" | "valueCodeableConcept" | "valueString">): string {
  return amount(r.valueQuantity) || words(r.valueCodeableConcept) || r.valueString || "";
}

/** The reference range, "low – high" or its text (FH7.67). */
export function rangeOf(r: Pick<Resource, "referenceRange">): string {
  const range = r.referenceRange?.[0];
  if (!range) {
    return "";
  }
  const [low, high] = [range.low?.value, range.high?.value];
  return low !== undefined || high !== undefined ? `${low ?? ""} – ${high ?? ""}`.trim() : (range.text ?? "");
}

/** The results of the patient whose uuid is `patientUuid`, newest first. */
export async function listLabResults(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<LabResult[]>> {
  const reply = await get<Bundle>("/Observation", { patient: patientUuid, category: "laboratory" }, fetcher, FHIR);
  if (reply.kind !== "done") {
    return reply;
  }
  const results = (reply.value.entry ?? []).map(({ resource }) => ({
    id: resource.id,
    date: (resource.effectiveDateTime ?? "").slice(0, 10),
    test: words(resource.code) || "Unknown",
    value: valueOf(resource),
    range: rangeOf(resource),
    flag: words(resource.interpretation?.[0]),
    status: STATUS[resource.status ?? ""] ?? resource.status ?? "",
  }));
  // Newest first; the dates are YYYY-MM-DD, so text order is date order.
  results.sort((a, b) => b.date.localeCompare(a.date));
  return { kind: "done", value: results };
}
