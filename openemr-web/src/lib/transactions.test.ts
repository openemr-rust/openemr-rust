import { describe, expect, it } from "vitest";
import { listTransactions, typeOf } from "./transactions.ts";

describe("listTransactions", () => {
  it("reads the rows from data's one element, none being empty", async () => {
    let asked = "";
    const row = { form_id: 1, title: "LBTref", body: "Synthetic reason", refer_date: "2025-01-02", refer_diag: "", refer_risk_level: "low" };
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ data: [[row]] }));
    };
    expect(await listTransactions(9731, fetcher)).toEqual({ kind: "done", value: [row] });
    expect(asked).toBe("/apis/default/api/patient/9731/transaction");
    expect(await listTransactions(1, async () => new Response(JSON.stringify({ data: [] })))).toEqual({ kind: "done", value: [] });
    expect((await listTransactions(1, async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
  });
});

describe("typeOf", () => {
  it("names OpenEMR's types, and keeps others as stored", () => {
    expect(typeOf({ title: "LBTref" })).toBe("Referral");
    expect(typeOf({ title: "LBTcustom" })).toBe("LBTcustom");
    expect(typeOf({ title: null })).toBe("");
  });
});
