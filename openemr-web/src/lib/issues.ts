// A patient's medical problems and medications (UI8.12): AP6.62 and AP6.71.
import { BASE, get, send, type Listed, type Reply, type Sent } from "./api.ts";

/** A medical problem or a medication as the lists show one. */
export type Issue = {
  id: number;
  title: string | null;
  begdate: string | null;
  enddate: string | null;
  uuid?: string | null;
  /** Text as stored, or AP6.64's coding for a medical problem. */
  diagnosis?: string | Coding[] | Record<string, Coding> | null;
  comments?: string | null;
};

/** One code of a diagnosis (AP6.64). */
export type Coding = { code: string | number | null; code_type: string | null };

/** A diagnosis as it is typed: `TYPE:CODE` parts joined by `;` (AP6.64). */
export function diagnosisText(diagnosis: Issue["diagnosis"]): string {
  if (diagnosis === null || diagnosis === undefined) {
    return "";
  }
  if (typeof diagnosis === "string") {
    return diagnosis;
  }
  return Object.values(diagnosis)
    .map((c) => (c.code_type ? `${c.code_type}:${c.code ?? ""}` : String(c.code ?? "")))
    .join(";");
}

/** The form's fields filled from an entry, the dates as days. */
export const draftOf = (issue: Issue): ProblemDraft => ({
  title: issue.title ?? "",
  begdate: (issue.begdate ?? "").slice(0, 10),
  enddate: (issue.enddate ?? "").slice(0, 10),
  diagnosis: diagnosisText(issue.diagnosis),
});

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

/** A date of the form as AP6.72 takes one: the day at midnight. */
const atMidnight = (day: string): string => (/^\d{4}-\d{2}-\d{2}$/.test(day) ? `${day} 00:00:00` : day);

/** Only what was written, trimmed, the dates with a time (AP6.72). */
export function issueBody(draft: ProblemDraft): Partial<ProblemDraft> {
  const body = problemBody(draft);
  if (body.begdate) {
    body.begdate = atMidnight(body.begdate);
  }
  if (body.enddate) {
    body.enddate = atMidnight(body.enddate);
  }
  return body;
}

/** Record a medication, surgery or dental issue of a patient (AP6.72). */
export const addIssue = (pid: number | string, kind: Kind, draft: ProblemDraft, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", `/patient/${encodeURIComponent(String(pid))}/${kind}`, issueBody(draft), fetcher);

/** Change a medical problem (AP6.67): a field left empty is not sent, so it keeps its value. */
export const updateProblem = (
  patientUuid: string,
  problemUuid: string,
  draft: ProblemDraft,
  fetcher: typeof fetch = fetch,
): Promise<Sent> =>
  send(
    "PUT",
    `/patient/${encodeURIComponent(patientUuid)}/medical_problem/${encodeURIComponent(problemUuid)}`,
    problemBody(draft),
    fetcher,
  );

/** Change an entry (AP6.72): the four fields are set from the body, so an absent one is cleared. */
export const updateIssue = (
  pid: number | string,
  kind: Kind,
  id: number | string,
  draft: ProblemDraft,
  fetcher: typeof fetch = fetch,
): Promise<Sent> =>
  send("PUT", `/patient/${encodeURIComponent(String(pid))}/${kind}/${encodeURIComponent(String(id))}`, issueBody(draft), fetcher);

/** Delete a medical problem (AP6.68). */
export const removeProblem = (patientUuid: string, problemUuid: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send(
    "DELETE",
    `/patient/${encodeURIComponent(patientUuid)}/medical_problem/${encodeURIComponent(problemUuid)}`,
    {},
    fetcher,
  );

/** Delete an entry (AP6.72). */
export const removeIssue = (pid: number | string, kind: Kind, id: number | string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("DELETE", `/patient/${encodeURIComponent(String(pid))}/${kind}/${encodeURIComponent(String(id))}`, {}, fetcher);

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
