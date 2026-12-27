// A patient's transactions (UI8.26): `GET /api/patient/:pid/transaction`
// (AP6.115), whose `data` holds one element, the array of the rows.
import { get, noneIfMissing, recordId, send, type Reply, type Sent, type Shown } from "./api.ts";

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

/** A referral's form, filled from the list's row (UI8.36); the NPIs start empty, as the list gives no NPI. */
export const referralDraftOf = (t: Transaction): ReferralDraft => ({
  referralDate: t.refer_date ?? "",
  body: t.body ?? "",
  referByNpi: "",
  referToNpi: "",
  referDiagnosis: t.refer_diag ?? "",
  riskLevel: t.refer_risk_level || "medium",
});

/** The body of a change (AP6.117): each field written, trimmed; an empty one would be ignored, so it is left out. */
export function changeBody(draft: ReferralDraft): Record<string, string> {
  const body: Record<string, string> = {};
  for (const [key, value] of Object.entries(draft)) {
    if (value.trim() !== "") {
      body[key] = value.trim();
    }
  }
  return body;
}

/** Change one of the patient's referrals by its number (AP6.117, UI8.36). */
export const changeReferral = (formId: number, draft: ReferralDraft, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("PUT", `/transaction/${encodeURIComponent(String(formId))}`, changeBody(draft), fetcher);

/** The draft's fields the list can show, with the row's member and the label each has on the form. */
const SHOWN: [keyof ReferralDraft, keyof Transaction, string][] = [
  ["referralDate", "refer_date", "Referral Date"],
  ["body", "body", "Reason"],
  ["referDiagnosis", "refer_diag", "Diagnosis"],
  ["riskLevel", "refer_risk_level", "Risk Level"],
];

/** The saved row in the list read again; `undefined` when the list could not be read or lacks it. */
export const savedRow = (list: Shown<Transaction>, formId: number | null | undefined): Transaction | undefined =>
  Array.isArray(list) ? list.find((t) => t.form_id === formId) : undefined;

/**
 * The labels of the fields written that the saved row does not hold:
 * AP6.117 changes only a field the transaction already has, so one it
 * lacks is not added. `null` when there is no row to compare with, which
 * says nothing about what was changed.
 */
export function notChanged(draft: ReferralDraft, saved: Transaction | undefined): string[] | null {
  if (!saved) {
    return null;
  }
  return SHOWN.filter(([field, member]) => {
    const wanted = draft[field].trim();
    return wanted !== "" && String(saved[member] ?? "").toLowerCase() !== wanted.toLowerCase();
  }).map(([, , label]) => label);
}

/** `notChanged` for another type's one field, its details (UI8.40). */
export const detailsNotChanged = (details: string, saved: Transaction | undefined): string[] | null =>
  saved ? ((saved.body ?? "") === details.trim() ? [] : ["Details"]) : null;

/** What is said of a change saved whose row could not be read again. */
export const UNCHECKED = "The change was saved, but could not be read back to check it.";

/** The transaction types other than a referral, with OpenEMR's words; each layout has one field, its required "Details" (`sql/database.sql`). */
export const OTHER_TYPES = [
  ["LBTptreq", "Patient Request"],
  ["LBTphreq", "Physician Request"],
  ["LBTlegal", "Legal"],
  ["LBTbill", "Billing"],
] as const;

/** The body of another transaction (AP6.116, UI8.39): its type, the user's group, and the details, trimmed. */
export const otherBody = (type: string, details: string, group: string): Record<string, string> => ({ type, groupname: group, body: details.trim() });

/** AP6.116 identifies the one transaction made by both id and form_id. */
function created(status: number, result: unknown): boolean {
  const data = (result as { data?: unknown } | null)?.data;
  if (status !== 201 || !Array.isArray(data) || data.length !== 1) return false;
  const row = data[0];
  return recordId(row?.id) && row.id === row.form_id;
}

/** Add a transaction of another type to the patient's transactions (AP6.116, UI8.39). */
export const addOther = (pid: number | string, type: string, details: string, group: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(String(pid))}/transaction`, otherBody(type, details, group), fetcher, created);

/** Change another type's details (AP6.117, UI8.40). */
export const changeDetails = (formId: number, details: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("PUT", `/transaction/${encodeURIComponent(String(formId))}`, { body: details.trim() }, fetcher);

/** Whether a transaction is one of the other types (UI8.39). */
export const isOther = (t: Pick<Transaction, "title">): boolean => OTHER_TYPES.some(([type]) => type === t.title);

/** Add a referral to the patient's transactions (AP6.116, UI8.31). */
export const addReferral = (pid: number | string, draft: ReferralDraft, group: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(String(pid))}/transaction`, referralBody(draft, group), fetcher, created);
