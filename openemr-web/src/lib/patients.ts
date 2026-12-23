// The patient finder (UI8.6): `GET /api/patient` (AP6.44).
import { get, type Listed, type Reply } from "./api.ts";

/** A patient as the finder lists one (AP6.45; the columns it shows). */
export type PatientRow = {
  uuid: string;
  pid: number;
  pubpid: string;
  fname: string | null;
  mname: string | null;
  lname: string | null;
  DOB: string | null;
  sex: string | null;
  phone_home: string | null;
  city: string | null;
};

/** What the finder asks: each field narrows the list (AP6.44). */
export type Search = {
  fname: string;
  lname: string;
  DOB: string;
  phone_home: string;
  phone_cell: string;
  email: string;
  city: string;
  postal_code: string;
};

/** A search with nothing asked. */
export const blankSearch = (): Search => ({
  fname: "",
  lname: "",
  DOB: "",
  phone_home: "",
  phone_cell: "",
  email: "",
  city: "",
  postal_code: "",
});

/** Rows to a page. */
export const PAGE = 25;

/** One page of the patients matching `search`, by surname then first name. */
export function findPatients(
  search: Search,
  offset: number,
  fetcher: typeof fetch = fetch,
): Promise<Reply<Listed<PatientRow>>> {
  return get<Listed<PatientRow>>(
    "/patient",
    {
      fname: search.fname.trim(),
      lname: search.lname.trim(),
      DOB: search.DOB,
      phone_home: search.phone_home.trim(),
      phone_cell: search.phone_cell.trim(),
      email: search.email.trim(),
      city: search.city.trim(),
      postal_code: search.postal_code.trim(),
      _sort: "lname,fname",
      // One more than a page, to know whether another follows.
      _limit: PAGE + 1,
      _offset: offset,
    },
    fetcher,
  );
}

/** A patient's name as the finder shows it: "Last, First Middle". */
export function displayName(row: Pick<PatientRow, "fname" | "mname" | "lname">): string {
  const given = [row.fname, row.mname].filter((part) => part).join(" ");
  return [row.lname, given].filter((part) => part).join(", ");
}
