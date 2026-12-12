import { describe, expect, it } from "vitest";
import { refusalOf, shown, getList, noneIfMissing } from "./api.ts";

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
