import { describe, expect, it } from "vitest";
import { dayOf, listEncounters } from "./encounters.ts";

describe("listEncounters", () => {
  it("reads the list from data", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ validationErrors: [], internalErrors: [], data: [{ eid: 2 }, { eid: 1 }], links: {} }));
    };
    const reply = await listEncounters("9a0e0000-0000-4000-8000-000000009731", fetcher);
    expect(asked).toBe("/apis/default/api/patient/9a0e0000-0000-4000-8000-000000009731/encounter");
    expect(reply).toEqual({ kind: "done", value: [{ eid: 2 }, { eid: 1 }] });
  });
  it("treats no encounters (404) as an empty list, and other refusals as refusals", async () => {
    const none = async () => new Response(JSON.stringify({ data: [], links: [] }), { status: 404 });
    expect(await listEncounters("x", none)).toEqual({ kind: "done", value: [] });
    const missing = async () => new Response("{}", { status: 400 });
    expect((await listEncounters("x", missing)).kind).toBe("refused");
    const denied = async () => new Response("{}", { status: 403 });
    expect((await listEncounters("x", denied)).kind).toBe("forbidden");
  });
});

describe("dayOf", () => {
  it("is the date part", () => {
    expect(dayOf("2025-01-02 10:30:00")).toBe("2025-01-02");
    expect(dayOf(null)).toBe("");
  });
});
