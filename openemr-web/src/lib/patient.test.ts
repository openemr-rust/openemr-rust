import { describe, expect, it } from "vitest";
import { addPatient, addressLines, blankPatient, createdUuid, editPage, formOf, newPatientBody, updatePatient, patientPage, readPatient, unreadOf, UUID } from "./patient.ts";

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

describe("unreadOf (UI8.7, UI8.16)", () => {
  it("tells no such patient from one that may not be seen or could not be read", () => {
    const refused = (status: number) => unreadOf({ kind: "refused", status, message: "x" });
    expect([refused(400), refused(404)]).toEqual(["No such patient.", "No such patient."]);
    expect([refused(500), refused(503)]).toEqual(Array(2).fill("The patient could not be read. Try again shortly."));
    expect(unreadOf({ kind: "forbidden" })).toBe("You do not have permission to view patients.");
    expect(unreadOf({ kind: "unreachable" })).toBe("The service cannot be reached. Try again shortly.");
  });
});

describe("blankPatient", () => {
  it("is a new form each time, with every field of a filled one", () => {
    expect(Object.keys(blankPatient())).toEqual(Object.keys(formOf({} as never)));
    expect(newPatientBody(blankPatient())).toEqual({});
    expect(blankPatient()).not.toBe(blankPatient());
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

describe("addPatient", () => {
  const blank = { fname: "", lname: "", sex: "", DOB: "", email: "", phone_home: "", street: "", city: "", state: "", postal_code: "" };
  it("sends only what was written, trimmed", () => {
    expect(newPatientBody({ ...blank, fname: " Eve ", lname: "Gold", sex: "Female", DOB: "1990-04-01", city: "  " })).toEqual({
      fname: "Eve",
      lname: "Gold",
      sex: "Female",
      DOB: "1990-04-01",
    });
  });
  it("posts to the patient route with the form token, and reads the new uuid", async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      return String(url) === "/auth/session"
        ? new Response(JSON.stringify({ csrf_token: "tok" }))
        : new Response(JSON.stringify({ data: { pid: 9, uuid: "9a0e0000-0000-4000-8000-000000009731" } }), { status: 201 });
    };
    const sent = await addPatient({ ...blank, fname: "Eve", lname: "Gold" }, fetcher);
    expect(calls[1].url).toBe("/apis/default/api/patient");
    expect((calls[1].init?.headers as Record<string, string>)["x-csrf-token"]).toBe("tok");
    expect(createdUuid(sent)).toBe("9a0e0000-0000-4000-8000-000000009731");
    expect(createdUuid({ kind: "forbidden" })).toBeNull();
    expect(createdUuid({ kind: "done", status: 201, body: { data: { uuid: "nope" } } })).toBeNull();
  });
});

describe("updatePatient", () => {
  it("puts the written fields to the patient's route with the form token", async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(url), init });
      return String(url) === "/auth/session" ? new Response(JSON.stringify({ csrf_token: "t" })) : new Response("{}", { status: 200 });
    };
    const form = { ...formOf({ fname: "Eve", lname: "Gold", sex: "Female", DOB: "1990-04-01" } as never), city: " Lakeside " };
    expect(await updatePatient("9a0e", form, fetcher)).toMatchObject({ kind: "done", status: 200 });
    expect(calls[1].url).toBe("/apis/default/api/patient/9a0e");
    expect(calls[1].init?.method).toBe("PUT");
    expect(JSON.parse(String(calls[1].init?.body))).toEqual({ fname: "Eve", lname: "Gold", sex: "Female", DOB: "1990-04-01", city: "Lakeside" });
  });
  it("fills the form from a patient, nulls as empty", () => {
    expect(formOf({ fname: "Eve", email: null } as never).email).toBe("");
    expect(editPage("a b")).toBe("/new-patient?id=a%20b");
  });
});

describe("uuid and page", () => {
  it("accepts a uuid in any case and builds the page's address", () => {
    expect(UUID.test("9A0E0000-0000-4000-8000-000000009731")).toBe(true);
    expect(UUID.test("nope")).toBe(false);
    expect(patientPage("a b")).toBe("/patient?id=a%20b");
  });
});
