import { describe, expect, it } from "vitest";
import { displayComment, localDate, logType, serviceDate, tamperReport } from "./audit.ts";

const answer = (status: number, body: unknown) => async () =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("tamper report", () => {
  it("converts dates both ways", () => {
    expect(serviceDate("2097-01-02T03:04")).toBe("2097-01-02 03:04:00");
    expect(serviceDate("2097-01-02T03:04:05")).toBe("2097-01-02 03:04:05");
    expect(serviceDate("")).toBe("");
    expect(localDate("2097-01-02 03:04:05")).toBe("2097-01-02T03:04:05");
  });

  it("asks with the fields given and reads each answer", async () => {
    let asked = "";
    const report = { start_date: "a", end_date: "b", lines: [], complete: true };
    const fetcher = (async (url: string) => {
      asked = url;
      return answer(200, report)();
    }) as unknown as typeof fetch;
    expect(await tamperReport({ start_date: "2097-01-02 00:00:00", form_pid: "", sortby: "user" }, fetcher)).toEqual({
      kind: "done",
      report,
    });
    expect(asked).toBe("/audit/tamper?start_date=2097-01-02+00%3A00%3A00&sortby=user");
    expect(await tamperReport({}, answer(401, {}) as unknown as typeof fetch)).toEqual({ kind: "signed-out" });
    expect(await tamperReport({}, answer(403, {}) as unknown as typeof fetch)).toEqual({ kind: "forbidden" });
    expect(await tamperReport({}, answer(400, { title: "Bad Request", detail: "Start Date should not be greater than End Date" }) as unknown as typeof fetch)).toEqual({
      kind: "refused",
      message: "Start Date should not be greater than End Date",
    });
    const down = (async () => {
      throw new TypeError("down");
    }) as unknown as typeof fetch;
    expect(await tamperReport({}, async () => new Response("{"))).toEqual({ kind: "unreachable" });
    expect(await tamperReport({}, answer(200, {}))).toEqual({ kind: "unreachable" });
    for (const line of [null, { kind: "changed" }, { kind: "deleted" }]) {
      expect(await tamperReport({}, answer(200, { ...report, lines: [line] }))).toEqual({ kind: "unreachable" });
    }
    expect(await tamperReport({}, down)).toEqual({ kind: "unreachable" });
  });

  it("names the failing checksums", () => {
    const m = { old: "a", new: "b" };
    expect(logType({ main: m, api: m })).toBe("Main and API");
    expect(logType({ main: m, api: null })).toBe("Main");
    expect(logType({ main: null, api: m })).toBe("API");
  });

  it("shows comments as the page does", () => {
    const upper = (s: string) => s.toUpperCase();
    expect(displayComment(btoa(" success: 192.0.2.1 "), upper)).toBe("SUCCESS: 192.0.2.1");
    expect(displayComment(btoa("viewed encounter 4"), upper)).toBe("viewed ENCOUNTER 4");
    expect(displayComment(btoa("a\xffb"), upper)).toBe("a?b");
    expect(displayComment("not base64!", upper)).toBe("not base64!");
  });
});
