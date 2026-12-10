// What was recorded at an encounter (UI8.9): SOAP notes (AP6.56) and vitals
// (AP6.59), each a bare list that is `404` when empty.
import { BASE, send, type Reply, type Sent } from "./api.ts";

/** A SOAP note (AP6.56; the members it shows). */
export type SoapNote = {
  id: number;
  date: string | null;
  subjective: string | null;
  objective: string | null;
  assessment: string | null;
  plan: string | null;
};

/** A vitals record (AP6.59): the measurements are decimals as text. */
export type Vitals = {
  id: number;
  date: string | null;
  note: string | null;
} & Partial<Record<Measurement, string | number | null>> &
  Partial<Record<`${Measurement}_unit`, string | null>>;

/** The measurements the screen shows, in this order, with their labels. */
export const MEASUREMENTS = [
  ["bps", "BP Systolic"],
  ["bpd", "BP Diastolic"],
  ["pulse", "Pulse"],
  ["respiration", "Respiration"],
  ["temperature", "Temperature"],
  ["oxygen_saturation", "Oxygen Saturation"],
  ["weight", "Weight"],
  ["height", "Height"],
  ["BMI", "BMI"],
] as const;

export type Measurement = (typeof MEASUREMENTS)[number][0];

async function bare<T>(path: string, fetcher: typeof fetch): Promise<Reply<T[]>> {
  let response: Response;
  try {
    response = await fetcher(`${BASE}${path}`, { headers: { accept: "application/json" }, credentials: "same-origin" });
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
  if (!response.ok) {
    return { kind: "refused", status: response.status, message: "The request was refused." };
  }
  return { kind: "done", value: (await response.json()) as T[] };
}

const encounterPath = (pid: number | string, eid: number | string, kind: string): string =>
  `/patient/${encodeURIComponent(String(pid))}/encounter/${encodeURIComponent(String(eid))}/${kind}`;

/** The SOAP notes of an encounter. */
export const soapNotes = (pid: number | string, eid: number | string, fetcher: typeof fetch = fetch) =>
  bare<SoapNote>(encounterPath(pid, eid, "soap_note"), fetcher);

/** The parts of a SOAP note one writes (AP6.57). */
export type SoapFields = Pick<SoapNote, "subjective" | "objective" | "assessment" | "plan">;

/** The shortest a part may be, when it is not empty (AP6.57). */
export const SHORTEST = 2;

/** Parts that are empty are left out, as the API takes them as absent. */
export function soapBody(fields: Record<keyof SoapFields, string>): Partial<SoapFields> {
  const body: Partial<SoapFields> = {};
  for (const [name, value] of Object.entries(fields) as [keyof SoapFields, string][]) {
    if (value.trim() !== "") {
      body[name] = value.trim();
    }
  }
  return body;
}

/** Write a SOAP note at an encounter (AP6.57). */
export const addSoapNote = (
  pid: number | string,
  eid: number | string,
  fields: Record<keyof SoapFields, string>,
  fetcher: typeof fetch = fetch,
): Promise<Sent> => send("POST", encounterPath(pid, eid, "soap_note"), soapBody(fields), fetcher);

/** The numbers a person may enter (AP6.60), with their labels. */
export const ENTERED = MEASUREMENTS.filter(([name]) => name !== "BMI") as unknown as readonly (readonly [
  Exclude<Measurement, "BMI">,
  string,
])[];

export type VitalsDraft = Record<Exclude<Measurement, "BMI"> | "note", string>;

/** Only what was written, trimmed; the API checks the numbers (AP6.60). */
export function vitalsBody(draft: VitalsDraft): Record<string, string> {
  const body: Record<string, string> = {};
  for (const [name, value] of Object.entries(draft)) {
    if (value.trim() !== "") {
      body[name] = value.trim();
    }
  }
  return body;
}

/** Record vitals at an encounter (AP6.60). */
export const addVitals = (
  pid: number | string,
  eid: number | string,
  draft: VitalsDraft,
  fetcher: typeof fetch = fetch,
): Promise<Sent> => send("POST", encounterPath(pid, eid, "vital"), vitalsBody(draft), fetcher);

/** Change a SOAP note (AP6.58): every part is set from the body, so an absent one is cleared. */
export const updateSoapNote = (
  pid: number | string,
  eid: number | string,
  sid: number | string,
  fields: Record<keyof SoapFields, string>,
  fetcher: typeof fetch = fetch,
): Promise<Sent> =>
  send("PUT", `${encounterPath(pid, eid, "soap_note")}/${encodeURIComponent(String(sid))}`, soapBody(fields), fetcher);

/** The vitals taken at an encounter, newest first. */
export const vitals = (pid: number | string, eid: number | string, fetcher: typeof fetch = fetch) =>
  bare<Vitals>(encounterPath(pid, eid, "vital"), fetcher);

/** The measurements a record has, as "label: value unit", leaving out empty ones. */
export function shown(record: Vitals): [string, string][] {
  const out: [string, string][] = [];
  for (const [name, label] of MEASUREMENTS) {
    const value = record[name];
    if (value === null || value === undefined || value === "" || Number(value) === 0) {
      continue;
    }
    const unit = record[`${name}_unit`];
    // Decimals come as text at their column's scale ("62.000000"): drop the zeros.
    const number = Number(value);
    const text = Number.isFinite(number) ? String(number) : String(value);
    out.push([label, unit ? `${text} ${unit}` : text]);
  }
  return out;
}

/** The page of an encounter, as the demographics screen links to it. */
export const encounterPage = (patient: string, pid: number, eid: number): string =>
  `/encounter?patient=${encodeURIComponent(patient)}&pid=${pid}&eid=${eid}`;
