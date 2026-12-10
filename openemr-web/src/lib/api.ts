// Calls to the standard API (AP6.124): the signed-in session's cookie, and on
// a change the session's form token in `x-csrf-token` (AP6.126).

/** The standard API's base path for the one site served (AP6.10). */
export const BASE = "/apis/default/api";

/** What a call came to. */
export type Reply<T> =
  | { kind: "done"; value: T }
  | { kind: "signed-out" }
  | { kind: "forbidden" }
  | { kind: "refused"; status: number; message: string }
  | { kind: "unreachable" };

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
    response = await fetcher(`${BASE}${path}${search}`, {
      headers: { accept: "application/json" },
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  return read<T>(response);
}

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
    return { kind: "refused", status: response.status, message: problem.message ?? "The request was refused." };
  }
  return { kind: "done", value: (await response.json()) as T };
}
