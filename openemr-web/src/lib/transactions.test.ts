import { describe, expect, it } from "vitest";
import { listTransactions, typeOf, addReferral, blankReferral, referralBody } from "./transactions.ts";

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

describe("addReferral", () => {
  it("sends a referral's type and group, and only the fields written", async () => {
    const draft = { ...blankReferral("2025-05-06"), body: "  Synthetic cardiology  ", referByNpi: "1234567893" };
    expect(referralBody(draft, "Default")).toEqual({ type: "LBTref", groupname: "Default", referralDate: "2025-05-06", body: "Synthetic cardiology", referByNpi: "1234567893", riskLevel: "medium" });
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: [{ id: 1, form_id: 1 }] }), { status: 201 });
    };
    expect((await addReferral(9731, draft, "Default", fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["POST", "/apis/default/api/patient/9731/transaction"]);
    expect(JSON.parse(String(init?.body))).toEqual(referralBody(draft, "Default"));
  });
});
