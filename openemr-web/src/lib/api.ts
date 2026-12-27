// Calls to the standard API (AP6.124): the signed-in session's cookie, and on
// a change the session's form token in `x-csrf-token` (AP6.126).
import { signedIn } from "./auth.ts";

/** The standard API's base path for the one site served (AP6.10). */
export const BASE = "/apis/default/api";

/** The FHIR API's base path (FH7.1). */
export const FHIR = "/apis/default/fhir";

/** What a call came to. */
export type Reply<T> =
  | { kind: "done"; value: T }
  | { kind: "signed-out" }
  | { kind: "forbidden" }
  | { kind: "refused"; status: number; message: string }
  | { kind: "unreachable" };

/**
 * A list as a screen holds it: not read yet (`null`), the rows, or why there
 * are none to show.
 */
export type Shown<T> = T[] | "denied" | "unavailable" | null;

/** What a list's reply leaves the screen holding (a sign-out is `unavailable` here). */
export const shown = <T>(reply: Reply<T[]>): Exclude<Shown<T>, null> =>
  reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";

/** A list route's answer (AP6.4). */
export type Listed<T> = {
  validationErrors: unknown;
  internalErrors: unknown;
  data: T[];
  links: Record<string, string>;
};

/** `GET` a route of the API with a query; empty values are left out. */
export async function get<T>(
  path: string,
  query: Record<string, string | number | undefined> = {},
  fetcher: typeof fetch = fetch,
  base: string = BASE,
): Promise<Reply<T>> {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined && value !== "") {
      params.set(key, String(value));
    }
  }
  const search = params.size > 0 ? `?${params}` : "";
  let response: Response;
  try {
    response = await fetcher(`${base}${path}${search}`, {
      headers: { accept: "application/json" },
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  return read<T>(response);
}

/**
 * What a change came to (UI8.47). `unreachable` is only when it was never
 * sent; once sent, a lost answer is `unconfirmed` and an error `failed`.
 */
export type Sent =
  | { kind: "done"; status: number; body: unknown }
  | { kind: "signed-out" }
  | { kind: "forbidden" }
  | { kind: "refused"; messages: string[] }
  | { kind: "failed"; status: number }
  | { kind: "unconfirmed" }
  | { kind: "unreachable" };

/** A positive numeric record identifier in a create response (UI8.47). */
export const recordId = (id: unknown): id is number =>
  typeof id === "number" && Number.isSafeInteger(id) && id > 0;

/**
 * Send a change to a route (AP6.126): the session's form token goes in
 * `x-csrf-token`, read from `/auth/session` just before. Only a `401` is
 * signed out; any other failure to read the session sends nothing.
 */
export async function send(
  method: "POST" | "PUT" | "DELETE",
  path: string,
  body: unknown,
  fetcher: typeof fetch = fetch,
  confirms?: (status: number, result: unknown) => boolean,
): Promise<Sent> {
  const content = JSON.stringify(body);
  const who = await signedIn(fetcher);
  if (who.kind !== "signed") {
    return who;
  }
  let response: Response;
  try {
    response = await fetcher(`${BASE}${path}`, {
      method,
      headers: { "content-type": "application/json", accept: "application/json", "x-csrf-token": who.signed.csrf_token },
      body: content,
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unconfirmed" };
  }
  if (response.status === 401) {
    return { kind: "signed-out" };
  }
  if (response.status === 403) {
    return { kind: "forbidden" };
  }
  if (response.status === 400) {
    return { kind: "refused", messages: await messages(response) };
  }
  if (!response.ok) {
    return { kind: "failed", status: response.status };
  }
  const result: unknown = await response.json().catch(() => null);
  if (confirms && !confirms(response.status, result)) {
    return { kind: "unconfirmed" };
  }
  return { kind: "done", status: response.status, body: result };
}

/** The refusal's messages, wherever the body keeps them (AP6.38's form). */
async function messages(response: Response): Promise<string[]> {
  const body: unknown = await response.json().catch(() => null);
  const found: string[] = [];
  const walk = (value: unknown): void => {
    if (typeof value === "string") {
      found.push(value);
    } else if (Array.isArray(value)) {
      value.forEach(walk);
    } else if (value && typeof value === "object") {
      Object.values(value).forEach(walk);
    }
  };
  walk(body);
  return found.length > 0 ? found : ["The request was refused."];
}

/** What a person is told when a sent change may have been saved: a second one could repeat it. */
const UNCONFIRMED = "The service did not confirm the change, so it may or may not have been saved. Check before sending it again.";

/** Why the service made no change, by its status. */
const FAILED: Record<number, string> = {
  404: "Nothing was changed: the record was not found. It may have been deleted.",
  409: "Nothing was changed: the change conflicts with what is stored. Read the page again first.",
  413: "Nothing was changed: what was written is too long.",
};

/** What a person is told when a change did not land (UI8.47; `denied` when not allowed). */
export function refusalOf(sent: Sent, denied: string): string[] {
  switch (sent.kind) {
    case "forbidden":
      return [denied];
    case "refused":
      return sent.messages;
    case "signed-out":
      return ["You are signed out, so nothing was changed. Sign in again in another window, then try again here."];
    case "unreachable":
      return ["The service cannot be reached. Try again shortly."];
    case "failed":
      return [FAILED[sent.status] ?? (sent.status < 500 ? "Nothing was changed: the service refused the change." : UNCONFIRMED)];
    default:
      // No answer, or one that does not say what was made.
      return [UNCONFIRMED];
  }
}

/** A list route's reply, where `404` means none (AP6.56): an empty list. */
export const noneIfMissing = <T>(reply: Reply<T[]>): Reply<T[]> =>
  reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;

/** `GET` a route that answers a bare list, `404` when there is none. */
export const getList = async <T>(path: string, fetcher: typeof fetch = fetch): Promise<Reply<T[]>> =>
  noneIfMissing(await get<T[]>(path, {}, fetcher));

/** `GET` one record of a single-record route: its `data` (AP6.4). */
export async function getOne<T>(path: string, fetcher: typeof fetch = fetch): Promise<Reply<T>> {
  const reply = await get<{ data: T }>(path, {}, fetcher);
  return reply.kind === "done" ? { kind: "done", value: reply.value.data } : reply;
}

async function read<T>(response: Response): Promise<Reply<T>> {
  if (response.status === 401) {
    return { kind: "signed-out" };
  }
  if (response.status === 403) {
    return { kind: "forbidden" };
  }
  if (!response.ok) {
    const problem = (await response.json().catch(() => ({}))) as { message?: string };
    return { kind: "refused", status: response.status, message: problem?.message ?? "The request was refused." };
  }
  try {
    return { kind: "done", value: (await response.json()) as T };
  } catch {
    return { kind: "unreachable" };
  }
}
