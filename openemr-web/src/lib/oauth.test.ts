import { describe, expect, it } from "vitest";
import { loadSignIn, type SignIn } from "./oauth.ts";

const signIn: SignIn = {
  client_name: "An app",
  step: "password",
  csrf_token: "t",
  ask_email: false,
  patients: false,
  message: null,
};

const answering = (status: number, body: unknown = {}) =>
  (async () => new Response(JSON.stringify(body), { status })) as typeof fetch;

describe("loadSignIn (AC4.183)", () => {
  it("shows the sign-in the service holds", async () => {
    expect(await loadSignIn(answering(200, signIn))).toEqual({ kind: "shown", signIn });
  });

  it("says when no application is waiting", async () => {
    expect(await loadSignIn(answering(404))).toEqual({ kind: "nothing" });
  });

  it("treats any other answer, or none, as unreachable", async () => {
    expect(await loadSignIn(answering(500))).toEqual({ kind: "unreachable" });
    const failing = (async () => {
      throw new TypeError("offline");
    }) as typeof fetch;
    expect(await loadSignIn(failing)).toEqual({ kind: "unreachable" });
  });
});
