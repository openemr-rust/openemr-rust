// A patient's immunizations (UI8.24), from FHIR `Immunization` (FH7.50):
// the standard API's list (AP6.77) takes no patient, so it would send every
// patient's doses to the browser.
import { FHIR, get, type Reply } from "./api.ts";
import { words } from "./allergies.ts";

/** A dose as the list shows one. */
export type Dose = { id: string; vaccine: string; date: string; status: string; lot: string };

type Concept = { text?: string; coding?: { display?: string; code?: string }[] };
type Resource = {
  id: string;
  status?: string;
  vaccineCode?: Concept;
  occurrenceDateTime?: string;
  lotNumber?: string;
};
type Bundle = { entry?: { resource: Resource }[] };

/** The words for a resource's status (FH7.51). */
const STATUS: Record<string, string> = {
  completed: "Completed",
  "not-done": "Not done",
  "entered-in-error": "Entered in error",
};

/** The doses of the patient whose uuid is `patientUuid`, newest first. */
export async function listImmunizations(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Dose[]>> {
  const reply = await get<Bundle>("/Immunization", { patient: patientUuid }, fetcher, FHIR);
  if (reply.kind !== "done") {
    return reply;
  }
  const doses = (reply.value.entry ?? []).map(({ resource }) => ({
    id: resource.id,
    vaccine: words(resource.vaccineCode) || "Unknown",
    date: (resource.occurrenceDateTime ?? "").slice(0, 10),
    status: STATUS[resource.status ?? ""] ?? resource.status ?? "",
    lot: resource.lotNumber ?? "",
  }));
  // Newest first; the dates are YYYY-MM-DD, so text order is date order.
  doses.sort((a, b) => b.date.localeCompare(a.date));
  return { kind: "done", value: doses };
}
