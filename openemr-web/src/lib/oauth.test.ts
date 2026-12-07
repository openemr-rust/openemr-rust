import { describe, expect, it, vi } from "vitest";
import { loadConsent, loadSignIn, post, type SignIn } from "./oauth.ts";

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
    expect(await loadSignIn(answering(200, signIn))).toEqual({ kind: "shown", shown: signIn });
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

describe("loadConsent (AC4.185)", () => {
  it("reads what is asked, or says when nothing is", async () => {
    const consent = { client_name: "An app", cards: [] };
    expect(await loadConsent(answering(200, consent))).toEqual({ kind: "shown", shown: consent });
    expect(await loadConsent(answering(404))).toEqual({ kind: "nothing" });
  });
});

describe("post", () => {
  it("keeps the button that was pressed", () => {
    const form = document.createElement("form");
    const button = document.createElement("button");
    button.name = "deny";
    button.value = "1";
    form.append(button);
    const submit = vi.fn();
    form.submit = submit;
    post({ target: form, submitter: button } as unknown as SubmitEvent);
    expect(new FormData(form).get("deny")).toBe("1");
    expect(submit).toHaveBeenCalledOnce();
  });
});
