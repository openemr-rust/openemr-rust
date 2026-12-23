// A patient's allergies (UI8.14), from FHIR `AllergyIntolerance` (FH7) because
// the standard API's list of them answers 500 (AP6.69).
import { FHIR, get, send, type Reply, type Sent } from "./api.ts";
import { problemBody, type ProblemDraft } from "./issues.ts";

/** An allergy as the list shows one. */
export type Allergy = { id: string; substance: string; status: string; reactions: string[] };

type Coding = { display?: string; code?: string };
type Concept = { text?: string; coding?: Coding[] };
type Resource = {
  id: string;
  text?: { div?: string };
  code?: Concept;
  clinicalStatus?: Concept;
  reaction?: { manifestation?: Concept[] }[];
};
type Bundle = { entry?: { resource: Resource }[] };

/** A concept in words: its text, else the first coding's display, else its code. */
export function words(concept: Concept | undefined): string {
  return concept?.text || concept?.coding?.find((c) => c.display)?.display || concept?.coding?.[0]?.code || "";
}

/** The words of a narrative (`text.div`), which is the allergy's title as it was written. */
export function narrated(div: string | undefined): string {
  if (!div) {
    return "";
  }
  return (new DOMParser().parseFromString(div, "text/html").body.textContent ?? "").trim();
}

/** The allergies of the patient whose uuid is `patientUuid`. */
export async function listAllergies(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Allergy[]>> {
  const reply = await get<Bundle>("/AllergyIntolerance", { patient: patientUuid }, fetcher, FHIR);
  if (reply.kind !== "done") {
    return reply;
  }
  const value = (reply.value.entry ?? []).map(({ resource }) => ({
    id: resource.id,
    substance: narrated(resource.text?.div) || words(resource.code),
    status: words(resource.clinicalStatus),
    reactions: (resource.reaction ?? []).flatMap((r) => (r.manifestation ?? []).map(words)).filter((w) => w),
  }));
  return { kind: "done", value };
}

/** Record an allergy of a patient (AP6.70): only the title is required. */
export const addAllergy = (patientUuid: string, draft: ProblemDraft, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(patientUuid)}/allergy`, problemBody(draft), fetcher);

/** Delete an allergy (AP6.70); its uuid is the FHIR resource's id. */
export const removeAllergy = (patientUuid: string, allergyUuid: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("DELETE", `/patient/${encodeURIComponent(patientUuid)}/allergy/${encodeURIComponent(allergyUuid)}`, {}, fetcher);
