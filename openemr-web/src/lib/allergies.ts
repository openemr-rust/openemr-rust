// A patient's allergies (UI8.14), from FHIR `AllergyIntolerance` (FH7) because
// the standard API's list of them answers 500 (AP6.69).
import { FHIR, get, type Reply } from "./api.ts";

/** An allergy as the list shows one. */
export type Allergy = { id: string; substance: string; status: string; reactions: string[] };

type Coding = { display?: string; code?: string };
type Concept = { text?: string; coding?: Coding[] };
type Resource = {
  id: string;
  code?: Concept;
  clinicalStatus?: Concept;
  reaction?: { manifestation?: Concept[] }[];
};
type Bundle = { entry?: { resource: Resource }[] };

/** A concept in words: its text, else the first coding's display, else its code. */
export function words(concept: Concept | undefined): string {
  return concept?.text || concept?.coding?.find((c) => c.display)?.display || concept?.coding?.[0]?.code || "";
}

/** The allergies of the patient whose uuid is `patientUuid`. */
export async function listAllergies(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Allergy[]>> {
  const reply = await get<Bundle>("/AllergyIntolerance", { patient: patientUuid }, fetcher, FHIR);
  if (reply.kind !== "done") {
    return reply;
  }
  const value = (reply.value.entry ?? []).map(({ resource }) => ({
    id: resource.id,
    substance: words(resource.code),
    status: words(resource.clinicalStatus),
    reactions: (resource.reaction ?? []).flatMap((r) => (r.manifestation ?? []).map(words)).filter((w) => w),
  }));
  return { kind: "done", value };
}
