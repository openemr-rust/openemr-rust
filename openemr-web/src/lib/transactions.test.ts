import { describe, expect, it } from "vitest";
import { listTransactions, typeOf, addReferral, blankReferral, referralBody } from "./transactions.ts";
import { changeBody, changeReferral, detailsNotChanged, notChanged, referralDraftOf, savedRow } from "./transactions.ts";
import { addOther, changeDetails, isOther, otherBody, OTHER_TYPES } from "./transactions.ts";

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

describe("changeReferral", () => {
  const row = { form_id: 7, title: "LBTref", body: "Synthetic reason", refer_date: "2025-01-02", refer_diag: null, refer_risk_level: "low" };

  it("fills the form from the row, the NPIs empty", () => {
    expect(referralDraftOf(row)).toEqual({
      referralDate: "2025-01-02",
      body: "Synthetic reason",
      referByNpi: "",
      referToNpi: "",
      referDiagnosis: "",
      riskLevel: "low",
    });
    expect(referralDraftOf({ ...row, refer_risk_level: null }).riskLevel).toBe("medium");
  });

  it("puts only the fields written, by the transaction's number, with the form token", async () => {
    const draft = { ...referralDraftOf(row), body: " Synthetic new reason " };
    expect(changeBody(draft)).toEqual({ referralDate: "2025-01-02", body: "Synthetic new reason", riskLevel: "low" });
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: [] }));
    };
    expect((await changeReferral(7, draft, fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["PUT", "/apis/default/api/transaction/7"]);
    expect(JSON.parse(String(init?.body))).toEqual({ referralDate: "2025-01-02", body: "Synthetic new reason", riskLevel: "low" });
    expect(new Headers(init?.headers).get("x-csrf-token")).toBe("tok");
  });

  it("names the fields written that the saved row does not hold", () => {
    const draft = { ...referralDraftOf(row), referDiagnosis: "Synthetic angina", riskLevel: "HIGH" };
    expect(notChanged(draft, { ...row, refer_risk_level: "high" })).toEqual(["Diagnosis"]);
    expect(notChanged(referralDraftOf(row), row)).toEqual([]);
  });

  it("says nothing is unchanged when the saved row could not be read again", () => {
    expect(notChanged(referralDraftOf(row), undefined)).toBeNull();
    expect(detailsNotChanged("Synthetic", undefined)).toBeNull();
    expect(savedRow([row], 7)).toEqual(row);
    expect(savedRow([row], 8)).toBeUndefined();
    expect(savedRow("unavailable", 7)).toBeUndefined();
    expect(savedRow("denied", 7)).toBeUndefined();
    expect(savedRow(null, 7)).toBeUndefined();
  });
});

describe("addOther (UI8.39)", () => {
  it("offers OpenEMR's four other types, each named as the list names it", () => {
    expect(OTHER_TYPES.map(([type]) => typeOf({ title: type }))).toEqual(OTHER_TYPES.map(([, words]) => words));
  });

  it("posts the type, the group and the details, trimmed", async () => {
    expect(otherBody("LBTlegal", "  Synthetic subpoena ", "Default")).toEqual({ type: "LBTlegal", groupname: "Default", body: "Synthetic subpoena" });
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: [{ id: 1, form_id: 1 }] }), { status: 201 });
    };
    expect((await addOther(9731, "LBTbill", "Synthetic", "Default", fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["POST", "/apis/default/api/patient/9731/transaction"]);
  });
});

describe("changeDetails (UI8.40)", () => {
  it("puts the details alone, trimmed, by the transaction's number", async () => {
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: [] }));
    };
    expect((await changeDetails(8, " Synthetic ", fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url, init?.body]).toEqual(["PUT", "/apis/default/api/transaction/8", JSON.stringify({ body: "Synthetic" })]);
  });

  it("compares the details with the saved row's, trimmed", () => {
    const row = { form_id: 8, title: "LBTlegal", body: "Synthetic", refer_date: null, refer_diag: null, refer_risk_level: null };
    expect(detailsNotChanged(" Synthetic ", row)).toEqual([]);
    expect(detailsNotChanged("Synthetic other", row)).toEqual(["Details"]);
    expect(detailsNotChanged("Synthetic", { ...row, body: null })).toEqual(["Details"]);
  });

  it("knows the other types from a referral and an unknown type", () => {
    expect(isOther({ title: "LBTlegal" })).toBe(true);
    expect(isOther({ title: "LBTref" })).toBe(false);
    expect(isOther({ title: "LBTcustom" })).toBe(false);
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
