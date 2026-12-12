// A patient's transactions (UI8.26): `GET /api/patient/:pid/transaction`
// (AP6.115), whose `data` holds one element, the array of the rows.
import { get, noneIfMissing, send, type Reply, type Sent } from "./api.ts";

/** A transaction as the list shows one (AP6.115; the members it shows). */
export type Transaction = {
  form_id: number | null;
  title: string | null;
  body: string | null;
  refer_date: string | null;
  refer_diag: string | null;
  refer_risk_level: string | null;
};

/** The words for OpenEMR's transaction types (`transactions` layouts). */
const TYPES: Record<string, string> = {
  LBTref: "Referral",
  LBTptreq: "Patient Request",
  LBTphreq: "Physician Request",
  LBTlegal: "Legal",
  LBTbill: "Billing",
};

/** A transaction's type in words, else as stored. */
export const typeOf = (t: Pick<Transaction, "title">): string => TYPES[t.title ?? ""] ?? t.title ?? "";

/** The patient's transactions, in the API's order. */
export async function listTransactions(pid: number | string, fetcher: typeof fetch = fetch): Promise<Reply<Transaction[]>> {
  const reply = await get<{ data: Transaction[][] }>(`/patient/${encodeURIComponent(String(pid))}/transaction`, {}, fetcher);
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.data[0] ?? [] };
  }
  return noneIfMissing(reply);
}

/** A referral as the form holds it (AP6.116, `LBTref`). */
export type ReferralDraft = {
  referralDate: string;
  body: string;
  referByNpi: string;
  referToNpi: string;
  referDiagnosis: string;
  riskLevel: string;
};

/** OpenEMR's `risklevel` list as shipped (`sql/database.sql`); "medium" is its default. */
export const RISK_LEVELS = [
  ["low", "Low"],
  ["medium", "Medium"],
  ["high", "High"],
] as const;

export const blankReferral = (referralDate: string): ReferralDraft => ({
  referralDate,
  body: "",
  referByNpi: "",
  referToNpi: "",
  referDiagnosis: "",
  riskLevel: "medium",
});

/**
 * The body of a referral: the type, the user's group as OpenEMR's own form
 * gives it (`authProvider`, the session's `group`), and each field written, trimmed.
 */
export function referralBody(draft: ReferralDraft, group: string): Record<string, string> {
  const body: Record<string, string> = { type: "LBTref", groupname: group };
  for (const [key, value] of Object.entries(draft)) {
    if (value.trim() !== "") {
      body[key] = value.trim();
    }
  }
  return body;
}

/** Add a referral to the patient's transactions (AP6.116, UI8.31). */
export const addReferral = (pid: number | string, draft: ReferralDraft, group: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(String(pid))}/transaction`, referralBody(draft, group), fetcher);
