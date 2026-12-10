// A patient's medical problems and medications (UI8.12): AP6.62 and AP6.71.
import { BASE, get, send, type Listed, type Reply, type Sent } from "./api.ts";

/** A medical problem or a medication as the lists show one. */
export type Issue = {
  id: number;
  title: string | null;
  begdate: string | null;
  enddate: string | null;
  diagnosis?: string | null;
  comments?: string | null;
};

/** The patient's medical problems (AP6.62); none is an empty list. */
export async function listProblems(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Issue[]>> {
  const reply: Reply<Listed<Issue>> = await get<Listed<Issue>>(
    `/patient/${encodeURIComponent(patientUuid)}/medical_problem`,
    {},
    fetcher,
  );
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.data };
  }
  return reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;
}

/** What a person writes of a medical problem (AP6.66). */
export type ProblemDraft = { title: string; begdate: string; enddate: string; diagnosis: string };

/** A draft with nothing written. */
export const blankProblem = (): ProblemDraft => ({ title: "", begdate: "", enddate: "", diagnosis: "" });

/** Only what was written, trimmed; the API checks it (AP6.66). */
export function problemBody(draft: ProblemDraft): Partial<ProblemDraft> {
  const body: Partial<ProblemDraft> = {};
  for (const [name, value] of Object.entries(draft) as [keyof ProblemDraft, string][]) {
    if (value.trim() !== "") {
      body[name] = value.trim();
    }
  }
  return body;
}

/** Record a medical problem of a patient (AP6.66). */
export const addProblem = (patientUuid: string, draft: ProblemDraft, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(patientUuid)}/medical_problem`, problemBody(draft), fetcher);

/** The kinds of entry the list route of AP6.71 answers. */
export type Kind = "medication" | "surgery" | "dental_issue";

/** The patient's medications (AP6.71), a bare list that is `404` when none. */
export const listMedications = (pid: number | string, fetcher: typeof fetch = fetch): Promise<Reply<Issue[]>> =>
  listIssues(pid, "medication", fetcher);

/** The patient's entries of one kind (AP6.71). */
export async function listIssues(
  pid: number | string,
  kind: Kind,
  fetcher: typeof fetch = fetch,
): Promise<Reply<Issue[]>> {
  let response: Response;
  try {
    response = await fetcher(`${BASE}/patient/${encodeURIComponent(String(pid))}/${kind}`, {
      headers: { accept: "application/json" },
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.status === 401) {
    return { kind: "signed-out" };
  }
  if (response.status === 403) {
    return { kind: "forbidden" };
  }
  if (response.status === 404) {
    return { kind: "done", value: [] };
  }
  return response.ok
    ? { kind: "done", value: (await response.json()) as Issue[] }
    : { kind: "refused", status: response.status, message: "The request was refused." };
}

/** An entry's dates as "from" or "from – to", the day parts only. */
export function period(issue: Pick<Issue, "begdate" | "enddate">): string {
  const [from, to] = [(issue.begdate ?? "").slice(0, 10), (issue.enddate ?? "").slice(0, 10)];
  return to ? `${from} – ${to}` : from;
}
