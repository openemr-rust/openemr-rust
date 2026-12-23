/** Who is signed in, as `/auth/login` and `/auth/session` answer (AC4.41). */
export type Signed = {
  username: string;
  group: string;
  csrf_token: string;
  /** Expired and in its grace time: ask for a change (AC4.53). */
  password_expired?: boolean;
  /** The language chosen at sign-in (TR13.10). */
  lang_id?: number;
};

/** The password was right; a second factor is wanted (AC4.60). */
export type Challenge = {
  mfa_required: true;
  challenge_id: string;
  /** `TOTP`, `U2F`. */
  methods: string[];
  /** For `U2F`: what to ask the security key (AC4.67). */
  u2f?: U2fRequest;
};

/** The WebAuthn request for OpenEMR's U2F keys, each value base64url. */
export type U2fRequest = { challenge: string; app_id: string; key_handles: string[] };

/** A security key's answer, each value base64url. */
export type U2fAssertion = {
  key_handle: string;
  client_data_json: string;
  authenticator_data: string;
  signature: string;
};

/** What a sign-in came to. */
export type LoginResult =
  | { kind: "signed"; signed: Signed }
  | { kind: "challenge"; challenge: Challenge }
  | { kind: "refused"; message: string }
  | { kind: "unreachable" };

/** The one refusal text (AC4.43), if the service sends none. */
export const REFUSED = "Invalid username or password";

/** Sign in. Every refusal reads the same (AC4.43). */
export async function login(
  username: string,
  password: string,
  fetcher: typeof fetch = fetch,
  language?: string,
): Promise<LoginResult> {
  let response: Response;
  try {
    response = await fetcher("/auth/login", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(language === undefined ? { username, password } : { username, password, language }),
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.ok) {
    const answer = (await response.json()) as Signed | Challenge;
    return "mfa_required" in answer && answer.mfa_required
      ? { kind: "challenge", challenge: answer }
      : { kind: "signed", signed: answer as Signed };
  }
  if (response.status === 401) {
    const problem = (await response.json().catch(() => ({}))) as { detail?: string };
    return { kind: "refused", message: problem.detail ?? REFUSED };
  }
  return { kind: "unreachable" };
}

/** Who is signed in: only a `401` says no one is; any other failure says nothing about it (UI8.47). */
export type SignedIn = { kind: "signed"; signed: Signed } | { kind: "signed-out" } | { kind: "unreachable" };

/** Ask who is signed in. */
export async function signedIn(fetcher: typeof fetch = fetch): Promise<SignedIn> {
  try {
    const response = await fetcher("/auth/session", { credentials: "same-origin" });
    if (response.ok) {
      return { kind: "signed", signed: (await response.json()) as Signed };
    }
    return response.status === 401 ? { kind: "signed-out" } : { kind: "unreachable" };
  } catch {
    return { kind: "unreachable" };
  }
}

/** The signed-in user, or `null`, also when that cannot be read. */
export async function session(fetcher: typeof fetch = fetch): Promise<Signed | null> {
  const who = await signedIn(fetcher);
  return who.kind === "signed" ? who.signed : null;
}

/**
 * Whether the signed-in user passes the ACL `section`/`value`
 * (`GET /auth/acl/{section}/{value}`); no on any failure or when signed out.
 */
export async function allowed(section: string, value: string, fetcher: typeof fetch = fetch): Promise<boolean> {
  try {
    const response = await fetcher(`/auth/acl/${encodeURIComponent(section)}/${encodeURIComponent(value)}`, { credentials: "same-origin" });
    return response.ok && ((await response.json()) as { allowed?: unknown }).allowed === true;
  } catch {
    return false;
  }
}

/** Sign out, carrying the session's token (AC4.45). */
export async function logout(token: string, fetcher: typeof fetch = fetch): Promise<boolean> {
  try {
    const response = await fetcher("/auth/logout", {
      method: "POST",
      headers: { "content-type": "application/json", "x-csrf-token": token },
      body: "{}",
      credentials: "same-origin",
    });
    return response.status === 204;
  } catch {
    return false;
  }
}

/** What a password change came to (AC4.54). */
export type ChangeResult = { kind: "changed" } | { kind: "refused"; message: string } | { kind: "unreachable" };

/** Change one's own password, carrying the session's token. */
export async function changePassword(
  token: string,
  currentPassword: string,
  newPassword: string,
  fetcher: typeof fetch = fetch,
): Promise<ChangeResult> {
  let response: Response;
  try {
    response = await fetcher("/auth/password", {
      method: "POST",
      headers: { "content-type": "application/json", "x-csrf-token": token },
      body: JSON.stringify({ current_password: currentPassword, new_password: newPassword }),
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.status === 204) {
    return { kind: "changed" };
  }
  if (response.status === 422) {
    const problem = (await response.json().catch(() => ({}))) as { detail?: string };
    return { kind: "refused", message: problem.detail ?? "Password update error!" };
  }
  return { kind: "unreachable" };
}

/** What a second-factor answer came to (AC4.60): a wrong code may be tried
 * again; an expired or unknown challenge means signing in again. */
export type ChallengeResult =
  | { kind: "signed"; signed: Signed }
  | { kind: "wrong"; message: string }
  | { kind: "expired" }
  | { kind: "unreachable" };

/** Answer a challenge with a TOTP code. */
export async function answerChallenge(
  challengeId: string,
  code: string,
  fetcher: typeof fetch = fetch,
): Promise<ChallengeResult> {
  return answer({ challenge_id: challengeId, code }, fetcher);
}

/** Answer a challenge with a security key's answer (AC4.67). */
export async function answerU2f(
  challengeId: string,
  assertion: U2fAssertion,
  fetcher: typeof fetch = fetch,
): Promise<ChallengeResult> {
  return answer({ challenge_id: challengeId, u2f: assertion }, fetcher);
}

async function answer(body: unknown, fetcher: typeof fetch): Promise<ChallengeResult> {
  let response: Response;
  try {
    response = await fetcher("/auth/mfa", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.ok) {
    return { kind: "signed", signed: (await response.json()) as Signed };
  }
  if (response.status === 422) {
    const problem = (await response.json().catch(() => ({}))) as { detail?: string };
    return { kind: "wrong", message: problem.detail ?? "The code you entered was not valid" };
  }
  if (response.status === 401) {
    return { kind: "expired" };
  }
  return { kind: "unreachable" };
}

/** A registered second factor (AC4.62). */
export type Registration = { method: string; name: string };

/** A new TOTP key to scan. */
export type TotpStart = { secret: string; uri: string; qr_svg: string };

/** What a second-factor change came to. */
export type MfaResult<T> = { kind: "done"; value: T } | { kind: "refused"; message: string } | { kind: "unreachable" };

async function postWithToken<T>(
  path: string,
  token: string,
  body: unknown,
  fetcher: typeof fetch,
  read: (response: Response) => Promise<T>,
): Promise<MfaResult<T>> {
  let response: Response;
  try {
    response = await fetcher(path, {
      method: "POST",
      headers: { "content-type": "application/json", "x-csrf-token": token },
      body: JSON.stringify(body),
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.ok) {
    return { kind: "done", value: await read(response) };
  }
  if ([404, 409, 422].includes(response.status)) {
    const problem = (await response.json().catch(() => ({}))) as { detail?: string };
    return { kind: "refused", message: problem.detail ?? "Refused" };
  }
  return { kind: "unreachable" };
}

/** The signed-in user's second factors, or `null` when they cannot be had. */
export async function registrations(fetcher: typeof fetch = fetch): Promise<Registration[] | null> {
  try {
    const response = await fetcher("/auth/mfa/registrations", { credentials: "same-origin" });
    return response.ok ? ((await response.json()) as { registrations: Registration[] }).registrations : null;
  } catch {
    return null;
  }
}

/** Ask for a new TOTP key, giving the password again. */
export function startTotp(token: string, password: string, fetcher: typeof fetch = fetch): Promise<MfaResult<TotpStart>> {
  return postWithToken("/auth/mfa/totp", token, { password }, fetcher, async (r) => (await r.json()) as TotpStart);
}

/** Register the new key with a code from the app. */
export function confirmTotp(token: string, code: string, fetcher: typeof fetch = fetch): Promise<MfaResult<null>> {
  return postWithToken("/auth/mfa/totp/confirm", token, { code }, fetcher, async () => null);
}

/** Delete a second factor, giving the password again. */
export function deleteRegistration(
  token: string,
  registration: Registration,
  password: string,
  fetcher: typeof fetch = fetch,
): Promise<MfaResult<null>> {
  return postWithToken("/auth/mfa/registrations/delete", token, { ...registration, password }, fetcher, async () => null);
}
