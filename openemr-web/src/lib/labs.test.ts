import { describe, expect, it } from "vitest";
import { listLabResults, rangeOf, valueOf } from "./labs.ts";

const glucose = {
  id: "r1",
  status: "final",
  code: { coding: [{ code: "2345-7", display: "Synthetic glucose" }] },
  effectiveDateTime: "2025-03-05T08:00:00+00:00",
  valueQuantity: { value: 105, unit: "mg/dL" },
  interpretation: [{ coding: [{ code: "H", display: "High" }] }],
  referenceRange: [{ low: { value: 70 }, high: { value: 99 } }],
};

describe("listLabResults", () => {
  it("asks for the patient's laboratory observations and shows each, newest first", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      const older = { id: "r0", status: "preliminary", code: { text: "Synthetic sodium" }, effectiveDateTime: "2024-01-02", valueString: "pending" };
      return new Response(JSON.stringify({ resourceType: "Bundle", entry: [{ resource: older }, { resource: glucose }] }));
    };
    const reply = await listLabResults("9a0e", fetcher);
    expect(asked).toBe("/apis/default/fhir/Observation?patient=9a0e&category=laboratory");
    expect(reply).toEqual({
      kind: "done",
      value: [
        { id: "r1", date: "2025-03-05", test: "Synthetic glucose", value: "105 mg/dL", range: "70 – 99", flag: "High", status: "Final" },
        { id: "r0", date: "2024-01-02", test: "Synthetic sodium", value: "pending", range: "", flag: "", status: "Preliminary" },
      ],
    });
  });
  it("passes a refusal on, and a bundle with no entry is none", async () => {
    expect((await listLabResults("9a0e", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
    expect(await listLabResults("9a0e", async () => new Response(JSON.stringify({ resourceType: "Bundle" })))).toEqual({ kind: "done", value: [] });
  });
});

describe("valueOf and rangeOf", () => {
  it("read a quantity, a concept or text, and a range of numbers or text", () => {
    expect(valueOf({ valueCodeableConcept: { coding: [{ code: "260385009", display: "Negative" }] } })).toBe("Negative");
    expect(valueOf({ valueQuantity: { value: 0 } })).toBe("0");
    expect(valueOf({})).toBe("");
    expect(rangeOf({ referenceRange: [{ low: { value: 0 }, high: { value: 5 } }] })).toBe("0 – 5");
    expect(rangeOf({ referenceRange: [{ text: "negative" }] })).toBe("negative");
    expect(rangeOf({})).toBe("");
  });
});
