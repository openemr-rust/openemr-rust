import { describe, expect, it } from "vitest";
import { addressLines, patientPage, readPatient, UUID } from "./patient.ts";

describe("readPatient", () => {
  it("reads the record from data", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ validationErrors: [], internalErrors: [], data: { fname: "Eve" }, links: [] }));
    };
    const reply = await readPatient("9a0e0000-0000-4000-8000-000000009731", fetcher);
    expect(asked).toBe("/apis/default/api/patient/9a0e0000-0000-4000-8000-000000009731");
    expect(reply).toEqual({ kind: "done", value: { fname: "Eve" } });
  });
  it("passes a refusal on, and a missing patient is a refusal", async () => {
    const missing = async () => new Response(JSON.stringify({ validationErrors: { uuid: {} }, data: [] }), { status: 400 });
    expect((await readPatient("x", missing)).kind).toBe("refused");
    const out = async () => new Response("{}", { status: 401 });
    expect((await readPatient("x", out)).kind).toBe("signed-out");
  });
});

describe("addressLines", () => {
  it("leaves out what is empty", () => {
    expect(addressLines({ street: "1 Lake Rd", city: "Lakeside", state: "CA", postal_code: "90210", country_code: "USA" })).toEqual([
      "1 Lake Rd",
      "Lakeside, CA 90210",
      "USA",
    ]);
    expect(addressLines({ street: "", city: "Hillton", state: null, postal_code: null, country_code: "" })).toEqual(["Hillton"]);
    expect(addressLines({ street: null, city: null, state: null, postal_code: null, country_code: null })).toEqual([]);
  });
});

describe("uuid and page", () => {
  it("accepts a uuid in any case and builds the page's address", () => {
    expect(UUID.test("9A0E0000-0000-4000-8000-000000009731")).toBe(true);
    expect(UUID.test("nope")).toBe(false);
    expect(patientPage("a b")).toBe("/patient?id=a%20b");
  });
});
