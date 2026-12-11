// A patient's insurance policies (UI8.22): AP6.102, and the insurer's name
// from AP6.88.
import { get, type Listed, type Reply } from "./api.ts";

/** A policy as the list shows one (AP6.102; the members it shows). */
export type Policy = {
  uuid: string;
  type: string | null;
  provider: string | null;
  plan_name: string | null;
  policy_number: string | null;
  group_number: string | null;
  date: string | null;
  date_end: string | null;
  /** The insurer's name, when it could be read. */
  insurer?: string;
};

/** The patient's policies, in the API's order, each with its insurer's name. */
export async function listInsurance(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Policy[]>> {
  const reply = await get<Listed<Policy>>(`/patient/${encodeURIComponent(patientUuid)}/insurance`, {}, fetcher);
  if (reply.kind !== "done") {
    return reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;
  }
  const policies = reply.value.data;
  // One read for each insurer, whatever the number of its policies.
  const names = new Map<string, string>();
  const ids = [...new Set(policies.map((p) => p.provider ?? "").filter((id) => /^[0-9]+$/.test(id)))];
  await Promise.all(
    ids.map(async (id) => {
      const company = await get<{ name?: string | null }>(`/insurance_company/${id}`, {}, fetcher);
      if (company.kind === "done" && company.value.name) {
        names.set(id, company.value.name);
      }
    }),
  );
  return { kind: "done", value: policies.map((p) => ({ ...p, insurer: names.get(p.provider ?? "") })) };
}

/** A policy's type as a heading word: "Primary". */
export const typeOf = (policy: Pick<Policy, "type">): string => {
  const type = policy.type ?? "";
  return type.charAt(0).toUpperCase() + type.slice(1);
};

/** When a policy is in force: "from", "from – to", or nothing. */
export function inForce(policy: Pick<Policy, "date" | "date_end">): string {
  const [from, to] = [policy.date ?? "", policy.date_end ?? ""];
  return to ? `${from} – ${to}` : from;
}
