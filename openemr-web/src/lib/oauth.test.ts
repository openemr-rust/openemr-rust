import { describe, expect, it, vi } from "vitest";
import { loadConsent, loadPatients, loadSignIn, post, type SignIn } from "./oauth.ts";

const signIn: SignIn = {
  client_name: "An app",
  step: "password",
  totp: false,
  u2f: null,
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

describe("loadPatients (AC4.186)", () => {
  it("sends only the names given", async () => {
    const asked: string[] = [];
    const fetcher = (async (url: string) => {
      asked.push(url);
      return new Response("{}", { status: 200 });
    }) as typeof fetch;
    await loadPatients({ fname: "", mname: "", lname: "" }, fetcher);
    await loadPatients({ fname: "A b", mname: "", lname: "C&d" }, fetcher);
    expect(asked).toEqual([
      "/oauth2/default/smart/patient-select/state",
      "/oauth2/default/smart/patient-select/state?search%5Bfname%5D=A+b&search%5Blname%5D=C%26d",
    ]);
  });

  it("says when the user may not see patients", async () => {
    const names = { fname: "", mname: "", lname: "" };
    expect(await loadPatients(names, answering(403))).toEqual({ kind: "refused" });
  });
});
