// A patient's encounters (UI8.8): `GET /api/patient/:puuid/encounter` (AP6.51).
import { get, noneIfMissing, send, type Listed, type Reply, type Sent } from "./api.ts";

/** An encounter as the list shows one (AP6.50; the members it shows). */
export type Encounter = {
  euuid: string;
  eid: number;
  date: string | null;
  reason: string | null;
  class_title: string | null;
  pc_catname: string | null;
  facility_name: string | null;
  provider_username: string | null;
  pc_catid?: number | string | null;
  class_code?: string | null;
};

/**
 * The patient's encounters, largest number first. A patient with none is a
 * `404` (AP6.51), which here is an empty list.
 */
export async function listEncounters(
  patientUuid: string,
  fetcher: typeof fetch = fetch,
): Promise<Reply<Encounter[]>> {
  const reply: Reply<Listed<Encounter>> = await get<Listed<Encounter>>(
    `/patient/${encodeURIComponent(patientUuid)}/encounter`,
    {},
    fetcher,
  );
  return noneIfMissing(reply.kind === "done" ? { kind: "done", value: reply.value.data } : reply);
}

/** The date part of an encounter's date, `YYYY-MM-DD`. */
export const dayOf = (date: string | null): string => (date ?? "").slice(0, 10);

/** A visit category a new encounter may take (AP6.131). */
export type VisitCategory = { pc_catid: number; pc_catname: string; pc_cattype: number };

/** The visit categories the user may give a new encounter (AP6.131). */
export const listVisitCategories = (fetcher: typeof fetch = fetch): Promise<Reply<VisitCategory[]>> =>
  get<VisitCategory[]>("/visit_category", {}, fetcher);

/** A class an encounter may have: an active `_ActEncounterCode` option (AP6.28, AP6.53). */
export type EncounterClass = { option_id: string; title: string };

/** The active encounter classes, in the list's order; an empty list is a `404` (AP6.28). */
export async function listClasses(fetcher: typeof fetch = fetch): Promise<Reply<EncounterClass[]>> {
  const reply = await get<(EncounterClass & { activity: number })[]>("/list/_ActEncounterCode", {}, fetcher);
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.filter((row) => row.activity === 1).map(({ option_id, title }) => ({ option_id, title })) };
  }
  return noneIfMissing(reply);
}

/** A new encounter as its form holds it (UI8.28). */
export type EncounterDraft = { pc_catid: string; class_code: string; date: string; reason: string };

export const blankEncounter = (): EncounterDraft => ({ pc_catid: "", class_code: "AMB", date: "", reason: "" });

/** The body of `POST /api/patient/:puuid/encounter` (AP6.53): an empty date is today, so it is left out. */
export function encounterBody(draft: EncounterDraft): Record<string, string> {
  const body: Record<string, string> = { pc_catid: draft.pc_catid, class_code: draft.class_code };
  if (draft.date.trim()) {
    body.date = draft.date.trim();
  }
  if (draft.reason.trim()) {
    body.reason = draft.reason.trim();
  }
  return body;
}

/** Open an encounter for the patient (AP6.53). */
export const addEncounter = (patientUuid: string, draft: EncounterDraft, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(patientUuid)}/encounter`, encounterBody(draft), fetcher);

/** The new encounter's number, from the answer of AP6.54. */
export function createdNumber(sent: Sent): number | null {
  if (sent.kind !== "done") {
    return null;
  }
  const data = (sent.body as { data?: { encounter?: unknown } } | null)?.data;
  const number = Number(data?.encounter);
  return Number.isInteger(number) && number > 0 ? number : null;
}

/** The patient's encounter numbered `eid`, `null` when there is none (AP6.51). */
export async function findEncounter(patientUuid: string, eid: number | string, fetcher: typeof fetch = fetch): Promise<Reply<Encounter | null>> {
  const reply = await listEncounters(patientUuid, fetcher);
  return reply.kind === "done" ? { kind: "done", value: reply.value.find((e) => String(e.eid) === String(eid)) ?? null } : reply;
}

/** Who changes an encounter: AP6.55 takes them from the body alone, so the session's own are sent. */
export type Editor = { username: string; group: string };

/** Change an encounter with `body` (AP6.55), with who changes it. */
export const updateEncounter = (
  patientUuid: string,
  euuid: string,
  body: Record<string, string>,
  editor: Editor,
  fetcher: typeof fetch = fetch,
): Promise<Sent> =>
  send(
    "PUT",
    `/patient/${encodeURIComponent(patientUuid)}/encounter/${encodeURIComponent(euuid)}`,
    { ...body, user: editor.username, group: editor.group },
    fetcher,
  );

/** Change an encounter's reason (AP6.55, UI8.34); an empty reason clears it. */
export const updateReason = (patientUuid: string, euuid: string, reason: string, editor: Editor, fetcher: typeof fetch = fetch): Promise<Sent> =>
  updateEncounter(patientUuid, euuid, { reason: reason.trim() }, editor, fetcher);

/** An encounter's details as the change form holds them (UI8.37). */
export const draftOfEncounter = (e: Encounter): EncounterDraft => ({
  pc_catid: e.pc_catid === null || e.pc_catid === undefined ? "" : String(e.pc_catid),
  class_code: e.class_code ?? "",
  date: dayOf(e.date),
  reason: e.reason ?? "",
});

/**
 * The body of a change (AP6.55, UI8.37): the reason always (an empty one
 * clears it), and the date, category and class only when they differ from
 * the encounter's, so that what was not touched is not written again.
 */
export function changeOfEncounter(before: EncounterDraft, after: EncounterDraft): Record<string, string> {
  const body: Record<string, string> = { reason: after.reason.trim() };
  for (const key of ["date", "pc_catid", "class_code"] as const) {
    const value = after[key].trim();
    if (value !== "" && value !== before[key]) {
      body[key] = value;
    }
  }
  return body;
}

const ENCOUNTER_LABELS: Record<string, string> = { date: "Date of Service", pc_catid: "Visit Category", class_code: "Class" };

/**
 * The labels of the fields sent that the encounter read again does not
 * hold: AP6.55 drops the date without `encounters/date_a`, and says nothing.
 */
export function encounterNotChanged(body: Record<string, string>, saved: Encounter | null): string[] {
  if (!saved) {
    return Object.keys(body).filter((key) => key in ENCOUNTER_LABELS).map((key) => ENCOUNTER_LABELS[key] ?? key);
  }
  const now = draftOfEncounter(saved);
  return Object.entries(body)
    .filter(([key, value]) => key in ENCOUNTER_LABELS && now[key as keyof EncounterDraft] !== value)
    .map(([key]) => ENCOUNTER_LABELS[key] ?? key);
}
