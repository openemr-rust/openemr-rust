// One patient's demographics (UI8.7): `GET /api/patient/:puuid` (AP6.46).
import { getOne, send, type Reply, type Sent } from "./api.ts";

/** The patient columns the demographics screen shows (AP6.45). */
export type Patient = {
  uuid: string;
  pid: number;
  pubpid: string;
  title: string | null;
  fname: string | null;
  mname: string | null;
  lname: string | null;
  DOB: string | null;
  sex: string | null;
  street: string | null;
  city: string | null;
  state: string | null;
  postal_code: string | null;
  country_code: string | null;
  phone_home: string | null;
  phone_cell: string | null;
  phone_biz: string | null;
  email: string | null;
  language: string | null;
};

/** A uuid as the API takes one (AP6.46 refuses anything else with `400`). */
export const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The patient whose uuid is `uuid`. */
export function readPatient(uuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Patient>> {
  return getOne<Patient>(`/patient/${encodeURIComponent(uuid)}`, fetcher);
}

/** Why a patient is not shown (UI8.7, UI8.16): there is none (`400`, AP6.46), it may not be seen, or it could not be read. */
export function unreadOf(reply: Exclude<Reply<Patient>, { kind: "done" } | { kind: "signed-out" }>): string {
  if (reply.kind === "forbidden") {
    return "You do not have permission to view patients.";
  }
  if (reply.kind === "refused") {
    return reply.status === 400 || reply.status === 404 ? "No such patient." : "The patient could not be read. Try again shortly.";
  }
  return "The service cannot be reached. Try again shortly.";
}

/** What a new patient is entered with (AP6.47: the first four are required). */
export type NewPatient = {
  fname: string;
  lname: string;
  sex: string;
  DOB: string;
  email: string;
  phone_home: string;
  street: string;
  city: string;
  state: string;
  postal_code: string;
};

/** The form with nothing written. */
export const blankPatient = (): NewPatient => ({
  fname: "",
  lname: "",
  sex: "",
  DOB: "",
  email: "",
  phone_home: "",
  street: "",
  city: "",
  state: "",
  postal_code: "",
});

/** The values `sex` may be given, OpenEMR's `sex` list. */
export const SEXES = ["Female", "Male", "UNK"] as const;

/** Only what was written, trimmed; the API checks it (AP6.47). */
export function newPatientBody(patient: NewPatient): Record<string, string> {
  const body: Record<string, string> = {};
  for (const [name, value] of Object.entries(patient)) {
    if (value.trim() !== "") {
      body[name] = value.trim();
    }
  }
  return body;
}

/** Enter a patient (AP6.48). */
export const addPatient = (patient: NewPatient, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("POST", "/patient", newPatientBody(patient), fetcher);

/** Change a patient (AP6.49): the fields written; one left empty is left as it is. */
export const updatePatient = (uuid: string, patient: NewPatient, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("PUT", `/patient/${encodeURIComponent(uuid)}`, newPatientBody(patient), fetcher);

/** The form's fields from a patient read (a null becomes empty). */
export function formOf(patient: Patient): NewPatient {
  const text = (value: string | null | undefined): string => value ?? "";
  return {
    fname: text(patient.fname),
    lname: text(patient.lname),
    sex: text(patient.sex),
    DOB: text(patient.DOB),
    email: text(patient.email),
    phone_home: text(patient.phone_home),
    street: text(patient.street),
    city: text(patient.city),
    state: text(patient.state),
    postal_code: text(patient.postal_code),
  };
}

/** The page that edits a patient. */
export const editPage = (uuid: string): string => `/new-patient?id=${encodeURIComponent(uuid)}`;

/** The uuid of the patient a successful `POST /api/patient` made (AP6.48), if the answer has one. */
export function createdUuid(sent: Sent): string | null {
  if (sent.kind !== "done") {
    return null;
  }
  const data = (sent.body as { data?: { uuid?: unknown } } | null)?.data;
  return typeof data?.uuid === "string" && UUID.test(data.uuid) ? data.uuid : null;
}

/** The address as lines: street, then "City, State Postal"; empty parts left out. */
export function addressLines(patient: Pick<Patient, "street" | "city" | "state" | "postal_code" | "country_code">): string[] {
  const place = [[patient.city, patient.state].filter((p) => p).join(", "), patient.postal_code]
    .filter((p) => p)
    .join(" ");
  return [patient.street, place, patient.country_code].filter((line): line is string => !!line);
}

/** The page of a patient, as the finder links to it. */
export const patientPage = (uuid: string): string => `/patient?id=${encodeURIComponent(uuid)}`;
