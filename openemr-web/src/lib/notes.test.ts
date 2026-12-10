import { describe, expect, it } from "vitest";
import { encounterPage, shown, soapNotes, vitals } from "./notes.ts";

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
