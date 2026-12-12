import { describe, expect, it } from "vitest";
import { directions, listPrescriptions, stopPrescription, stoppable } from "./prescriptions.ts";

describe("listPrescriptions", () => {
  it("asks for the patient's prescriptions only, and reads data", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ data: [{ uuid: "r1", drug: "Amoxicillin" }] }));
    };
    const reply = await listPrescriptions("9a0e", fetcher);
    const query = new URL(asked, "http://x").searchParams;
    expect(new URL(asked, "http://x").pathname).toBe("/apis/default/api/prescription");
    expect(query.get("patient_uuid")).toBe("9a0e");
    expect(query.get("source_table")).toBe("prescriptions");
    expect(reply).toEqual({ kind: "done", value: [{ uuid: "r1", drug: "Amoxicillin" }] });
  });

  it("tells refusals apart", async () => {
    expect((await listPrescriptions("x", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
    expect((await listPrescriptions("x", async () => new Response("{}", { status: 401 }))).kind).toBe("signed-out");
    expect((await listPrescriptions("x", async () => new Response("{}", { status: 400 }))).kind).toBe("refused");
  });
});

describe("stopPrescription", () => {
  it("deletes by the prescription's uuid, naming the patient, with the form token", async () => {
    const calls: [string, RequestInit | undefined][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(url), init]);
      return String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ message: "record deleted" }));
    };
    expect((await stopPrescription("9a0e", "r 1", fetcher)).kind).toBe("done");
    const [url, init] = calls.at(-1) ?? ["", undefined];
    expect([init?.method, url]).toEqual(["DELETE", "/apis/default/api/prescription/r%201?patient_uuid=9a0e"]);
    expect(new Headers(init?.headers).get("x-csrf-token")).toBe("tok");
  });

  it("tells a refusal apart", async () => {
    const fetcher = async (url: RequestInfo | URL) =>
      String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "tok" })) : new Response("{}", { status: 403 });
    expect((await stopPrescription("9a0e", "r1", fetcher)).kind).toBe("forbidden");
  });
});

describe("stoppable", () => {
  it("is every prescription not already stopped", () => {
    expect(stoppable({ status: "active" })).toBe(true);
    expect(stoppable({ status: "completed" })).toBe(true);
    expect(stoppable({ status: "stopped" })).toBe(false);
  });
});

describe("directions", () => {
  it("joins what is there", () => {
    expect(directions({ dosage: "1", unit_title: "tablet", route_title: "By Mouth", interval_title: "b.i.d." })).toBe(
      "1 tablet, By Mouth, b.i.d.",
    );
    expect(directions({ dosage: null, unit_title: null, route_title: "By Mouth", interval_title: null })).toBe("By Mouth");
    expect(directions({ dosage: "", unit_title: null, route_title: null, interval_title: null })).toBe("");
  });
});
