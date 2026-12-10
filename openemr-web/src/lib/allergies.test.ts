import { describe, expect, it } from "vitest";
import { addAllergy, listAllergies, narrated, removeAllergy, words } from "./allergies.ts";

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

describe("narrated", () => {
  it("is the title the narrative holds, without its markup", () => {
    expect(narrated("<div xmlns='http://www.w3.org/1999/xhtml'>Cat &amp; dog &lt;hair&gt;</div>")).toBe("Cat & dog <hair>");
    expect(narrated(undefined)).toBe("");
  });
  it("is shown in place of an unknown code", async () => {
    const titled = {
      entry: [{ resource: { id: "a3", text: { div: "<div>Latex</div>" }, code: { coding: [{ code: "unknown", display: "Unknown" }] } } }],
    };
    const reply = await listAllergies("x", async () => new Response(JSON.stringify(titled)));
    expect(reply).toEqual({ kind: "done", value: [{ id: "a3", substance: "Latex", status: "", reactions: [] }] });
  });
});

describe("addAllergy and removeAllergy", () => {
  it("send to the patient's allergy routes", async () => {
    const asked: [string, string, string][] = [];
    const fetcher = async (url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/auth/session") {
        return new Response(JSON.stringify({ csrf_token: "tok" }));
      }
      asked.push([init?.method ?? "", String(url), String(init?.body)]);
      return new Response(JSON.stringify({ data: { id: 1, uuid: "u" } }), { status: init?.method === "POST" ? 201 : 200 });
    };
    await addAllergy("9a0e", { title: " Latex ", begdate: "", enddate: "", diagnosis: "" }, fetcher);
    await removeAllergy("9a0e", "77bb", fetcher);
    expect(asked).toEqual([
      ["POST", "/apis/default/api/patient/9a0e/allergy", '{"title":"Latex"}'],
      ["DELETE", "/apis/default/api/patient/9a0e/allergy/77bb", "{}"],
    ]);
  });
});
