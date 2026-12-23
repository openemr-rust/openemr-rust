import { describe, expect, it } from "vitest";
import {
  answerChallenge,
  changePassword,
  confirmTotp,
  deleteRegistration,
  login,
  logout,
  REFUSED,
  registrations,
  session,
  signedIn,
  startTotp,
  allowed,
} from "./auth.ts";

const signed = { username: "tess", group: "Default", csrf_token: "t0k" };
const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("login", () => {
  it("posts JSON and returns the signed-in user", async () => {
    let seen: RequestInit | undefined;
    const result = await login("tess", "pw", async (_url, init) => {
      seen = init;
      return json(200, signed);
    });
    expect(result).toEqual({ kind: "signed", signed });
    expect(seen?.method).toBe("POST");
    expect(new Headers(seen?.headers).get("content-type")).toBe("application/json");
    expect(JSON.parse(String(seen?.body))).toEqual({ username: "tess", password: "pw" });
  });
  it("names the language chosen, when one is (TR13.10)", async () => {
    let seen: RequestInit | undefined;
    await login(
      "tess",
      "pw",
      async (_url, init) => {
        seen = init;
        return json(200, { ...signed, lang_id: 4 });
      },
      "4",
    );
    expect(JSON.parse(String(seen?.body))).toEqual({ username: "tess", password: "pw", language: "4" });
  });
  it("shows the service's one refusal text", async () => {
    const result = await login("tess", "no", async () =>
      json(401, { detail: "Invalid username or password" }),
    );
    expect(result).toEqual({ kind: "refused", message: REFUSED });
  });
  it("is unreachable when the request fails or the service errs", async () => {
    expect(
      await login("a", "b", async () => {
        throw new TypeError("network");
      }),
    ).toEqual({ kind: "unreachable" });
    expect(await login("a", "b", async () => json(503, {}))).toEqual({ kind: "unreachable" });
  });
});

describe("session and logout", () => {
  it("reads the session or null", async () => {
    expect(await session(async () => json(200, signed))).toEqual(signed);
    expect(await session(async () => json(401, {}))).toBeNull();
  });
  it("is signed out only on a 401: any other failure says nothing of it (UI8.47)", async () => {
    expect(await signedIn(async () => json(200, signed))).toEqual({ kind: "signed", signed });
    expect(await signedIn(async () => json(401, {}))).toEqual({ kind: "signed-out" });
    expect(await signedIn(async () => json(500, {}))).toEqual({ kind: "unreachable" });
    expect(await signedIn(async () => new Response("<html>", { status: 200 }))).toEqual({ kind: "unreachable" });
    expect(await signedIn(async () => { throw new TypeError("network"); })).toEqual({ kind: "unreachable" });
  });
  it("sends the token on logout", async () => {
    let token: string | null = null;
    const ok = await logout("t0k", async (_url, init) => {
      token = new Headers(init?.headers).get("x-csrf-token");
      return new Response(null, { status: 204 });
    });
    expect(ok).toBe(true);
    expect(token).toBe("t0k");
  });
});

describe("changePassword", () => {
  it("sends both passwords and the token", async () => {
    let seen: RequestInit | undefined;
    const result = await changePassword("t0k", "old", "New-pass-1!", async (_url, init) => {
      seen = init;
      return new Response(null, { status: 204 });
    });
    expect(result).toEqual({ kind: "changed" });
    expect(new Headers(seen?.headers).get("x-csrf-token")).toBe("t0k");
    expect(JSON.parse(String(seen?.body))).toEqual({ current_password: "old", new_password: "New-pass-1!" });
  });
  it("shows OpenEMR's reason for a refusal", async () => {
    const result = await changePassword("t0k", "old", "short", async () =>
      json(422, { detail: "Password not long enough" }),
    );
    expect(result).toEqual({ kind: "refused", message: "Password not long enough" });
  });
  it("is unreachable otherwise", async () => {
    expect(await changePassword("t", "a", "b", async () => json(403, {}))).toEqual({ kind: "unreachable" });
  });
});

describe("second factor", () => {
  it("a right password with MFA is a challenge, not a sign-in", async () => {
    const result = await login("mia", "pw", async () =>
      json(200, { mfa_required: true, challenge_id: "c1", methods: ["TOTP"] }),
    );
    expect(result).toEqual({ kind: "challenge", challenge: { mfa_required: true, challenge_id: "c1", methods: ["TOTP"] } });
  });
  it("sends the challenge id and code", async () => {
    let seen: RequestInit | undefined;
    const signed = { username: "mia", group: "Default", csrf_token: "t" };
    const result = await answerChallenge("c1", "123456", async (_url, init) => {
      seen = init;
      return json(200, signed);
    });
    expect(result).toEqual({ kind: "signed", signed });
    expect(JSON.parse(String(seen?.body))).toEqual({ challenge_id: "c1", code: "123456" });
  });
  it("a wrong code may be tried again; an expired challenge may not", async () => {
    expect(await answerChallenge("c1", "1", async () => json(422, { detail: "The code you entered was not valid" }))).toEqual({
      kind: "wrong",
      message: "The code you entered was not valid",
    });
    expect(await answerChallenge("c1", "1", async () => json(401, {}))).toEqual({ kind: "expired" });
  });
});

describe("managing second factors", () => {
  it("lists registrations", async () => {
    const list = [{ method: "TOTP", name: "App Based 2FA" }];
    expect(await registrations(async () => json(200, { registrations: list }))).toEqual(list);
    expect(await registrations(async () => json(401, {}))).toBeNull();
  });
  it("starts with the password and the token", async () => {
    let seen: RequestInit | undefined;
    const start = { secret: "S", uri: "otpauth://totp/x", qr_svg: "<svg/>" };
    const result = await startTotp("t0k", "pw", async (_url, init) => {
      seen = init;
      return json(200, start);
    });
    expect(result).toEqual({ kind: "done", value: start });
    expect(new Headers(seen?.headers).get("x-csrf-token")).toBe("t0k");
    expect(JSON.parse(String(seen?.body))).toEqual({ password: "pw" });
  });
  it("shows OpenEMR's reasons", async () => {
    expect(await startTotp("t", "pw", async () => json(409, { detail: "TOTP Method already exists and is enabled. Try again." }))).toEqual({
      kind: "refused",
      message: "TOTP Method already exists and is enabled. Try again.",
    });
    expect(await confirmTotp("t", "1", async () => new Response(null, { status: 204 }))).toEqual({ kind: "done", value: null });
    let body = "";
    await deleteRegistration("t", { method: "TOTP", name: "App Based 2FA" }, "pw", async (_url, init) => {
      body = String(init?.body);
      return new Response(null, { status: 204 });
    });
    expect(JSON.parse(body)).toEqual({ method: "TOTP", name: "App Based 2FA", password: "pw" });
  });
});

describe("allowed (UI8.45)", () => {
  it("asks the ACL route, and is no on a refusal, a failure, or an odd answer", async () => {
    let asked = "";
    const yes = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ allowed: true }));
    };
    expect(await allowed("admin", "super", yes)).toBe(true);
    expect(asked).toBe("/auth/acl/admin/super");
    expect(await allowed("admin", "super", async () => new Response(JSON.stringify({ allowed: false })))).toBe(false);
    expect(await allowed("admin", "super", async () => new Response("{}", { status: 401 }))).toBe(false);
    expect(await allowed("admin", "super", async () => new Response(JSON.stringify({ allowed: "yes" })))).toBe(false);
    expect(await allowed("admin", "super", async () => { throw new Error("down"); })).toBe(false);
  });
});
