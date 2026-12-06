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
  `AP6.9`. A path parameter written `:name` matches one path segment
  (`AP6.24` says which characters). Methods and paths are matched
  exactly; a path the table does not list is `404`.
- **AP6.2** Every route needs a bearer access token (`AP6.10`–`AP6.21`)
  carrying the `api:oemr` scope. `GET /api/version` and `GET
  /api/product` need nothing more; every other route also needs the
  resource scope OpenEMR's dispatcher derives from it (`AP6.25`,
  `AP6.26`). Amended 2026-12-06: the authorization server exists
  (`AC4`), and the resource scope is specified.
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

## Bearer tokens

From `SiteSetupListener`, `AuthorizationListener`,
`BearerTokenAuthorizationStrategy`, `UuidUserAccount`,
`HttpRestRouteHandler`, and league/oauth2-server 8's
`BearerTokenValidator`, for paths under `/apis/<site>/api/`; the FHIR and
portal APIs are specified with them. Every refusal is an `AP6.5` body.
"Denied" is the message "The resource owner or authorization server denied
the request.". The checks run in the order written.

- **AP6.10** A `<site>` that is empty, holds a character other than
  `A-Z`, `a-z`, `0-9`, `-` and `.`, or is not a site this server
  serves is `400` "OpenEMR Error: api site error, so forced exit.  Please
  ensure that the site is set up correctly in the OpenEMR configuration."
  (two spaces after the first full stop), code `0`, before the token is
  read.
- **AP6.11** When the global `rest_api` is off, every path is `404`
  "Route not found", code `0`. **Differs from OpenEMR**, whose dispatcher
  never reads `rest_api` (only its authorization server does, `AC4.75`),
  so a token issued while the API was on keeps working after it is turned
  off.
- **AP6.12** The token is the `Authorization` header with a leading
  `Bearer` and one whitespace character removed (after any leading
  whitespace), then trimmed. It MUST be a JWT whose header `alg` is
  `RS256`, signed by this server's key (`AC4.146`); whose `iat` and
  `nbf`, where present, are no later than now plus 60 seconds; and whose
  `exp`, where present, is later than now minus 60 seconds. A missing
  header, or a token that is not such a JWT, is `401` denied, code `0`.
- **AP6.13** The token's id is its `jti`, its user its `sub`, its
  client its `aud` (a one-element list read as that element), and its
  scopes its `scopes`. An empty `sub` or `jti` is `400` "OpenEMR Error:
  userid or tokenid not available, so forced exit. Please ensure that the
  access token is valid and contains the necessary attributes.", code `0`.
- **AP6.14** Each of these is `401` denied with code `9` (league's
  `access_denied`): the token's `api_token` row is revoked; the client
  is not a non-empty string; the client is not registered, or not enabled.
- **AP6.15** A client acting for an address book entry (its
  `address_book_uuid` set) may call no route here: `403` "This client is
  limited to its own Tasks and referrals.", code `0`.
- **AP6.16** Without a trusted-user record for the client and user
  (`AC4.112`), `400` "Refresh Token revoked or logged out", code `0`.
- **AP6.17** The `api_token` row for the token's id, client, and user
  MUST exist with an `expiry` later than now; otherwise `401` "OpenEMR
  Error: API call failed due to invalid token or expired token.", code
  `0`, with `WWW-Authenticate: Bearer`. Each outcome is audited
  (`AU5.1`), event `api`, user and group empty, the caller's address as
  `<ip>` (OpenEMR trusts no proxy header by default): "API failure: <ip>.
  Token not found for client[<client>] and user <user>." or "… Token
  expired for …", failure; "API success: <ip>. Token successfully used for
  client[<client>] and user <user>.", success.
- **AP6.18** The user is the staff user whose `uuid` is the token's user
  (role `users`, or `system` when its username is `oe-system`), else
  the patient whose `uuid` it is (role `patient`). None is `400` with an
  empty message, code `0`; so is a user that is not a UUID, which cannot
  occur in a token this server signed (OpenEMR would fail it with `500`). A `users`
  user whose `active` is not `1` is `401` denied, code `9`.
- **AP6.19** A path containing `/api/` needs `api:oemr` among the
  token's scopes, and one containing `/portal/` needs `api:port`; and
  only the `users` role may call a path containing `/api/`. Otherwise
  `403` "OpenEMR Error: API call failed due to insufficient permissions
  for the requested resource.", code `0`.
- **AP6.20** A `users` user needs a group: a `groups` row whose `user`
  is exactly their username. Without one, `401` with an empty message,
  code `0`.
- **AP6.21** A method and path that match no route of `AP6.9` are `404`
  "Route not found", code `0`. **Interim:** a route of `AP6.9` not yet
  implemented is `501` "Not implemented", code `0`, after its scope
  (`AP6.26`) and ACL (`AP6.27`) checks pass; implemented so far:
  `AP6.22`, `AP6.23`, `AP6.28`, `AP6.31`, `AP6.32`, `AP6.34`–`AP6.43`.

## Resource scopes and ACL

From `HttpRestRouteHandler`, `HttpRestParsedRoute`,
`AuthorizationListener::onRestApiSecurityCheck`, `HttpRestRequest`
(`buildResourceScopeContexts`), and `RestConfig::authorization_check`.
They run after `AP6.20`, for every route except `GET /api/version`
and `GET /api/product`.

- **AP6.24** A request takes the first route of `AP6.9`, in table order,
  whose method equals the request's and whose path matches: literal
  segments exactly, and each `:name` segment one or more of `A-Z`,
  `a-z`, `0-9`, `-`, `_`, `$` and `:`. A segment with any other
  character matches no route (`AP6.21`).
- **AP6.25** A route's operation, instance, and resource come from its
  path pattern: a last segment holding `$` is the operation, and is set
  aside; then a last segment `:name` is the instance (its value in the
  request), and is set aside; the last segment left, unless it is `api`,
  is the resource. So `/api/patient/:puuid/encounter/:euuid` is resource
  `encounter` with an instance, and
  `/api/patient/:puuid/insurance/$swap-insurance` is resource `insurance`
  with operation `$swap-insurance`.
- **AP6.26** The route needs the scope `user/<resource>.<p>`, `<p>` its
  operation, else by method: `GET` `r` with an instance (one that is
  neither empty nor `0`) and `s` without, `POST` `c`, `PUT` `u`,
  `DELETE` `d`. The token holds it when one of its scopes with the same
  lookup key contains it (`AC4.155`): so `user/patient.read` holds
  `user/patient.s` and `user/patient.r`. A resource the token's scopes
  name only in the `patient` context (no `user` or `system` scope for
  it) makes a patient request, which the standard API refuses. Either
  refusal is `401` "Unauthorized", code `0`.
- **AP6.27** Then each ACL check of the route (`AP6.9`), in order, is
  `AC4`'s check for the token's user: with no return value, any kind of
  access (`AC4.3`); with values, any one of them, decided together. The
  first refused is `403` (`AP6.5`).

## Version and product

- **AP6.22** `GET /api/version` answers `200` with the `version` row
  as an object, in this order: `v_major`, `v_minor`, `v_patch`,
  `v_realpatch` (numbers), `v_tag` (a string), `v_database`, `v_acl`
  (numbers). Without a row, `500` "Missing version entry in database",
  code `0`.
- **AP6.23** `GET /api/product` answers `200` with `{"status": <s>}`,
  from the first `product_registration` row: `UNREGISTERED` when there
  is none or its `opt_out` is null; else `REGISTERED` when its `email`
  is neither empty nor `0` (PHP's `empty`); else `OPT_OUT` when
  `opt_out` is `1`; else `UNKNOWN`.

## Lists

From `ListRestController::getOptions` and
`ListService::getOptionsByListName`.

- **AP6.28** `GET /api/list/:list_name` (ACL `lists/default`) answers
  `200` with the `list_options` rows whose `list_id` equals the name
  without regard to case or accents (`openemr_ci`, `SC2.23`), in `seq`
  order, rows of equal `seq` by `option_id` (as MySQL returns them), as a
  JSON array. Each row is an object of every column, in table order:
  `list_id`, `option_id`, `title` (strings), `seq`, `is_default`
  (numbers), `option_value` (a number; a whole one written as an
  integer), `mapping` (a string), `notes` (a string or `null`), `codes`
  (a string), `toggle_setting_1`, `toggle_setting_2`, `activity`
  (numbers), `subtype` (a string), `edit_options` (a number),
  `timestamp`, `last_updated` (`YYYY-MM-DD HH:MM:SS`, the session's
  zone). Query parameters are ignored. No row is `404` with an empty body
  (`RestControllerHelper::responseHandler`). **Differs from OpenEMR:**
  that empty body is labelled `application/json`, not `text/html`
  (`W0.42`).

## Service answers

From `RestControllerHelper::createProcessingResultResponse`,
`ProcessingResult`, `QueryPagination`, `BaseService::search`, and
`UuidRegistry`.

- **AP6.29** A route answered by a service is `application/json`: an
  object of `validationErrors` (`[]`, or an object of field to messages),
  `internalErrors` (`[]`), `data`, and `links`, in that order. A
  collection's `data` is an array of rows and its `links` `AP6.30`'s; a
  single record's `data` is the row (`[]` when none) and its `links` `[]`.
  A row is an object of every column of the table, in table order:
  numbers, strings, and `null` as stored, timestamps as `YYYY-MM-DD
  HH:MM:SS`, uuids as text. When the query bound no value (a collection
  with no search field), every number is a string instead, as MySQL's text
  protocol answers an unprepared query.
- **AP6.30** A collection's `links` is `{"first": <u>}`, `<u>` being
  `site_addr_oath`, the request path from `/apis`, `?`, the request's
  query parameters except `_limit` and `_offset` (read as PHP reads them:
  a repeated name keeps its first place and its last value), each
  `name=value` encoded as PHP's `urlencode` and joined by `&`, then
  `&_offset=0&_count=0`. Paging is not applied: every row is answered.
- **AP6.33** Before reading a table that has uuids, its rows without one
  (null or all zeros) each get a new COMB uuid (`AC4.52`), recorded in
  `uuid_registry` with `table_id` `id`
  (`UuidRegistry::createMissingUuidsForTables`).

## Facilities

From `FacilityRestController` and `FacilityService`.

- **AP6.31** `GET /api/facility` (ACL `admin/users`) answers `200` with
  the `facility` rows (`AP6.29`), by `id`. A query parameter named
  `name`, `phone`, `fax`, `street`, `city`, `state`, `postal_code`,
  `country_code`, `federal_ein`, `website`, `email`,
  `domain_identifier`, `facility_npi`, `facility_taxonomy`,
  `facility_code`, `billing_location`, or `accepts_assignment` keeps
  only rows whose column, as text, equals its value exactly (case
  matters; an empty value matches only an empty column); every one given
  must hold. Other parameters are ignored.
- **AP6.32** `GET /api/facility/:fuuid` (ACL `admin/users`) answers
  `200` with the facility whose uuid is `fuuid` (any case). A `fuuid`
  that is not a uuid, or names no facility, is `400` with
  `validationErrors` `{"uuid": {"invalid or nonexisting value": "value
  <fuuid>"}}` and `data` `[]`.

## Practitioners

From `PractitionerRestController`, `PractitionerService`, and
`SearchFieldStatementResolver`.

- **AP6.34** `GET /api/practitioner` (ACL `admin/users`) answers `200`
  with the practitioners (`AP6.29`; always bound, so numbers stay
  numbers), by `id`: the `users` rows (`AP6.33`) with an `npi` that is
  neither null nor only spaces, and either a `username` that is neither
  null nor only spaces or an `abook_type` of `ord_lab`, `spe`, or
  `external_provider` (without regard to case). Each row is every
  `users` column, then `abook_title` (the `title` of the `list_options`
  row whose `option_id` is the `abook_type`, in any list), and
  `physician_title` and `physician_code` (the `title` and `codes` of the
  one whose `option_id` is the `physician_type`); `null` when there is
  none. A query parameter named `title`, `fname`, `lname`, `mname`,
  `federaltaxid`, `federaldrugid`, `upin`, `facility_id`, `facility`,
  `npi`, `email`, `specialty`, `billname`, `url`, `assistant`,
  `organization`, `valedictory`, `street`, `streetb`, `city`, `state`,
  `zip`, `phone`, `fax`, `phonew1`, `phonecell`, `notes`,
  `state_license_number`, or `username` keeps only rows whose column, as
  text, equals its value exactly (`AP6.31`); `npi` given, even empty,
  replaces the `npi` test, and `username` given replaces the username
  test (still or'd with the address book types). Other parameters are
  ignored. **Differs from OpenEMR:** `title` and `notes` are also
  `list_options` columns in OpenEMR's join, so MySQL refuses them as
  ambiguous and PHP answers `500` with the SQL text; here they search
  the user's column.
- **AP6.35** `GET /api/practitioner/:pruuid` (ACL `admin/users`)
  answers `200` with the practitioner whose uuid is `pruuid`, as a
  single record (`AP6.29`). A `pruuid` that is not a uuid, or names no
  `users` row, is `400` with `validationErrors` `{"uuid": {"invalid or
  nonexisting value": " value <pruuid>"}}` (the leading space is
  OpenEMR's); a user that is not a practitioner is `404` with `data` `[]`.

## Users

From `UserRestController`, `UserService`, and
`RestControllerHelper::handleProcessingResult`.

- **AP6.36** `GET /api/user` (ACL `admin/users`) answers `200` with the
  users (`AP6.29`), by `id`, each with `id`, `uuid`, `title`, `fname`,
  `lname`, `mname`, `federaltaxid`, `federaldrugid`, `upin`,
  `facility_id`, `facility`, `npi`, `email`, `active`, `specialty`,
  `billname`, `url`, `assistant`, `organization`, `valedictory`,
  `street`, `streetb`, `city`, `state`, `zip`, `phone`, `fax`,
  `phonew1`, `phonecell`, `notes`, `state_license_number`, `abook_title`
  (the title of the `abook_type` list's option named by the user's
  `abook_type`, without regard to case; `null` when none), and
  `last_updated`; never `username`. Missing uuids are not made: a user
  without one has `uuid` `null`. A query parameter named `id`, `title`,
  `fname`, `lname`, `mname`, `federaltaxid`, `federaldrugid`, `upin`,
  `facility_id`, `facility`, `npi`, `email`, `specialty`, `billname`,
  `url`, `assistant`, `organization`, `valedictory`, `street`,
  `streetb`, `city`, `state`, `zip`, `phone`, `fax`, `phonew1`,
  `phonecell`, `notes`, `state_license_number`, or `username` keeps only
  rows whose column, as text, equals its value exactly (`AP6.31`). The
  links (`AP6.30`) also carry `site=<site>`: in place of a `site`
  parameter given, else last, as OpenEMR sets `$_GET['site']`.
  **Differs from OpenEMR:** `title` is also the address book's column in
  OpenEMR's join, so MySQL refuses it as ambiguous and PHP answers `500`
  with the SQL text; here it searches the user's title.
- **AP6.37** `GET /api/user/:uuid` (ACL `admin/users`) answers `200`
  with the `users` row whose uuid is `uuid` (any case) as a single record
  (`AP6.29`): every column, `username` included. None is `404` with
  `data` `[]`. A `uuid` that is not one is `500` "Invalid UUID string:
  <uuid>", code `0` (`AP6.5`), as OpenEMR's uncaught exception answers.

## Facility writes

From `FacilityRestController::post` and `patch`, `FacilityService::insert`
and `update`, `FacilityValidator`, `BaseService::filterData`,
`buildInsertColumns`, and `buildUpdateColumns`, and the Particle
validator (`Chain`, `Rule\Required`, `NotEmpty`, `LengthBetween`,
`Numeric`, `Email`, `Url`, `Uuid`, `Callback`).

- **AP6.38** A write's body is read as OpenEMR reads it: a JSON object's
  fields, and no fields for anything else; fields outside `AP6.31`'s
  list are dropped. The fields are then checked in this order, each
  check of a field run even after one fails: `name` (required, 2–255
  bytes); `facility_npi` (required, numeric, 10–15); `domain_identifier`
  (numeric, 2–60); `phone` (3–30); `city` (2–255); `state` (2–50);
  `street` (2–255); `postal_code` (2–11); `email` (an email address);
  `fax` (3–30); `country_code` (2–30); `federal_ein` (2–15); `website`
  (a URL); `color` (4–7); `service_location`, `billing_location`,
  `accepts_assignment`, `pos_code` (numeric); `attn` (2–65);
  `tax_id_type` (2–31); `primary_business_entity` (numeric);
  `facility_code` (2–31); `facility_taxonomy` (2–15); `iban` (2–34). A
  required field absent fails "\<key\> must be provided, but does not
  exist" (`Required::NON_EXISTENT_KEY`); a required field empty (`""`,
  `null`, `[]`) fails "\<name\> must not be empty"
  (`NotEmpty::EMPTY_VALUE`); an optional field absent or empty passes;
  otherwise its value, as PHP's text, fails "\<name\> must be \<min\>
  characters or longer" or "… \<max\> characters or shorter"
  (`LengthBetween::TOO_SHORT`, `TOO_LONG`), "\<name\> must be numeric"
  (`Numeric::NOT_NUMERIC`, PHP's `is_numeric`), "\<name\> must be a valid
  email address" (`Email::INVALID_VALUE`), or "\<name\> must be a valid
  URL" (`Url::INVALID_URL`). `<name>` is the key with `_` as spaces.
  Any failure answers `400` (`AP6.29`) with `validationErrors`
  `{<key>: {<reason>: <message>}}`, keys in check order, and `data` and
  `links` `[]`. A checked field holding an array or object is `500`
  (`AP6.5`).
- **AP6.39** `POST /api/facility` (ACL `admin/super`) checks the body
  (`AP6.38`), then inserts a facility of its fields, with a new uuid
  recorded in `uuid_registry`, and answers `201` with `data`
  `{"id": <id>, "uuid": <uuid>}`. A value is stored as PHP's text:
  `null`, `false`, `"NULL"`, `"YYYY-MM-DD"`, and `"MM/DD/YYYY"` as
  empty; into a number column empty text is `0` and other text is
  rounded; into a date column empty text is null; into a column of a
  given length the text is cut to it, as MySQL's non-strict mode does.
- **AP6.40** `PUT /api/facility/:fuuid` (ACL `admin/super`) with no
  fields left answers `400` with `validationErrors` `"Invalid Data"`.
  Otherwise it checks the body as `AP6.38` with no field required, then
  `uuid` (named "Facility UUID", the path's value): "Facility UUID is
  invalid" (`Callback::INVALID_VALUE`) unless a facility has it, and
  "Facility UUID must be a valid UUID (valid format)"
  (`Uuid::INVALID_UUID`) unless it is 8-4-4-4-12 hexadecimal. Then it
  sets the fields given, skipping those `null` or `false`, stored as
  `AP6.39`, and answers `200` as `AP6.32` for the facility.
  **Differs from OpenEMR:** with no fields OpenEMR counts the string
  "Invalid Data" as a list, which PHP 8 refuses with a `500` naming
  `count()`; here it is the `400` that code means.

## Practitioner writes

From `PractitionerRestController::post` and `patch`,
`PractitionerService::insert` and `update`, `PractitionerValidator`, and
`BaseValidator::validateId`.

- **AP6.41** A practitioner write's body is read and checked as
  `AP6.38`, with `AP6.34`'s fields, and these checks in this order:
  `fname` (named "First Name", required, 2–255 bytes); `lname` ("Last
  Name", required, 2–255); `npi` ("NPI", required, numeric, 10–15);
  `facility_id` ("Facility Id", numeric, then "Facility Id is invalid"
  (`Callback::INVALID_VALUE`) unless a facility's `id` equals the number
  its text begins with, after leading whitespace, as MySQL compares a
  number with text); `email` ("Email", an email address). A required
  field's absence still names its key: "fname must be provided, but does
  not exist".
- **AP6.42** `POST /api/practitioner` (ACL `admin/users`) checks the
  body (`AP6.41`), then inserts a `users` row of its fields, stored as
  `AP6.39`, with a new uuid recorded in `uuid_registry`, and answers
  `201` with `data` `{"id": <id>, "uuid": <uuid>}`.
- **AP6.43** `PUT /api/practitioner/:pruuid` (ACL `admin/users`) is
  `AP6.40` for `users`, with `AP6.41`'s checks and the uuid named
  "Practitioner UUID" (any user's uuid passes), and answers `200` as
  `AP6.35` for the user. **Differs from OpenEMR** as `AP6.40` with no
  fields.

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

The patient context a SMART launch token carries into a request; the
local (in-EHR, `APICSRFTOKEN`) API; per-route request and response fields, search parameters, and validation;
the resource scopes of `AP6.2`; the API's `api_log` rows (`AU5.6`) and
`api_log_option`.

## Evidence

| Id | Test |
| --- | --- |
| AP6.10, AP6.12 | golden `api` suite (`openemr-server/tests/golden/api`): unknown sites, no token, unparsable and foreign tokens, recorded against OpenEMR 8.6.0 |
| AP6.11–AP6.23 | `openemr-server` `tests/oauth.rs` `staff_call_the_standard_api` and its helpers `api_refusals*`: each check in order, with a password-grant token |
| AP6.41–AP6.43 | `api_validate::tests::mysql_reads_the_number_text_begins_with`; golden cases `api-practitioner-post*`, `api-practitioner-put*`, `api-practitioner-after-put` (valid, missing, invalid, an unknown facility, a facility id as text with a space, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.38–AP6.40 | `api_validate::tests` (PHP's `is_numeric`, email and URL filters, Particle's messages, bodies that are not objects); golden cases `api-facility-post*`, `api-facility-put*`, `api-facility-after-put` (valid, missing, invalid, empty, not JSON, typed values and unknown fields, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.36, AP6.37 | `api_records::tests` (`site_is_set_in_place_or_last`, `an_unbound_query_answers_text`); golden cases `api-user-*` (a field, `id`, `username`, `title`, `notes`, case, unknown parameters, one in either case, not a uuid, unknown uuid) |
| AP6.34, AP6.35 | golden cases `api-practitioner-*` with `golden/fixtures.sql` (the list, a field, a username or'd with the address book, `npi` empty and given, `title`, one, one without an `npi`, not a uuid, unknown uuid) |
| AP6.29–AP6.33 | `openemr-server` `api_records::tests` (`query_parameters_are_read_as_php_reads_them`, `links_drop_limit_and_offset_and_keep_count`, `an_unbound_query_answers_text`); golden cases `api-facility-*` (list, exact and case-sensitive search, empty value, numbers as text unbound, paging ignored, one by uuid in either case, not a uuid, unknown uuid) |
| AP6.28 | `tests/oauth.rs` `golden_oauth_matches_openemr`, golden cases `api-list-*` (case and accents, query ignored, equal `seq`, `null` notes, unknown list, a name outside `AP6.24`'s characters) |
| AP6.24–AP6.27 | `openemr-server` `api::tests` (`routes_resolve_in_table_order`, `the_scope_a_route_needs`, `patient_only_resources_are_patient_requests`) and `tests/oauth.rs` `api_scopes_and_acl` |
| AP6.9, AP6.21 | `openemr-server` `api::tests::the_route_table_is_the_specs`, `route_patterns_match_one_segment_per_parameter` |
| AP6.9 | `openemr-schema` `tests/api_routes.rs` `the_route_table_lists_openemrs_routes`: the table's rows, methods, paths, and ACLs equal those read from OpenEMR 8.6.0's route file, when that file is present |
