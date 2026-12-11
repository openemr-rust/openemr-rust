import { describe, expect, it } from "vitest";
import { refusalOf, shown } from "./api.ts";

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
