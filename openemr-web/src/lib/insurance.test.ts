import { describe, expect, it } from "vitest";
import { inForce, listInsurance, typeOf } from "./insurance.ts";

const policy = { uuid: "u1", type: "primary", provider: "7", plan_name: "Gold", policy_number: "P1", group_number: "G1", date: "2024-01-01", date_end: null };

describe("listInsurance", () => {
  it("reads the policies and each insurer's name once", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(String(url));
      return String(url).includes("/insurance_company/")
        ? new Response(JSON.stringify({ id: 7, name: "Synthetic Mutual" }))
        : new Response(JSON.stringify({ data: [policy, { ...policy, uuid: "u2", type: "secondary" }, { ...policy, uuid: "u3", provider: "" }] }));
    };
    const reply = await listInsurance("9a0e", fetcher);
    expect(asked).toEqual(["/apis/default/api/patient/9a0e/insurance", "/apis/default/api/insurance_company/7"]);
    expect(reply.kind === "done" && reply.value.map((p) => p.insurer)).toEqual(["Synthetic Mutual", "Synthetic Mutual", undefined]);
  });

  it("keeps the policies when the insurer cannot be read, and tells refusals apart", async () => {
    const fetcher = async (url: RequestInfo | URL) =>
      String(url).includes("/insurance_company/") ? new Response("{}", { status: 403 }) : new Response(JSON.stringify({ data: [policy] }));
    const reply = await listInsurance("9a0e", fetcher);
    expect(reply.kind === "done" && reply.value[0].insurer).toBeUndefined();
    expect(await listInsurance("x", async () => new Response("{}", { status: 404 }))).toEqual({ kind: "done", value: [] });
    expect((await listInsurance("x", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
    expect((await listInsurance("x", async () => new Response("{}", { status: 401 }))).kind).toBe("signed-out");
  });
});

describe("typeOf and inForce", () => {
  it("word the type and the dates", () => {
    expect(typeOf({ type: "primary" })).toBe("Primary");
    expect(typeOf({ type: null })).toBe("");
    expect(inForce({ date: "2024-01-01", date_end: null })).toBe("2024-01-01");
    expect(inForce({ date: "2024-01-01", date_end: "2024-12-31" })).toBe("2024-01-01 – 2024-12-31");
    expect(inForce({ date: null, date_end: null })).toBe("");
  });
});
