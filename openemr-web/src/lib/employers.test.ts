import { describe, expect, it } from "vitest";
import { industryOf, listEmployers, occupationOf, periodOf, placeOf } from "./employers.ts";

describe("listEmployers", () => {
  it("reads the patient's records from data, none being empty", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ data: [{ uuid: "e1", name: "Synthetic Works" }] }));
    };
    expect(await listEmployers("9a0e", fetcher)).toEqual({ kind: "done", value: [{ uuid: "e1", name: "Synthetic Works" }] });
    expect(asked).toBe("/apis/default/api/patient/9a0e/employer");
    expect(await listEmployers("x", async () => new Response("{}", { status: 404 }))).toEqual({ kind: "done", value: [] });
    expect((await listEmployers("x", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
  });
});

describe("the words of a record", () => {
  it("prefer the coded titles, and join what is there", () => {
    expect(occupationOf({ occupation_codes_display: "Nurse", occupation: "RN" })).toBe("Nurse");
    expect(occupationOf({ occupation_codes_display: "", occupation: "RN" })).toBe("RN");
    expect(industryOf({ industry_codes_display: null, industry: null })).toBe("");
    expect(placeOf({ city: "Lakeside", state: "CA" })).toBe("Lakeside, CA");
    expect(placeOf({ city: null, state: "CA" })).toBe("CA");
    expect(periodOf({ start_date: "2020-01-02", end_date: "2022-03-04" })).toBe("2020-01-02 – 2022-03-04");
    expect(periodOf({ start_date: "2020-01-02 00:00:00", end_date: null })).toBe("2020-01-02");
    expect(periodOf({ start_date: null, end_date: "2022-03-04" })).toBe("– 2022-03-04");
    expect(periodOf({ start_date: null, end_date: null })).toBe("");
  });
});
