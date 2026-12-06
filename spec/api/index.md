# Standard REST API

Normative. Prefix `AP6` (registered in [`../index.md`](../index.md)).
OpenEMR 8.6.0's standard API, from `apis/routes/_rest_routes_standard.inc.php`,
`RestConfig`, `RestControllerHelper`, `Subscriber/AuthorizationListener`,
and `Subscriber/ExceptionHandlerListener`. The route table (`AP6.9`) was
generated from the route file on 2026-12-06; its count is checked by a test.
What each route reads and writes is specified with that route, when it is
implemented; this document fixes the surface every route shares.

## Surface

- **AP6.1** Each route is served at `/apis/<site>/<path>`, `<site>` the
  site's directory name (`default` for a single site), `<path>` as in
  `AP6.9`. A path parameter written `:name` matches one path segment.
  Methods and paths are matched exactly; a path the table does not list is
  `404`.
- **AP6.2** Every route needs a bearer access token carrying the `api:oemr`
  scope (OAuth 2, `AC4`, not yet specified). `GET /api/version` and `GET
  /api/product` need nothing more; every other route also needs the
  resource scope OpenEMR's dispatcher derives from it, specified with OAuth
  2. **Not yet implementable:** until the authorization server exists, no
  route is served.
- **AP6.3** The session user of a request is the token's user, and each
  route's ACL check (`AP6.9`) is OpenEMR's `aclCheckCore` for that user
  (`AC4`), every listed check in turn. A refusal is `403` (`AP6.5`).
- **AP6.4** A route that answers from a service result (`ProcessingResult`)
  answers JSON with exactly the keys `validationErrors`, `internalErrors`,
  `data`, and `links`, each `[]` when it holds nothing: `400` with the
  validation messages when the input is invalid; else `500` with the
  internal errors when there are any; else the route's success status, with
  `data` the one record (or `[]` when none) for a single-record route, or
  the list and `links` the pagination links for a list route. Pagination is
  `_limit` and `_offset`, which the links' search URL leaves out of the
  other parameters it repeats.
- **AP6.5** An error raised outside the service result is JSON `{"error":
  "An error occurred", "message": <message>, "code": <code>}` with the
  error's status, `500` when it has none. An ACL refusal is `403` with
  message "Organization policy does not have permit access resource" and
  code `0`. **Open:** `W0.18` asks for RFC 9457 problem documents; this
  follows OpenEMR so existing clients keep working (audit `W-06`).
- **AP6.6** On the four routes marked "patient scope", a request made for a
  patient (a patient-context token) uses the token's patient in place of the
  patient in the path. For `GET /api/patient/:puuid/employer` the ACL check
  applies only to a request not made for a patient.
- **AP6.7** `GET /api/patient/:puuid/employer` refuses a `puuid` that is
  not a UUID with `400` and `{"validationErrors": {"uuid": ["Invalid UUID
  format"]}}`.
- **AP6.8** A route answered by `responseHandler` with no result answers
  `404` with an empty body.

## Routes

- **AP6.9** The standard API is these 100 routes, in OpenEMR's order. ACL is
  `section/value`, then `/` and the return value required, or the values
  any one of which suffices, joined by `,`. Controller is the
  OpenEMR method each delegates to, for the route's own requirements to
  cite.

| # | Method | Path | ACL | Controller | Notes |
| --- | --- | --- | --- | --- | --- |
| 1 | `GET` | `/api/facility` | `admin/users` | `Facility::getAll` |  |
| 2 | `GET` | `/api/facility/:fuuid` | `admin/users` | `Facility::getOne` |  |
| 3 | `POST` | `/api/facility` | `admin/super` | `Facility::post` |  |
| 4 | `PUT` | `/api/facility/:fuuid` | `admin/super` | `Facility::patch` |  |
| 5 | `GET` | `/api/patient` | `patients/demo` | `Patient::getAll` |  |
| 6 | `POST` | `/api/patient` | `patients/demo/write,addonly` | `Patient::post` |  |
| 7 | `PUT` | `/api/patient/:puuid` | `patients/demo/write` | `Patient::put` |  |
| 8 | `GET` | `/api/patient/:puuid` | `patients/demo` | `Patient::getOne` |  |
| 9 | `GET` | `/api/patient/:puuid/encounter` | `encounters/auth_a` | `Encounter::getAll` |  |
| 10 | `POST` | `/api/patient/:puuid/encounter` | `encounters/auth_a/write,addonly` | `Encounter::post` |  |
| 11 | `PUT` | `/api/patient/:puuid/encounter/:euuid` | `encounters/auth_a/write` | `Encounter::put` |  |
| 12 | `GET` | `/api/patient/:puuid/encounter/:euuid` | `encounters/auth_a` | `Encounter::getOne` |  |
| 13 | `GET` | `/api/patient/:pid/encounter/:eid/soap_note` | `encounters/notes` | `Encounter::getSoapNotes` |  |
| 14 | `POST` | `/api/patient/:pid/encounter/:eid/vital` | `encounters/notes/write,addonly` | `Encounter::postVital` |  |
| 15 | `PUT` | `/api/patient/:pid/encounter/:eid/vital/:vid` | `encounters/notes/write` | `Encounter::putVital` |  |
| 16 | `GET` | `/api/patient/:pid/encounter/:eid/vital` | `encounters/notes` | `Encounter::getVitals` |  |
| 17 | `GET` | `/api/patient/:pid/encounter/:eid/vital/:vid` | `encounters/notes` | `Encounter::getVital` |  |
| 18 | `GET` | `/api/patient/:pid/encounter/:eid/soap_note/:sid` | `encounters/notes` | `Encounter::getSoapNote` |  |
| 19 | `POST` | `/api/patient/:pid/encounter/:eid/soap_note` | `encounters/notes/write,addonly` | `Encounter::postSoapNote` |  |
| 20 | `PUT` | `/api/patient/:pid/encounter/:eid/soap_note/:sid` | `encounters/notes/write` | `Encounter::putSoapNote` |  |
| 21 | `GET` | `/api/practitioner` | `admin/users` | `Practitioner::getAll` |  |
| 22 | `GET` | `/api/practitioner/:pruuid` | `admin/users` | `Practitioner::getOne` |  |
| 23 | `POST` | `/api/practitioner` | `admin/users/write,addonly` | `Practitioner::post` |  |
| 24 | `PUT` | `/api/practitioner/:pruuid` | `admin/users/write` | `Practitioner::patch` |  |
| 25 | `GET` | `/api/medical_problem` | `encounters/notes` | `Condition::getAll` |  |
| 26 | `GET` | `/api/medical_problem/:muuid` | `encounters/notes` | `Condition::getOne` |  |
| 27 | `GET` | `/api/patient/:puuid/medical_problem` | `encounters/notes` | `Condition::getAll` |  |
| 28 | `GET` | `/api/patient/:puuid/medical_problem/:muuid` | `patients/med` | `Condition::getAll` |  |
| 29 | `POST` | `/api/patient/:puuid/medical_problem` | `patients/med/write,addonly` | `Condition::post` |  |
| 30 | `PUT` | `/api/patient/:puuid/medical_problem/:muuid` | `patients/med/write` | `Condition::put` |  |
| 31 | `DELETE` | `/api/patient/:puuid/medical_problem/:muuid` | `patients/med/write` | `Condition::delete` |  |
| 32 | `GET` | `/api/allergy` | `patients/med` | `AllergyIntolerance::getAll` |  |
| 33 | `GET` | `/api/allergy/:auuid` | `patients/med` | `AllergyIntolerance::getOne` |  |
| 34 | `GET` | `/api/patient/:puuid/allergy` | `patients/med` | `AllergyIntolerance::getAll` |  |
| 35 | `GET` | `/api/patient/:puuid/allergy/:auuid` | `patients/med` | `AllergyIntolerance::getAll` |  |
| 36 | `POST` | `/api/patient/:puuid/allergy` | `patients/med/write,addonly` | `AllergyIntolerance::post` |  |
| 37 | `PUT` | `/api/patient/:puuid/allergy/:auuid` | `patients/med/write` | `AllergyIntolerance::put` |  |
| 38 | `DELETE` | `/api/patient/:puuid/allergy/:auuid` | `patients/med/write` | `AllergyIntolerance::delete` |  |
| 39 | `GET` | `/api/patient/:pid/medication` | `patients/med` | `List::getAll` |  |
| 40 | `POST` | `/api/patient/:pid/medication` | `patients/med/write,addonly` | `List::post` |  |
| 41 | `PUT` | `/api/patient/:pid/medication/:mid` | `patients/med/write` | `List::put` |  |
| 42 | `GET` | `/api/patient/:pid/medication/:mid` | `patients/med` | `List::getOne` |  |
| 43 | `DELETE` | `/api/patient/:pid/medication/:mid` | `patients/med/write` | `List::delete` |  |
| 44 | `GET` | `/api/patient/:pid/surgery` | `patients/med` | `List::getAll` |  |
| 45 | `GET` | `/api/patient/:pid/surgery/:sid` | `patients/med` | `List::getOne` |  |
| 46 | `DELETE` | `/api/patient/:pid/surgery/:sid` | `patients/med/write` | `List::delete` |  |
| 47 | `POST` | `/api/patient/:pid/surgery` | `patients/med/write,addonly` | `List::post` |  |
| 48 | `PUT` | `/api/patient/:pid/surgery/:sid` | `patients/med/write` | `List::put` |  |
| 49 | `GET` | `/api/patient/:pid/dental_issue` | `patients/med` | `List::getAll` |  |
| 50 | `GET` | `/api/patient/:pid/dental_issue/:did` | `patients/med` | `List::getOne` |  |
| 51 | `DELETE` | `/api/patient/:pid/dental_issue/:did` | `patients/med/write` | `List::delete` |  |
| 52 | `POST` | `/api/patient/:pid/dental_issue` | `patients/med/write,addonly` | `List::post` |  |
| 53 | `PUT` | `/api/patient/:pid/dental_issue/:did` | `patients/med/write` | `List::put` |  |
| 54 | `GET` | `/api/patient/:pid/appointment` | `patients/appt` | `Appointment::getAllForPatient` |  |
| 55 | `POST` | `/api/patient/:pid/appointment` | `patients/appt/write,addonly` | `Appointment::post` |  |
| 56 | `GET` | `/api/appointment` | `patients/appt` | `Appointment::getAll` |  |
| 57 | `GET` | `/api/appointment/:eid` | `patients/appt` | `Appointment::getOne` |  |
| 58 | `DELETE` | `/api/patient/:pid/appointment/:eid` | `patients/appt/write` | `Appointment::delete` |  |
| 59 | `GET` | `/api/patient/:pid/appointment/:eid` | `patients/appt` | `Appointment::getOneScopedByPatient` |  |
| 60 | `GET` | `/api/list/:list_name` | `lists/default` | `List::getOptions` |  |
| 61 | `GET` | `/api/user` | `admin/users` | `User::getAll` |  |
| 62 | `GET` | `/api/user/:uuid` | `admin/users` | `User::getOne` |  |
| 63 | `GET` | `/api/version` | none | `Version::getOne` |  |
| 64 | `GET` | `/api/product` | none | `ProductRegistration::getOne` |  |
| 65 | `GET` | `/api/insurance_company` | `acct/bill` | `InsuranceCompany::getAll` |  |
| 66 | `GET` | `/api/insurance_company/:iid` | `acct/bill` | `InsuranceCompany::getOne` |  |
| 67 | `GET` | `/api/insurance_type` | `acct/bill` | `InsuranceCompany::getInsuranceTypes` |  |
| 68 | `POST` | `/api/insurance_company` | `acct/bill/write` | `InsuranceCompany::post` |  |
| 69 | `PUT` | `/api/insurance_company/:iid` | `acct/bill/write` | `InsuranceCompany::put` |  |
| 70 | `POST` | `/api/patient/:pid/document` | `patients/docs/write,addonly` | `Document::postWithPath` |  |
| 71 | `GET` | `/api/patient/:pid/document` | `patients/docs` | `Document::getAllAtPath` |  |
| 72 | `GET` | `/api/patient/:pid/document/:did` | `patients/docs` | `Document::downloadFile` |  |
| 73 | `GET` | `/api/patient/:puuid/employer` | `patients/demo` | `Employer::getAll` | patient scope (`AP6.6`); UUID checked (`AP6.7`) |
| 74 | `GET` | `/api/patient/:puuid/insurance` | `patients/demo` | `Insurance::getAll` | patient scope (`AP6.6`) |
| 75 | `GET` | `/api/patient/:puuid/insurance/$swap-insurance` | `patients/demo/write` | `Insurance::operationSwapInsurance` | patient scope (`AP6.6`) |
| 76 | `GET` | `/api/patient/:puuid/insurance/:uuid` | `patients/demo` | `Insurance::getOne` | patient scope (`AP6.6`) |
| 77 | `GET` | `/api/patient/:puuid/insurance/:insuranceUuid/$reopen-charges` | `patients/demo` and `acct/bill/write` | `InsuranceReopenCharges::getCandidates` |  |
| 78 | `POST` | `/api/patient/:puuid/insurance/:insuranceUuid/$reopen-charges` | `patients/demo` and `acct/bill/write` | `InsuranceReopenCharges::reopen` |  |
| 79 | `PUT` | `/api/patient/:puuid/insurance/:insuranceUuid` | `patients/demo/write` | `Insurance::put` |  |
| 80 | `POST` | `/api/patient/:puuid/insurance` | `patients/demo/write,addonly` | `Insurance::post` |  |
| 81 | `POST` | `/api/patient/:pid/message` | `patients/notes/write,addonly` | `Message::post` |  |
| 82 | `GET` | `/api/patient/:pid/transaction` | `patients/trans` | `Transaction::GetPatientTransactions` |  |
| 83 | `POST` | `/api/patient/:pid/transaction` | `patients/trans/write,addonly` | `Transaction::CreateTransaction` |  |
| 84 | `PUT` | `/api/transaction/:tid` | `patients/trans/write` | `Transaction::UpdateTransaction` |  |
| 85 | `PUT` | `/api/patient/:pid/message/:mid` | `patients/notes/write` | `Message::put` |  |
| 86 | `DELETE` | `/api/patient/:pid/message/:mid` | `patients/notes/write` | `Message::delete` |  |
| 87 | `GET` | `/api/immunization` | `patients/med` | `Immunization::getAll` |  |
| 88 | `GET` | `/api/immunization/:uuid` | `patients/med` | `Immunization::getOne` |  |
| 89 | `GET` | `/api/procedure` | `patients/med` | `Procedure::getAll` |  |
| 90 | `GET` | `/api/procedure/:uuid` | `patients/med` | `Procedure::getOne` |  |
| 91 | `GET` | `/api/drug` | `patients/med` | `Drug::getAll` |  |
| 92 | `GET` | `/api/drug/:uuid` | `patients/med` | `Drug::getOne` |  |
| 93 | `GET` | `/api/prescription` | `patients/rx` | `Prescription::getAll` |  |
| 94 | `GET` | `/api/prescription/:uuid` | `patients/rx` | `Prescription::getOne` |  |
| 95 | `POST` | `/api/prescription` | `patients/rx/write,addonly` | `Prescription::post` |  |
| 96 | `DELETE` | `/api/prescription/:uuid` | `patients/rx/write` | `Prescription::delete` |  |
| 97 | `GET` | `/api/background_service` | `admin/super` | `BackgroundService::listAll` |  |
| 98 | `GET` | `/api/background_service/:name` | `admin/super` | `BackgroundService::getOne` |  |
| 99 | `POST` | `/api/background_service/:name/$run` | `admin/super` | `BackgroundService::runService` |  |
| 100 | `POST` | `/api/background_service/$run` | none (any signed-in caller) | `BackgroundService::runAllDue` |  |

## Not yet specified

Per-route request and response fields, search parameters, and validation;
the resource scopes of `AP6.2`; the API's `api_log` rows (`AU5.6`) and
`api_log_option`.

## Evidence

| Id | Test |
| --- | --- |
| AP6.9 | `openemr-schema` `tests/api_routes.rs` `the_route_table_lists_openemrs_routes`: the table's rows, methods, paths, and ACLs equal those read from OpenEMR 8.6.0's route file, when that file is present |
