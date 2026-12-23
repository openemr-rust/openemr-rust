import { describe, expect, it } from "vitest";
import { removeIssue, removeProblem, diagnosisText, draftOf, updateIssue, updateProblem, addIssue, issueBody, addProblem, blankProblem, listIssues, listMedications, listProblems, period, problemBody } from "./issues.ts";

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

describe("addProblem", () => {
  it("sends only what was written, trimmed, with the form token", async () => {
    expect(problemBody(blankProblem())).toEqual({});
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ data: { id: 5, uuid: "u" } }), { status: 201 });
    };
    const sent = await addProblem("9a0e", { title: " Asthma ", begdate: "2020-02-03", enddate: "", diagnosis: " " }, fetcher);
    expect(sent.kind).toBe("done");
    expect(calls[1][0]).toBe("/apis/default/api/patient/9a0e/medical_problem");
    expect(calls[1][1]?.method).toBe("POST");
    expect(new Headers(calls[1][1]?.headers).get("x-csrf-token")).toBe("tok");
    expect(JSON.parse(String(calls[1][1]?.body))).toEqual({ title: "Asthma", begdate: "2020-02-03" });
  });

  it("gives the API's messages for a refusal", async () => {
    const fetcher = async (url: RequestInfo | URL) =>
      String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ validationErrors: { title: { "LengthBetween::TOO_SHORT": "too short" } } }), { status: 400 });
    expect(await addProblem("9a0e", blankProblem(), fetcher)).toEqual({ kind: "refused", messages: ["too short"] });
  });
});

describe("addIssue", () => {
  it("sends the dates with a time, to the route of its kind", async () => {
    expect(issueBody({ title: "Aspirin", begdate: "2024-05-06", enddate: "", diagnosis: "" })).toEqual({
      title: "Aspirin",
      begdate: "2024-05-06 00:00:00",
    });
    let asked = "";
    let body = "";
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/auth/session") {
        return new Response(JSON.stringify({ csrf_token: "tok" }));
      }
      asked = String(url);
      body = String(init?.body);
      return new Response(JSON.stringify({ id: 7 }), { status: 201 });
    };
    const draft = { title: "Filling", begdate: "", enddate: "2022-09-10", diagnosis: "" };
    expect((await addIssue(9731, "dental_issue", draft, fetcher)).kind).toBe("done");
    expect(asked).toBe("/apis/default/api/patient/9731/dental_issue");
    expect(JSON.parse(body)).toEqual({ title: "Filling", enddate: "2022-09-10 00:00:00" });
  });
});

describe("changing an entry", () => {
  it("fills the form from an entry, a coding typed as it would be", () => {
    expect(diagnosisText(null)).toBe("");
    expect(diagnosisText("ICD10:J45")).toBe("ICD10:J45");
    expect(diagnosisText({ J45: { code: "J45", code_type: "ICD10" }, x1: { code: "x1", code_type: null } })).toBe("ICD10:J45;x1");
    expect(draftOf({ id: 1, title: "Asthma", begdate: "2020-02-03 00:00:00", enddate: null, diagnosis: [] })).toEqual({
      title: "Asthma",
      begdate: "2020-02-03",
      enddate: "",
      diagnosis: "",
    });
  });

  it("sends PUT to the entry's route", async () => {
    const asked: [string, string][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/auth/session") {
        return new Response(JSON.stringify({ csrf_token: "tok" }));
      }
      asked.push([init?.method ?? "", String(url)]);
      return new Response(JSON.stringify({ id: "7" }));
    };
    const draft = { title: "Asthma", begdate: "2020-02-03", enddate: "2024-01-01", diagnosis: "" };
    await updateProblem("9a0e", "77bb", draft, fetcher);
    await updateIssue(9731, "surgery", 12, draft, fetcher);
    expect((await removeProblem("9a0e", "77bb", fetcher)).kind).toBe("done");
    expect((await removeIssue(9731, "medication", 13, fetcher)).kind).toBe("done");
    expect(asked.splice(2)).toEqual([
      ["DELETE", "/apis/default/api/patient/9a0e/medical_problem/77bb"],
      ["DELETE", "/apis/default/api/patient/9731/medication/13"],
    ]);
    expect(asked).toEqual([
      ["PUT", "/apis/default/api/patient/9a0e/medical_problem/77bb"],
      ["PUT", "/apis/default/api/patient/9731/surgery/12"],
    ]);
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
