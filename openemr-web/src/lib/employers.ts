// A patient's employers (UI8.25): `GET /api/patient/:puuid/employer` (AP6.98).
import { get, type Listed, type Reply } from "./api.ts";

/** An employer record as the list shows one (AP6.98; the members it shows). */
export type Employer = {
  uuid: string;
  name: string | null;
  occupation_codes_display: string | null;
  occupation: string | null;
  industry_codes_display: string | null;
  industry: string | null;
  city: string | null;
  state: string | null;
  start_date: string | null;
  end_date: string | null;
};

/** The patient's employer records, in the API's order. */
export async function listEmployers(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Employer[]>> {
  const reply = await get<Listed<Employer>>(`/patient/${encodeURIComponent(patientUuid)}/employer`, {}, fetcher);
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.data };
  }
  return reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;
}

/** The occupation in words: the coded title, else as typed. */
export const occupationOf = (e: Pick<Employer, "occupation_codes_display" | "occupation">): string =>
  e.occupation_codes_display || e.occupation || "";

/** The industry in words: the coded title, else as typed. */
export const industryOf = (e: Pick<Employer, "industry_codes_display" | "industry">): string =>
  e.industry_codes_display || e.industry || "";

/** Where: "City, State", whatever is there. */
export const placeOf = (e: Pick<Employer, "city" | "state">): string => [e.city, e.state].filter((p) => p).join(", ");

/** When: "from", "from – to", or "until to". */
export function periodOf(e: Pick<Employer, "start_date" | "end_date">): string {
  const [from, to] = [(e.start_date ?? "").slice(0, 10), (e.end_date ?? "").slice(0, 10)];
  if (from && to) {
    return `${from} – ${to}`;
  }
  return from || (to ? `– ${to}` : "");
}
