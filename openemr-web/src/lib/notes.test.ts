import { describe, expect, it } from "vitest";
import { addSoapNote, addVitals, updateSoapNote, vitalsBody, encounterPage, shown, soapNotes, vitals } from "./notes.ts";

describe("soapNotes and vitals", () => {
  it("ask the encounter's route and read a bare list", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(String(url));
      return new Response(JSON.stringify([{ id: 1 }]));
    };
    expect(await soapNotes(9731, 97410, fetcher)).toEqual({ kind: "done", value: [{ id: 1 }] });
    expect((await vitals(9731, 97410, fetcher)).kind).toBe("done");
    expect(asked).toEqual([
      "/apis/default/api/patient/9731/encounter/97410/soap_note",
      "/apis/default/api/patient/9731/encounter/97410/vital",
    ]);
  });
  it("treat 404 as nothing recorded and tell the other refusals apart", async () => {
    const answer = (status: number) => async () => new Response("", { status });
    expect(await soapNotes(1, 2, answer(404))).toEqual({ kind: "done", value: [] });
    expect((await soapNotes(1, 2, answer(401))).kind).toBe("signed-out");
    expect((await vitals(1, 2, answer(403))).kind).toBe("forbidden");
    expect((await vitals(1, 2, answer(500))).kind).toBe("refused");
    const down = async () => {
      throw new TypeError("network");
    };
    expect((await vitals(1, 2, down)).kind).toBe("unreachable");
  });
});

describe("addSoapNote", () => {
  it("sends only the parts written, with the session's form token", async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      return String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ sid: 1, fid: 2 }), { status: 201 });
    };
    const sent = await addSoapNote(9731, 97410, { subjective: " Cough ", objective: "", assessment: "  ", plan: "Rest" }, fetcher);
    expect(sent).toEqual({ kind: "done", status: 201, body: { sid: 1, fid: 2 } });
    expect(calls[1].url).toBe("/apis/default/api/patient/9731/encounter/97410/soap_note");
    expect(calls[1].init?.method).toBe("POST");
    expect((calls[1].init?.headers as Record<string, string>)["x-csrf-token"]).toBe("tok");
    expect(JSON.parse(String(calls[1].init?.body))).toEqual({ subjective: "Cough", plan: "Rest" });
  });
  it("tells a refusal's messages, a signed-out session and a refused token apart", async () => {
    const withSession = (answer: Response) => async (url: RequestInfo | URL) =>
      String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "t" })) : answer;
    const fields = { subjective: "x", objective: "", assessment: "", plan: "" };
    const refused = await addSoapNote(1, 2, fields, withSession(new Response(JSON.stringify({ subjective: ["Too short"] }), { status: 400 })));
    expect(refused).toEqual({ kind: "refused", messages: ["Too short"] });
    expect((await addSoapNote(1, 2, fields, withSession(new Response("{}", { status: 403 })))).kind).toBe("forbidden");
    expect((await addSoapNote(1, 2, fields, async () => new Response("{}", { status: 401 }))).kind).toBe("signed-out");
  });
});

describe("updateSoapNote", () => {
  it("puts the parts written to the note's route", async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "t" })) : new Response('{"sid":"7"}', { status: 200 });
    };
    const sent = await updateSoapNote(9731, 97410, 7, { subjective: "Better", objective: "", assessment: "", plan: " Rest " }, fetcher);
    expect(sent).toMatchObject({ kind: "done", status: 200 });
    expect(calls[1].url).toBe("/apis/default/api/patient/9731/encounter/97410/soap_note/7");
    expect(calls[1].init?.method).toBe("PUT");
    expect(JSON.parse(String(calls[1].init?.body))).toEqual({ subjective: "Better", plan: "Rest" });
  });
});

describe("addVitals", () => {
  const blank = { bps: "", bpd: "", pulse: "", respiration: "", temperature: "", oxygen_saturation: "", weight: "", height: "", note: "" };
  it("sends only what was written, trimmed", () => {
    expect(vitalsBody({ ...blank, bps: " 120 ", bpd: "80", note: "  " })).toEqual({ bps: "120", bpd: "80" });
  });
  it("posts it to the encounter's vital route with the form token", async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response(JSON.stringify({ vid: 1, fid: 2 }), { status: 201 });
    };
    expect(await addVitals(9731, 97410, { ...blank, pulse: "62" }, fetcher)).toMatchObject({ kind: "done", status: 201 });
    expect(calls[1].url).toBe("/apis/default/api/patient/9731/encounter/97410/vital");
    expect(JSON.parse(String(calls[1].init?.body))).toEqual({ pulse: "62" });
  });
});

describe("shown", () => {
  it("lists the measurements with units, leaving out empty and zero ones", () => {
    const record = { id: 1, date: null, note: null, bps: "120", bps_unit: "mmHg", bpd: 0, pulse: "62", weight: "", height: null };
    expect(shown({ ...record, pulse: "62.000000", pulse_unit: "/min" })[1]).toEqual(["Pulse", "62 /min"]);
    expect(shown(record)).toEqual([
      ["BP Systolic", "120 mmHg"],
      ["Pulse", "62"],
    ]);
  });
});

describe("encounterPage", () => {
  it("names the patient, the pid and the encounter", () => {
    expect(encounterPage("9a0e", 9731, 97410)).toBe("/encounter?patient=9a0e&pid=9731&eid=97410");
  });
});
