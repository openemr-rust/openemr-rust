import { describe, expect, it } from "vitest";
import { listAllergies, words } from "./allergies.ts";

const bundle = {
  resourceType: "Bundle",
  entry: [
    {
      resource: {
        id: "a1",
        code: { coding: [{ code: "91936005", display: "Penicillin allergy" }], text: "Penicillin" },
        clinicalStatus: { coding: [{ code: "active", display: "Active" }] },
        reaction: [{ manifestation: [{ text: "hives" }, { coding: [{ code: "271807003" }] }] }],
      },
    },
    { resource: { id: "a2", code: { coding: [{ display: "Dust" }] } } },
  ],
};

describe("listAllergies", () => {
  it("asks FHIR for the patient's allergies and reads each in words", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify(bundle));
    };
    const reply = await listAllergies("9a0e", fetcher);
    expect(asked).toBe("/apis/default/fhir/AllergyIntolerance?patient=9a0e");
    expect(reply).toEqual({
      kind: "done",
      value: [
        { id: "a1", substance: "Penicillin", status: "Active", reactions: ["hives", "271807003"] },
        { id: "a2", substance: "Dust", status: "", reactions: [] },
      ],
    });
  });
  it("is empty for a bundle with no entry, and passes refusals on", async () => {
    const empty = async () => new Response(JSON.stringify({ resourceType: "Bundle" }));
    expect(await listAllergies("x", empty)).toEqual({ kind: "done", value: [] });
    const denied = async () => new Response("{}", { status: 403 });
    expect((await listAllergies("x", denied)).kind).toBe("forbidden");
    const out = async () => new Response("{}", { status: 401 });
    expect((await listAllergies("x", out)).kind).toBe("signed-out");
  });
});

describe("words", () => {
  it("prefers text, then display, then code", () => {
    expect(words({ text: "T", coding: [{ display: "D" }] })).toBe("T");
    expect(words({ coding: [{ code: "c" }, { display: "D" }] })).toBe("D");
    expect(words({ coding: [{ code: "c" }] })).toBe("c");
    expect(words(undefined)).toBe("");
  });
});
