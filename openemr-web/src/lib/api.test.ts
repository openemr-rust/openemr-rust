import { describe, expect, it } from "vitest";
import { refusalOf, send, shown, getList, noneIfMissing } from "./api.ts";

describe("shown", () => {
  it("keeps the rows, and names why there are none", () => {
    expect(shown({ kind: "done", value: [1, 2] })).toEqual([1, 2]);
    expect(shown({ kind: "forbidden" })).toBe("denied");
    expect(shown({ kind: "signed-out" })).toBe("unavailable");
    expect(shown({ kind: "refused", status: 500, message: "x" })).toBe("unavailable");
    expect(shown({ kind: "unreachable" })).toBe("unavailable");
  });
});

describe("refusalOf", () => {
  it("says why a change did not land", () => {
    expect(refusalOf({ kind: "forbidden" }, "Not yours.")).toEqual(["Not yours."]);
    expect(refusalOf({ kind: "refused", messages: ["Title is required."] }, "x")).toEqual(["Title is required."]);
    expect(refusalOf({ kind: "unreachable" }, "x")).toEqual(["The service cannot be reached. Try again shortly."]);
  });

  it("tells a change that was not made from one that may have been (UI8.47)", () => {
    const failed = (status: number) => refusalOf({ kind: "failed", status }, "x").join();
    expect(failed(404)).toMatch(/^Nothing was changed: the record was not found/);
    expect(failed(409)).toMatch(/^Nothing was changed: the change conflicts/);
    expect(failed(413)).toMatch(/^Nothing was changed: what was written is too long/);
    expect(failed(422)).toBe("Nothing was changed: the service refused the change.");
    const unsure = /may or may not have been saved\. Check before sending it again\.$/;
    expect(failed(500)).toMatch(unsure);
    expect(failed(504)).toMatch(unsure);
    expect(refusalOf({ kind: "unconfirmed" }, "x").join()).toMatch(unsure);
    // Saved, by an answer that does not say what was made.
    expect(refusalOf({ kind: "done", status: 201, body: null }, "x").join()).toMatch(unsure);
    expect(refusalOf({ kind: "signed-out" }, "x").join()).toMatch(/^You are signed out, so nothing was changed\./);
  });
});

describe("send (UI8.47)", () => {
  /** A service whose session and route answer with these statuses; `null` is no answer. */
  const service = (session: number | null, route: number | null) => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(String(url));
      const status = String(url) === "/auth/session" ? session : route;
      if (status === null) {
        throw new TypeError("network");
      }
      return new Response(JSON.stringify({ csrf_token: "tok" }), { status });
    };
    return { asked, sent: () => send("POST", "/x", { note: "Synthetic" }, fetcher) };
  };

  it("is signed out only on a 401, and sends nothing when the session cannot be read", async () => {
    for (const [session, kind] of [[401, "signed-out"], [500, "unreachable"], [503, "unreachable"], [null, "unreachable"]] as const) {
      const { asked, sent } = service(session, 200);
      expect(await sent()).toEqual({ kind });
      expect(asked).toEqual(["/auth/session"]);
    }
  });

  it("names what a sent change came to", async () => {
    expect(await service(200, 200).sent()).toMatchObject({ kind: "done", status: 200 });
    expect(await service(200, 401).sent()).toEqual({ kind: "signed-out" });
    expect(await service(200, 403).sent()).toEqual({ kind: "forbidden" });
    expect((await service(200, 400).sent()).kind).toBe("refused");
    for (const status of [404, 409, 413, 500, 503]) {
      expect(await service(200, status).sent()).toEqual({ kind: "failed", status });
    }
    expect(await service(200, null).sent()).toEqual({ kind: "unconfirmed" });
  });
});

describe("getList and noneIfMissing", () => {
  it("read a bare list, and a 404 as none; other refusals stay", async () => {
    let asked = "";
    const ok = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify([{ id: 1 }]));
    };
    expect(await getList<{ id: number }>("/patient/1/surgery", ok)).toEqual({ kind: "done", value: [{ id: 1 }] });
    expect(asked).toBe("/apis/default/api/patient/1/surgery");
    const answer = (status: number) => async () => new Response("{}", { status });
    expect(await getList("/x", answer(404))).toEqual({ kind: "done", value: [] });
    expect((await getList("/x", answer(500))).kind).toBe("refused");
    expect((await getList("/x", answer(403))).kind).toBe("forbidden");
    expect(noneIfMissing({ kind: "refused", status: 400, message: "no" })).toEqual({ kind: "refused", status: 400, message: "no" });
  });
});
