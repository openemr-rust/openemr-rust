import { describe, expect, it } from "vitest";
import { blankSearch, findPatients, displayName, PAGE } from "./patients.ts";

const empty = blankSearch();

describe("findPatients", () => {
  it("asks for one row more than a page, sorted, leaving out empty fields", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      asked = String(url);
      expect(init?.credentials).toBe("same-origin");
      return new Response(JSON.stringify({ validationErrors: [], internalErrors: [], data: [], links: {} }));
    };
    const reply = await findPatients({ ...empty, lname: " Smi ", city: " Lake ", email: "a@example.org", postal_code: "0210", phone_cell: "555-0199" }, 25, fetcher);
    expect(reply.kind).toBe("done");
    const query = new URL(asked, "http://x").searchParams;
    expect(new URL(asked, "http://x").pathname).toBe("/apis/default/api/patient");
    expect(query.get("lname")).toBe("Smi");
    expect(query.has("fname")).toBe(false);
    expect([query.get("city"), query.get("email"), query.get("postal_code"), query.get("phone_cell")]).toEqual(["Lake", "a@example.org", "0210", "555-0199"]);
    expect(query.get("_limit")).toBe(String(PAGE + 1));
    expect(query.get("_offset")).toBe("25");
    expect(query.get("_sort")).toBe("lname,fname");
  });
  it("tells signed out, forbidden, refused and unreachable apart", async () => {
    const answer = (status: number) => async () => new Response("{}", { status });
    expect((await findPatients(empty, 0, answer(401))).kind).toBe("signed-out");
    expect((await findPatients(empty, 0, answer(403))).kind).toBe("forbidden");
    expect((await findPatients(empty, 0, answer(500))).kind).toBe("refused");
    const down = async () => {
      throw new TypeError("network");
    };
    expect((await findPatients(empty, 0, down)).kind).toBe("unreachable");
  });
});

describe("displayName", () => {
  it("is last, first middle, whatever is there", () => {
    expect(displayName({ fname: "Eve", mname: "A", lname: "Gold" })).toBe("Gold, Eve A");
    expect(displayName({ fname: "Eve", mname: "", lname: null })).toBe("Eve");
  });
});
