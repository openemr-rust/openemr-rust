import { describe, expect, it } from "vitest";
import { listIssues, listMedications, listProblems, period } from "./issues.ts";

describe("listProblems", () => {
  it("reads the list from data, and none is empty", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ validationErrors: [], internalErrors: [], data: [{ id: 1, title: "Asthma" }], links: [] }));
    };
    expect(await listProblems("9a0e", fetcher)).toEqual({ kind: "done", value: [{ id: 1, title: "Asthma" }] });
    expect(asked).toBe("/apis/default/api/patient/9a0e/medical_problem");
    const none = async () => new Response(JSON.stringify({ data: [] }), { status: 404 });
    expect(await listProblems("9a0e", none)).toEqual({ kind: "done", value: [] });
    const denied = async () => new Response("{}", { status: 403 });
    expect((await listProblems("9a0e", denied)).kind).toBe("forbidden");
  });
});

describe("listMedications", () => {
  it("reads a bare list by pid, and tells the refusals apart", async () => {
    let asked = "";
    const ok = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify([{ id: 2, title: "Aspirin" }]));
    };
    expect((await listMedications(9731, ok)).kind).toBe("done");
    expect(asked).toBe("/apis/default/api/patient/9731/medication");
    const answer = (status: number) => async () => new Response("", { status });
    expect(await listMedications(1, answer(404))).toEqual({ kind: "done", value: [] });
    expect((await listMedications(1, answer(401))).kind).toBe("signed-out");
    expect((await listMedications(1, answer(500))).kind).toBe("refused");
  });
});

describe("listIssues", () => {
  it("asks the route of its kind", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(String(url));
      return new Response("[]");
    };
    await listIssues(9731, "surgery", fetcher);
    await listIssues(9731, "dental_issue", fetcher);
    expect(asked).toEqual(["/apis/default/api/patient/9731/surgery", "/apis/default/api/patient/9731/dental_issue"]);
  });
});

describe("period", () => {
  it("is the day, or the days from and to", () => {
    expect(period({ begdate: "2020-01-02 00:00:00", enddate: null })).toBe("2020-01-02");
    expect(period({ begdate: "2020-01-02 00:00:00", enddate: "2021-03-04 00:00:00" })).toBe("2020-01-02 – 2021-03-04");
    expect(period({ begdate: null, enddate: null })).toBe("");
  });
});
