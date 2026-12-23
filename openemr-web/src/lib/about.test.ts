import { describe, expect, it } from "vitest";
import { readRegistration, readVersion, versionString } from "./about.ts";

const v = { v_major: 8, v_minor: 6, v_patch: 0, v_realpatch: 0, v_tag: "", v_database: 589, v_acl: 15 };

describe("versionString", () => {
  it("writes the version as OpenEMR does", () => {
    expect(versionString(v)).toBe("8.6.0");
    expect(versionString({ ...v, v_tag: "-dev" })).toBe("8.6.0-dev");
    expect(versionString({ ...v, v_realpatch: 2 })).toBe("8.6.0.2");
    expect(versionString({ ...v, v_tag: "-dev", v_realpatch: 2 })).toBe("8.6.0-dev.2");
  });
});

describe("readVersion and readRegistration", () => {
  it("ask their routes, and put the status in words", async () => {
    const asked: string[] = [];
    const fetcher = async (url: RequestInfo | URL) => {
      asked.push(String(url));
      return new Response(JSON.stringify(String(url).endsWith("/version") ? v : { status: "UNREGISTERED" }));
    };
    expect(await readVersion(fetcher)).toEqual({ kind: "done", value: v });
    expect(await readRegistration(fetcher)).toEqual({ kind: "done", value: "Not registered" });
    expect(asked).toEqual(["/apis/default/api/version", "/apis/default/api/product"]);
    expect((await readVersion(async () => new Response("{}", { status: 500 }))).kind).toBe("refused");
  });
});
