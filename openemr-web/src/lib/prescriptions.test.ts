import { describe, expect, it } from "vitest";
import { directions, listPrescriptions } from "./prescriptions.ts";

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

describe("directions", () => {
  it("joins what is there", () => {
    expect(directions({ dosage: "1", unit_title: "tablet", route_title: "By Mouth", interval_title: "b.i.d." })).toBe(
      "1 tablet, By Mouth, b.i.d.",
    );
    expect(directions({ dosage: null, unit_title: null, route_title: "By Mouth", interval_title: null })).toBe("By Mouth");
    expect(directions({ dosage: "", unit_title: null, route_title: null, interval_title: null })).toBe("");
  });
});
