import { describe, expect, it } from "vitest";
import { dayAfter, listDay, listWeek, patientOf, today, weekDays, weekStart } from "./appointments.ts";
import { listMonth, monthDays, monthStart } from "./appointments.ts";
import { byProvider, type Booking } from "./appointments.ts";
import { listAppointments, providerOf, removeAppointment, startOf } from "./appointments.ts";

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

describe("removeAppointment", () => {
  it("deletes by the patient's number and the appointment's, with the form token", async () => {
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ message: "record deleted" }));
    };
    expect((await removeAppointment(9731, 41, fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["DELETE", "/apis/default/api/patient/9731/appointment/41"]);
    expect(new Headers(init?.headers).get("x-csrf-token")).toBe("tok");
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

describe("listDay", () => {
  it("asks for the day and puts the earliest first", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify([{ pc_eid: "2", pc_startTime: "10:00:00" }, { pc_eid: "1", pc_startTime: "09:00:00" }]));
    };
    const reply = await listDay("2026-12-12", fetcher);
    expect(asked).toBe("/apis/default/api/appointment?date=2026-12-12");
    expect(reply.kind === "done" && reply.value.map((b) => b.pc_eid)).toEqual(["1", "2"]);
  });
});

describe("dayAfter and today", () => {
  it("steps over months and years", () => {
    expect(dayAfter("2026-12-31", 1)).toBe("2027-01-01");
    expect(dayAfter("2024-03-01", -1)).toBe("2024-02-29");
    expect(today(new Date(2026, 0, 5, 23, 30))).toBe("2026-01-05");
  });
});

describe("patientOf", () => {
  it("joins the parts there are", () => {
    expect(patientOf({ fname: "Ada", lname: "Synthetic" })).toBe("Ada Synthetic");
    expect(patientOf({ fname: null, lname: "Synthetic" })).toBe("Synthetic");
  });
});

describe("weekStart, weekDays and listWeek", () => {
  it("start on the Monday, across a month and a year", () => {
    expect(weekStart("2025-04-05")).toBe("2025-03-31");
    expect(weekStart("2025-03-31")).toBe("2025-03-31");
    expect(weekStart("2025-04-06")).toBe("2025-03-31");
    expect(weekStart("2026-01-01")).toBe("2025-12-29");
    expect(weekDays("2025-12-29")).toEqual(["2025-12-29", "2025-12-30", "2025-12-31", "2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04"]);
  });
  it("reads the seven days and puts them in order, or answers the first failure", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      const date = new URL(String(url), "http://x").searchParams.get("date") ?? "";
      asked.push(date);
      const rows = date === "2025-04-01" ? [{ pc_eid: "2", pc_startTime: "11:00:00" }, { pc_eid: "1", pc_startTime: "09:00:00" }] : date === "2025-03-31" ? [{ pc_eid: "3", pc_startTime: "15:00:00" }] : [];
      return new Response(JSON.stringify(rows));
    };
    const reply = await listWeek("2025-03-31", fetcher);
    expect(asked.toSorted()).toEqual(weekDays("2025-03-31"));
    expect(reply.kind === "done" && reply.value.map((b) => b.pc_eid)).toEqual(["3", "1", "2"]);
    const denied = async () => new Response("{}", { status: 403 });
    expect((await listWeek("2025-03-31", denied)).kind).toBe("forbidden");
  });
});

describe("monthStart, monthDays and listMonth (UI8.41)", () => {
  it("finds the month's first day, and moves by months across years", () => {
    expect(monthStart("2025-03-17")).toBe("2025-03-01");
    expect(monthStart("2025-01-31", -1)).toBe("2024-12-01");
    expect(monthStart("2025-12-05", 1)).toBe("2026-01-01");
  });

  it("lists every day of the month, leap years included", () => {
    expect(monthDays("2024-02-01")).toHaveLength(29);
    expect(monthDays("2025-02-01")).toHaveLength(28);
    expect(monthDays("2025-04-01").at(-1)).toBe("2025-04-30");
  });

  it("reads each day of the month, and a refusal answers for the month", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(new URL(String(url), "http://x").searchParams.get("date") ?? "");
      return new Response(JSON.stringify([]));
    };
    expect(await listMonth("2025-04-01", fetcher)).toEqual({ kind: "done", value: [] });
    expect(asked.toSorted()).toEqual(monthDays("2025-04-01"));
    expect((await listMonth("2025-04-01", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
  });
});

describe("byProvider (UI8.44)", () => {
  const booking = (pc_eid: string, first: string | null, last: string | null): Booking => ({
    pc_eid,
    pc_eventDate: "2025-04-05",
    pc_startTime: "09:00:00",
    pc_title: null,
    pc_apptstatus: null,
    pc_aid: first === "Zed" ? "7" : first ? "8" : null,
    pce_aid_fname: first,
    pce_aid_lname: last,
    facility_name: null,
    fname: null,
    lname: null,
    puuid: null,
  });

  it("keeps namesakes and unassigned appointments separate (UI8.44)", () => {
    const same = booking("1", "Synthetic", "Same");
    const groups = byProvider([{ ...same, pc_aid: "7" }, { ...same, pc_eid: "2", pc_aid: "8" }, booking("3", null, null)]);
    expect(groups.map((g) => g.key)).toEqual(["7", "8", "unassigned"]);
  });

  it("groups by provider, by name, the unnamed last, keeping each group's order", () => {
    const groups = byProvider([booking("1", "Zed", "Doc"), booking("2", null, null), booking("3", "Amy", "Doc"), booking("4", "Zed", "Doc")]);
    expect(groups.map((g) => [g.provider, g.bookings.map((b) => b.pc_eid)])).toEqual([
      ["Amy Doc", ["3"]],
      ["Zed Doc", ["1", "4"]],
      ["", ["2"]],
    ]);
    expect(byProvider([])).toEqual([]);
  });
});
