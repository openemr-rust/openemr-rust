// A patient's transactions (UI8.26): `GET /api/patient/:pid/transaction`
// (AP6.115), whose `data` holds one element, the array of the rows.
import { get, type Reply } from "./api.ts";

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
  return reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;
}
