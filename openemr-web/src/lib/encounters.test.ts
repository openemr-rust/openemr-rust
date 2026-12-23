import { describe, expect, it } from "vitest";
import { blankEncounter, createdNumber, dayOf, encounterBody, listClasses, listEncounters, listVisitCategories, findEncounter, updateReason } from "./encounters.ts";
import { changeOfEncounter, draftOfEncounter, encounterNotChanged, updateEncounter, type Encounter } from "./encounters.ts";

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

describe("listVisitCategories", () => {
  it("reads the bare list of AP6.131", async () => {
    let asked = "";
    const rows = [{ pc_catid: 5, pc_catname: "Office Visit", pc_cattype: 0 }];
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify(rows));
    };
    expect(await listVisitCategories(fetcher)).toEqual({ kind: "done", value: rows });
    expect(asked).toBe("/apis/default/api/visit_category");
  });
});

describe("listClasses", () => {
  it("keeps the active options, and reads an empty list (404) as none", async () => {
    const rows = [
      { option_id: "AMB", title: "Outpatient", activity: 1 },
      { option_id: "OLD", title: "Retired", activity: 0 },
    ];
    expect(await listClasses(async () => new Response(JSON.stringify(rows)))).toEqual({ kind: "done", value: [{ option_id: "AMB", title: "Outpatient" }] });
    expect(await listClasses(async () => new Response("", { status: 404 }))).toEqual({ kind: "done", value: [] });
  });
});

describe("encounterBody", () => {
  it("leaves out an empty date and reason", () => {
    expect(encounterBody({ ...blankEncounter(), pc_catid: "5" })).toEqual({ pc_catid: "5", class_code: "AMB" });
    expect(encounterBody({ pc_catid: "9", class_code: "VR", date: " 2026-12-12 ", reason: " Cough " })).toEqual({ pc_catid: "9", class_code: "VR", date: "2026-12-12", reason: "Cough" });
  });
});

describe("createdNumber", () => {
  it("is the encounter number of AP6.54's answer", () => {
    expect(createdNumber({ kind: "done", status: 201, body: { data: { encounter: 12 } } })).toBe(12);
    expect(createdNumber({ kind: "done", status: 201, body: null })).toBeNull();
    expect(createdNumber({ kind: "forbidden" })).toBeNull();
  });
});

describe("findEncounter and updateReason", () => {
  it("find the encounter by its number, and send the reason with who changes it", async () => {
    const listed = async () => new Response(JSON.stringify({ data: [{ euuid: "e1", eid: 5, reason: "Old" }, { euuid: "e2", eid: 6, reason: "Other" }] }));
    expect(await findEncounter("9a0e", "6", listed)).toEqual({ kind: "done", value: { euuid: "e2", eid: 6, reason: "Other" } });
    expect(await findEncounter("9a0e", 7, listed)).toEqual({ kind: "done", value: null });
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: {} }));
    };
    expect((await updateReason("9a0e", "e2", "  New reason ", { username: "pat", group: "Default" }, fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["PUT", "/apis/default/api/patient/9a0e/encounter/e2"]);
    expect(JSON.parse(String(init?.body))).toEqual({ reason: "New reason", user: "pat", group: "Default" });
  });
});

describe("changing an encounter (UI8.37)", () => {
  const encounter: Encounter = {
    euuid: "e1",
    eid: 5,
    date: "2025-05-06 00:00:00",
    reason: "Old",
    class_title: "ambulatory",
    pc_catname: "Office Visit",
    facility_name: null,
    provider_username: null,
    pc_catid: 5,
    class_code: "AMB",
  };

  it("fills the form from the encounter", () => {
    expect(draftOfEncounter(encounter)).toEqual({ pc_catid: "5", class_code: "AMB", date: "2025-05-06", reason: "Old" });
    expect(draftOfEncounter({ ...encounter, pc_catid: null, class_code: null, date: null, reason: null })).toEqual({ pc_catid: "", class_code: "", date: "", reason: "" });
  });

  it("sends the reason always, and the rest only when changed", () => {
    const before = draftOfEncounter(encounter);
    expect(changeOfEncounter(before, before)).toEqual({ reason: "Old" });
    expect(changeOfEncounter(before, { ...before, reason: " ", date: "2025-05-07", pc_catid: "9" })).toEqual({ reason: "", date: "2025-05-07", pc_catid: "9" });
    expect(changeOfEncounter(before, { ...before, date: "" })).toEqual({ reason: "Old" });
  });

  it("names the fields sent that did not take", () => {
    const body = { reason: "New", date: "2025-05-07", pc_catid: "9" };
    expect(encounterNotChanged(body, { ...encounter, pc_catid: "9" })).toEqual(["Date of Service"]);
    expect(encounterNotChanged(body, { ...encounter, pc_catid: 9, date: "2025-05-07 00:00:00" })).toEqual([]);
    // Not read again, it says nothing of what was changed.
    expect(encounterNotChanged(body, null)).toEqual([]);
  });

  it("puts the body with who changes it", async () => {
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ data: {} }));
    };
    await updateEncounter("9a0e", "e1", { reason: "New", pc_catid: "9" }, { username: "pat", group: "Default" }, fetcher);
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["PUT", "/apis/default/api/patient/9a0e/encounter/e1"]);
    expect(JSON.parse(String(init?.body))).toEqual({ reason: "New", pc_catid: "9", user: "pat", group: "Default" });
  });
});
