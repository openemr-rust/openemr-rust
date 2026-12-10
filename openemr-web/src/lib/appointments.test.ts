import { describe, expect, it } from "vitest";
import { listAppointments, providerOf, startOf } from "./appointments.ts";

const row = (pc_eid: number, pc_eventDate: string, pc_startTime: string) => ({ pc_eid, pc_eventDate, pc_startTime });

describe("listAppointments", () => {
  it("asks the patient's route and puts the latest first", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify([row(1, "2025-01-02", "09:00:00"), row(2, "2025-03-04", "10:30:00"), row(3, "2025-03-04", "09:00:00")]));
    };
    const reply = await listAppointments(9731, fetcher);
    expect(asked).toBe("/apis/default/api/patient/9731/appointment");
    expect(reply.kind === "done" && reply.value.map((a) => a.pc_eid)).toEqual([2, 3, 1]);
  });
  it("tells the refusals apart, and none is empty", async () => {
    const answer = (status: number) => async () => new Response("", { status });
    expect(await listAppointments(1, answer(404))).toEqual({ kind: "done", value: [] });
    expect((await listAppointments(1, answer(401))).kind).toBe("signed-out");
    expect((await listAppointments(1, answer(403))).kind).toBe("forbidden");
    expect((await listAppointments(1, answer(500))).kind).toBe("refused");
  });
});

describe("startOf and providerOf", () => {
  it("shorten the time and join the name", () => {
    expect(startOf({ pc_eventDate: "2025-03-04", pc_startTime: "09:30:00" })).toBe("2025-03-04 09:30");
    expect(startOf({ pc_eventDate: null, pc_startTime: null })).toBe("");
    expect(providerOf({ pce_aid_fname: "Ann", pce_aid_lname: "Lee" })).toBe("Ann Lee");
    expect(providerOf({ pce_aid_fname: null, pce_aid_lname: "Lee" })).toBe("Lee");
  });
});
