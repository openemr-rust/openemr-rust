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

/** A resource the application asks for (AC4.185). */
export type Card = {
  key: string;
  name: string;
  context: string;
  /** English constants. */
  description: string[];
  actions: { value: string; label: string }[];
  categories: { value: string; label: string; selected: boolean }[];
};

/** What the consent page shows (AC4.185). */
export type Consent = {
  client_name: string;
  username: string;
  csrf_token: string;
  cards: Card[];
  /** Scopes sent as given, with no choice. */
  carried: string[];
  /** The other choices. */
  scopes: string[];
  offline_until: string | null;
};

export type Loaded<T> = { kind: "shown"; shown: T } | { kind: "nothing" } | { kind: "unreachable" };

/** Where the sign-in form posts (AC4.100). */
export const SIGN_IN_ACTION = "/oauth2/default/login";

/** Where the consent form posts (AC4.107). */
export const CONSENT_ACTION = "/oauth2/default/device/code";

async function load<T>(url: string, fetcher: typeof fetch): Promise<Loaded<T>> {
  try {
    const response = await fetcher(url, { credentials: "same-origin" });
    if (response.ok) {
      return { kind: "shown", shown: (await response.json()) as T };
    }
    return response.status === 404 ? { kind: "nothing" } : { kind: "unreachable" };
  } catch {
    return { kind: "unreachable" };
  }
}

/** Read the sign-in an application is waiting on, if there is one. */
export const loadSignIn = (fetcher: typeof fetch = fetch) => load<SignIn>(`${SIGN_IN_ACTION}/state`, fetcher);

/** Read what the application asks the signed-in user to allow. */
export const loadConsent = (fetcher: typeof fetch = fetch) => load<Consent>("/oauth2/default/consent/state", fetcher);

/**
 * Let the browser post the form, so that the service's redirects are followed
 * as they are. Posting it from script leaves out the button that was pressed,
 * so that is added first.
 */
export function post(event: SubmitEvent): void {
  const form = event.target as HTMLFormElement;
  const pressed = event.submitter as HTMLButtonElement | null;
  if (pressed?.name) {
    const input = document.createElement("input");
    input.type = "hidden";
    input.name = pressed.name;
    input.value = pressed.value;
    form.append(input);
  }
  form.submit();
}
