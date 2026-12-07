/** What the OAuth 2 sign-in page shows (AC4.183). */
export type SignIn = {
  client_name: string;
  step: "password" | "code";
  csrf_token: string;
  ask_email: boolean;
  patients: boolean;
  /** The English constant of the last refusal. */
  message: string | null;
};

export type SignInResult = { kind: "shown"; signIn: SignIn } | { kind: "nothing" } | { kind: "unreachable" };

/** Where the sign-in form posts (AC4.100). */
export const SIGN_IN_ACTION = "/oauth2/default/login";

/** Read the sign-in an application is waiting on, if there is one. */
export async function loadSignIn(fetcher: typeof fetch = fetch): Promise<SignInResult> {
  try {
    const response = await fetcher(`${SIGN_IN_ACTION}/state`, { credentials: "same-origin" });
    if (response.ok) {
      return { kind: "shown", signIn: (await response.json()) as SignIn };
    }
    return response.status === 404 ? { kind: "nothing" } : { kind: "unreachable" };
  } catch {
    return { kind: "unreachable" };
  }
}
