// One patient's demographics (UI8.7): `GET /api/patient/:puuid` (AP6.46).
import { getOne, type Reply } from "./api.ts";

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

/** The address as lines: street, then "City, State Postal"; empty parts left out. */
export function addressLines(patient: Pick<Patient, "street" | "city" | "state" | "postal_code" | "country_code">): string[] {
  const place = [[patient.city, patient.state].filter((p) => p).join(", "), patient.postal_code]
    .filter((p) => p)
    .join(" ");
  return [patient.street, place, patient.country_code].filter((line): line is string => !!line);
}

/** The page of a patient, as the finder links to it. */
export const patientPage = (uuid: string): string => `/patient?id=${encodeURIComponent(uuid)}`;
