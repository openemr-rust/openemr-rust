import { describe, expect, it } from "vitest";
import { readiness } from "./health.ts";

describe("readiness", () => {
  it("is ready on 200", async () => {
    expect(await readiness(async () => new Response(null, { status: 200 }))).toBe("ready");
  });
  it("is unavailable on 503", async () => {
    expect(await readiness(async () => new Response(null, { status: 503 }))).toBe("unavailable");
  });
  it("is unreachable when the request fails", async () => {
    expect(
      await readiness(async () => {
        throw new TypeError("network");
      }),
    ).toBe("unreachable");
  });
});
