// A patient's prescriptions (UI8.23): `GET /api/prescription` (AP6.81).
import { get, noneIfMissing, send, type Listed, type Reply, type Sent } from "./api.ts";

/** A prescription as the list shows one (AP6.81; the members it shows). */
export type Prescription = {
  uuid: string;
  drug: string | null;
  dosage: string | null;
  quantity: string | null;
  unit_title: string | null;
  route_title: string | null;
  interval_title: string | null;
  status: string | null;
  date_added: string | null;
};

/**
 * The patient's prescriptions, without the medication list entries the same
 * route answers (those are `UI8.12`'s medications).
 */
export async function listPrescriptions(patientUuid: string, fetcher: typeof fetch = fetch): Promise<Reply<Prescription[]>> {
  const reply = await get<Listed<Prescription>>(
    "/prescription",
    { patient_uuid: patientUuid, source_table: "prescriptions" },
    fetcher,
  );
  if (reply.kind === "done") {
    return { kind: "done", value: reply.value.data };
  }
  return noneIfMissing(reply);
}

/**
 * Stop one of the patient's prescriptions (AP6.84, UI8.35): the API marks
 * it inactive. The patient's uuid goes with it, so a prescription of
 * another patient is refused rather than stopped.
 */
export const stopPrescription = (patientUuid: string, uuid: string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("DELETE", `/prescription/${encodeURIComponent(uuid)}?${new URLSearchParams({ patient_uuid: patientUuid })}`, {}, fetcher);

/** Whether a prescription can still be stopped: `stopped` is AP6.81's word for an inactive one. */
export const stoppable = (p: Pick<Prescription, "status">): boolean => p.status !== "stopped";

/** How much, and how: "1 tablet, by mouth, twice a day", whatever is there. */
export function directions(p: Pick<Prescription, "dosage" | "unit_title" | "route_title" | "interval_title">): string {
  const amount = [p.dosage, p.unit_title].filter((part) => part).join(" ");
  return [amount, p.route_title, p.interval_title].filter((part) => part).join(", ");
}
