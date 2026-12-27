import { expect, it } from "vitest";
import { addSoapNote, addVitals, updateSoapNote } from "./notes.ts";
import { addOther, addReferral, blankReferral } from "./transactions.ts";

const note = { subjective: "Synthetic", objective: "", assessment: "", plan: "" };
const vitals = { bps: "", bpd: "", pulse: "65", respiration: "", temperature: "", oxygen_saturation: "", weight: "", height: "", note: "" };

function reply(status: number, body: string): typeof fetch {
  return async (url) => String(url) === "/auth/session"
    ? Response.json({ csrf_token: "synthetic" })
    : new Response(body, { status });
}

it("keeps a draft without the expected status and identifiers (UI8.47, AP6.57, AP6.60, AP6.116)", async () => {
  for (const [status, body] of [
    [201, "{"], [201, "{}"], [200, "<html>"], [201, "null"],
    [201, '{"sid":1,"vid":2,"data":[{"id":1}]}'],
    [201, '{"sid":false,"vid":"2","fid":1,"data":[{"id":1,"form_id":2}]}'],
    [201, '{"sid":1,"vid":2,"fid":0,"data":[{"id":0,"form_id":0}]}'],
    [200, '{"sid":1,"vid":2,"fid":3,"data":[{"id":1,"form_id":1}]}'],
  ] as const) {
    const service = reply(status, body);
    expect((await addSoapNote(1, 2, note, service)).kind).toBe("unconfirmed");
    expect((await addVitals(1, 2, vitals, service)).kind).toBe("unconfirmed");
    expect((await addReferral(1, blankReferral("2026-12-01"), "Default", service)).kind).toBe("unconfirmed");
    expect((await addOther(1, "LBTbill", "Synthetic", "Default", service)).kind).toBe("unconfirmed");
  }
});

it("requires confirmation of the edited note (UI8.47, AP6.58)", async () => {
  for (const body of ["{}", '{"sid":"2"}', "<html>"]) {
    expect((await updateSoapNote(1, 2, 3, note, reply(200, body))).kind).toBe("unconfirmed");
  }
});
