// A patient's prescriptions (UI8.23): `GET /api/prescription` (AP6.81).
import { get, type Listed, type Reply } from "./api.ts";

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
  return reply.kind === "refused" && reply.status === 404 ? { kind: "done", value: [] } : reply;
}

/** How much, and how: "1 tablet, by mouth, twice a day", whatever is there. */
export function directions(p: Pick<Prescription, "dosage" | "unit_title" | "route_title" | "interval_title">): string {
  const amount = [p.dosage, p.unit_title].filter((part) => part).join(" ");
  return [amount, p.route_title, p.interval_title].filter((part) => part).join(", ");
}
