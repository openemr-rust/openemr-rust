import { describe, expect, it } from "vitest";
import { listImmunizations } from "./immunizations.ts";

describe("listImmunizations", () => {
  it("asks FHIR for the patient's doses and lists them newest first", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(
        JSON.stringify({
          entry: [
            { resource: { id: "i1", status: "completed", vaccineCode: { coding: [{ code: "140", display: "Influenza" }] }, occurrenceDateTime: "2023-10-01T09:00:00+00:00", lotNumber: "L1" } },
            { resource: { id: "i2", status: "entered-in-error", vaccineCode: { coding: [{ code: "08" }] }, occurrenceDateTime: "2024-02-03T09:00:00+00:00" } },
            { resource: { id: "i3", status: "odd" } },
          ],
        }),
      );
    };
    const reply = await listImmunizations("9a0e", fetcher);
    expect(asked).toBe("/apis/default/fhir/Immunization?patient=9a0e");
    expect(reply).toEqual({
      kind: "done",
      value: [
        { id: "i2", vaccine: "08", date: "2024-02-03", status: "Entered in error", lot: "" },
        { id: "i1", vaccine: "Influenza", date: "2023-10-01", status: "Completed", lot: "L1" },
        { id: "i3", vaccine: "Unknown", date: "", status: "odd", lot: "" },
      ],
    });
  });

  it("is empty without entries, and passes refusals on", async () => {
    expect(await listImmunizations("x", async () => new Response("{}"))).toEqual({ kind: "done", value: [] });
    expect((await listImmunizations("x", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
  });
});
