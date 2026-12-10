// A patient's encounters (UI8.8): `GET /api/patient/:puuid/encounter` (AP6.51).
import { get, type Listed, type Reply } from "./api.ts";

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
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.data };
  }
  if (reply.kind === "refused" && reply.status === 404) {
    return { kind: "done", value: [] };
  }
  return reply;
}

/** The date part of an encounter's date, `YYYY-MM-DD`. */
export const dayOf = (date: string | null): string => (date ?? "").slice(0, 10);
