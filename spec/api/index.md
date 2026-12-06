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
  `AP6.22`, `AP6.23`, `AP6.28`, `AP6.31`, `AP6.32`, `AP6.34`–`AP6.72`.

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

## Patients

From `PatientRestController::getAll` and `getOne`, `PatientService::getAll`,
`search`, `hydrateSearchResultsFromQueryResource`,
`parseSuffixForPatientRecord`, `SearchQueryConfig`,
`SearchConfigClauseBuilder`, `QueryPagination`, `ProcessingResult::addData`,
`PatientNameHistoryService::formatPreviousName`, and
`RestControllerHelper::createProcessingResultResponse`.

- **AP6.44** `GET /api/patient` (ACL `patients/demo`) answers `200` with
  a page of patients (`AP6.29`, numbers as numbers). A query parameter
  `fname`, `lname`, `street`, `postal_code`, `city`, or `state` keeps
  patients whose column contains its value, without regard to case or
  accents (`%` and `_` in the value are wildcards); `ss`, `phone_home`,
  `phone_biz`, `phone_cell`, `sex`, `country_code`, `email`, or `DOB`
  keeps those whose column, as text, equals it exactly (`AP6.31`). Other
  parameters are not searched. Patients without a uuid are never found.
  The page: `_maxresults`, else `_limit`, read as PHP's `intval`, at most
  `200`, `0` (or absent) for all; `_offset` likewise, `0` when absent. A
  negative offset is `500` "Offset Id must be greater than or equal to
  0", else a negative limit `500` "Limit must be greater than or equal
  to 0", code `0` (`AP6.5`). `_sort`, unless empty or `0`, is fields
  separated by `,`, each descending when it begins with `-`; only `id`,
  `pid`, `pubpid`, `title`, `fname`, `lname`, `mname`, `DOB`, `sex`,
  `street`, `city`, `state`, `postal_code`, `country_code`, `phone_home`,
  `phone_cell`, `phone_biz`, `email`, `status`, `date`, `regdate`, and
  `last_updated` count, in order, text without regard to case, nulls
  first when ascending and last when descending; then by uuid. `links`
  has `first`, `<site_addr_oath>/apis/<site><path>?<q>&_offset=0&_count=<limit>`
  with `<q>` as `AP6.30`; `previous`, offset `max(0, offset − limit)`,
  when the offset is more than `0`; and `next`, offset `offset + limit`,
  when more patients follow the page. When no patient is found, or the
  page is past the last, `data` is `[]` and `links` only `first` with
  `_count=0`. **Differs from OpenEMR:** `postal_contact`, which OpenEMR
  also searches, names no `patient_data` column, so MySQL refuses the
  query and PHP answers `500` with the SQL text; here it is not
  searched.
- **AP6.45** A patient is every `patient_data` column, in table order
  (`DOB`, `referrerID`, `providerID`, `ref_providerID` so named, dates
  `YYYY-MM-DD`, timestamps `YYYY-MM-DD HH:MM:SS`, uuid as text), with:
  `suffix`, when empty (PHP's `empty`), the first of `Jr.`, ` Jr`,
  `Sr.`, ` Sr`, `II`, `III`, `IV` that `lname` contains without regard to
  case, else `null`; then `provider_uuid`, the uuid of the user
  `providerID` names when that user's `npi` is neither null nor empty,
  else `null`; `previous_names`; and `addresses`. OpenEMR joins each
  patient's `patient_history` rows (by `id`, any `history_type_key`; one
  empty row when none) with its active addresses (`contact` rows for
  `patient_data` and the patient's `pid`, their `contact_address` rows
  with `status` `A`, by `id`, and their `addresses` row; one empty row
  when none), and walks the joined rows in that order. `previous_names`
  takes a row's history when its `history_type_key` is `name_history`
  and its uuid is null or not yet taken: `previous_name_first`,
  `previous_name_prefix`, `previous_name_middle`, `previous_name_last`,
  `previous_name_suffix`, `previous_name_enddate`, and `formatted_name`:
  the prefix and a space when not empty (PHP's `empty`), the first name,
  the middle name between spaces when not empty else a space, the last
  name, a space and the suffix when not empty, and a space and the end
  date (`date_display_format` `1` `mm/dd/yyyy`, `2` `dd/mm/yyyy`, else
  `yyyy-mm-dd`) when it is not empty or `0000-00-00`, with `&`, `<`, `>`
  escaped as HTML. `addresses` begins with the patient's own: `id`,
  `contact_id`, `contact_address_id` `null`, `period_start` the patient's
  `date`, `period_end` `null`, `type` `both`, `use` `home`, `priority`
  `0`, `line1` `street`, `line2` `street_line_2`, `city`, `district`
  `county`, `state`, `postal_code`, `country_code` (each `""` when null);
  then, for every joined row with an address, so repeated once per
  history row: the address's `id`, its contact's `id`, its
  `contact_address` `id`, `period_start` (today at `00:00:00` when null),
  `period_end`, `type` (`both` when null), `use` (`home` when null),
  `priority` `0`, `line1`, `line2`, `city`, `district`, `state`,
  `postal_code` (its `zip`), `country_code` (its `country`), each `""`
  when null.
- **AP6.46** `GET /api/patient/:puuid` (ACL `patients/demo`) answers
  `200` with the patient (`AP6.45`) whose uuid is `puuid` (any case) as a
  single record, `links` `[]`. None, or a `puuid` that is not a uuid, is
  `400` with `validationErrors` `{"uuid": {"invalid or nonexisting value":
  " value <puuid>"}}` (with the leading space) and `data` `[]`.

## Patient writes

From `PatientRestController::post` and `put`, `PatientService::insert`,
`databaseInsert`, `update`, `databaseUpdate`, `getFreshPid`, and
`backfillPortalLoginUsername`, `PatientValidator`, `PatientActiveStatus`,
`ValidationUtils::isValidEmail`, `BaseService::buildInsertColumns` and
`buildUpdateColumns`, and the Particle validator (`Datetime`, `IsString`,
`Callback`'s `InvalidValueException`).

- **AP6.47** A patient write's body is read as `AP6.38` (every field kept)
  and checked in this order, each check of a field run even after one
  fails, except that a failed string check ends its field's checks:
  `fname` ("First Name", required, 1–255 bytes); `lname` ("Last Name",
  required, 2–255); `sex` ("Gender", required, 4–30); `DOB` ("Date of
  Birth", required, "Date of Birth must be a valid date"
  (`DateTime::INVALID_VALUE`) unless `YYYY-MM-DD` naming a real date);
  `email` ("Email", optional: "Email must be a string"
  (`IsString::NOT_A_STRING`) unless a JSON string, then "Email is not a
  valid email" with reason `email` unless an email address whose local
  part may hold characters beyond ASCII); `email_direct` ("Trusted
  Email", likewise, reason `email_direct`). Messages and the `400` are as
  `AP6.38`. The patient's active status is then settled when the fields
  name `active`, `inactive_reason`, `inactive_date`, or `deceased_date`:
  the death date is the field's, else the stored one, when it begins with
  a real `YYYY-MM-DD`; the patient was active when new or stored active;
  is active as the field `active` reads (`true`, a non-zero integer, or
  text other than `""`, `0`, `false`, `no`, `off` after trimming and
  without regard to case), else as it was, and never with a death date;
  `active` is stored `1` or `0`. Active: `inactive_reason` `""` and
  `inactive_date` null. Inactive: the reason is the field's, else `""` for
  a patient going inactive, else the stored one, trimmed, and `deceased`
  when empty with a death date; the date is the field's, else none for a
  patient going inactive, else the stored one, as a real `YYYY-MM-DD`,
  else the death date, else today.
- **AP6.48** `POST /api/patient` (ACL `patients/demo`, `write` or
  `addonly`) checks the body (`AP6.47`), then inserts a patient: `pid`
  one more than the largest (`1` when none), a new uuid recorded in
  `uuid_registry`, `date` and `regdate` now, `created_by` and
  `updated_by` the token's user, `pubpid` the `pid` when the field is
  empty (PHP's `empty`); every other field that names a `patient_data`
  column under OpenEMR's spelling (`DOB`, not `dob`), except `id` and
  `uuid`, stored as `AP6.39`, and null when empty in a column whose name
  holds `date`. It answers `201` with `data` `{"pid": <pid>, "uuid":
  <uuid>}`. Interim: OpenEMR also maps the new patient's FHIR
  observation uuids (`UuidMappingEventsSubscriber`); that waits for the
  FHIR API.
- **AP6.49** `PUT /api/patient/:puuid` (ACL `patients/demo`, `write`)
  checks the body as `AP6.47` with no field required, then `uuid` (the
  path's value): "UUID <puuid> does not exist", with the reason `<puuid>`,
  unless a patient has it. Then it sets, on that patient, `date` now,
  `updated_by` the token's user, and each field naming a column, except
  `id`, `uuid`, and `pid`: `null` and `false` skipped unless the column's
  name holds `date` (then null), `"YYYY-MM-DD"`, `"MM/DD/YYYY"`, and
  `true` as empty, empty in a `date` column as null, stored as `AP6.39`.
  When the field `allow_patient_portal` is `YES`, an empty
  `patient_access_onsite.portal_login_username` of the patient becomes its
  `portal_username`. It answers `200` as `AP6.46`.

## Encounters

From `EncounterRestController::getAll` and `getOne`, `EncounterService::search`
and `getEncounter`, `EncounterValidator::validateId`,
`TokenSearchValue::setCode` and `RestControllerHelper::handleProcessingResult`.

- **AP6.50** An encounter is, from `form_encounter`: `eid` (its
  `encounter`), `euuid` (its uuid), `date`, `reason`, `onset_date`,
  `sensitivity`, `billing_note`, `pc_catid`, `last_level_billed`,
  `last_level_closed`, `last_stmt_date`, `stmt_count`, `supervisor_id`,
  `invoice_refno`, `referral_source`, `billing_facility`, `external_id`,
  `last_update`, `pos_code`, `class_code`; `class_title` (the `notes` of
  any list's option whose id is the class code), `pc_catname` (its
  calendar category); `pid` and `puuid` (its patient); `facility_id`,
  `facility_uuid`, `facility_name` and `facility_location_uuid` (its
  facility, null when none, and that facility's `Location` uuid mapping);
  the same four `billing_` members for its billing facility;
  `provider_id`, `referring_provider_id`, `ordering_provider_id`,
  `provider_taxonomy`; `provider_uuid`, `provider_username`,
  `referrer_uuid`, `referrer_username` (the user, only with a non-empty
  NPI); `discharge_disposition` and `discharge_disposition_text` (its
  `discharge-disposition` option's title). Times are
  `YYYY-MM-DD HH:MM:SS`, `last_stmt_date` `YYYY-MM-DD`, numbers numbers.
- **AP6.51** `GET /api/patient/:puuid/encounter` (ACL `encounters/auth_a`)
  answers `200` with the patient's encounters (`AP6.50`), largest `eid`
  first; every query parameter is ignored, and `links` is `first` only,
  the query (without `_limit` and `_offset`, with `site` set to the
  site) then `_offset=0&_count=0`. A `puuid` that is not a uuid or names
  no patient is `400` with `validationErrors` `{"uuid": {"invalid or
  nonexisting value": "value <puuid>"}}` (no leading space); a patient
  without encounters is `404` with `data` `[]`, `links` `[]`.
- **AP6.52** `GET /api/patient/:puuid/encounter/:euuid` (ACL
  `encounters/auth_a`) answers `200` with the patient's encounter whose
  uuid is `euuid` (any case) as a single record, `links` `[]`. A `euuid`
  that is not a uuid is first `500` with `{"error": "An error occurred",
  "message": "UUID columns must be a valid UUID string", "code": 0}`; then
  the patient is checked as `AP6.51`; no such encounter of that patient is
  `404` as `AP6.51`.

## Encounter writes

From `EncounterRestController::post` and `put`, `EncounterService::insertEncounter`,
`updateEncounter` and `resolveEncounterTaxonomy`, `EncounterValidator`,
`BaseValidator::validateId` and `validateCode`, `UserTaxonomyService`,
`FormService::addForm`, `FacilityService::getById`, ADOdb's `GenID`, and the
Particle validator (`Callback` passes only on `true`).

- **AP6.53** `POST /api/patient/:puuid/encounter` (ACL `encounters/auth_a`,
  `write` or `addonly`) reads the body as `AP6.38` and checks, in order:
  `pc_catid` required; `class_code` required and an `_ActEncounterCode`
  option (`class code is invalid`); `puuid` (named `Patient UUID`) a
  patient's (`Patient UUID is invalid`) and a uuid (`Uuid::INVALID_UUID`,
  `… (valid format)`). Failures are `400` as `AP6.38`.
- **AP6.54** It then takes the next encounter number (`sequences.id` plus
  one, stored back), a new uuid (with its `uuid_registry` row), `date`
  today (`YYYY-MM-DD`) when empty, and the patient's `pid`; a given
  `provider_taxonomy` becomes the code when it is, upper-cased and trimmed,
  a taxonomy code (`NNNXXXXXXX`, ten characters ending `X`) among the
  provider's additional codes (`users_taxonomy`) and not its primary
  (`users.taxonomy`), else `""`. It inserts the body's `form_encounter`
  columns as `AP6.48`, then a `forms` row: the date, the number,
  `New Patient Encounter`, the new row's id, the `pid`, the user's
  username and group (`groups.name`), `authorized` the given
  `provider_id` (clamped to a `tinyint`), `newpatient`. It answers
  `201` with the encounter (`AP6.50`) and `encounter`, its number.
- **AP6.55** `PUT /api/patient/:puuid/encounter/:euuid` (ACL
  `encounters/auth_a`, `write`) checks, in order: `pc_catid` not empty
  when given; `class_code` an `_ActEncounterCode` option when given and
  not empty; `puuid` as `AP6.53`; `euuid` (`Encounter UUID`) an
  encounter's and a uuid; `user` (`Encounter Author`) required, a
  user's username, a string; `group` (`Encounter Provider Group`)
  required, a string. The `user` and `group` come only from the body. It
  then sets `facility` to the name of the facility `facility_id` when
  there is one; drops `date` without the ACL `encounters/date_a`; answers
  `500` when the encounter's sensitivity is set and the user lacks the
  ACL `sensitivities/<it>`; resolves a given `provider_taxonomy` as
  `AP6.54` (against the given, else the stored, provider), and without
  one clears it when a given `provider_id` differs from the stored one (as
  integers); and updates the columns as `AP6.49` on the encounter's number
  and the patient's `pid`. It answers `200` with the patient's encounter
  `euuid` (`AP6.50`), or `data` `[]` when the encounter is another
  patient's. No column to set changes nothing (OpenEMR fails on its empty
  `SET`).

## SOAP notes

From `EncounterRestController::getSoapNotes`, `getSoapNote`, `postSoapNote`
and `putSoapNote`, `EncounterService::getSoapNotes`, `getSoapNote`,
`insertSoapNote`, `updateSoapNote` and `validateSoapNote`, and
`RestControllerHelper::responseHandler` and `validationHandler`. The path's
`pid`, `eid` and `sid` are compared as the numbers MySQL reads from them
(`9801abc` is `9801`); a value with characters beyond letters, digits,
`-`, `_`, `$` and `:` matches no route (`AP6.24`).

- **AP6.56** `GET /api/patient/:pid/encounter/:eid/soap_note` (ACL
  `encounters/notes`) answers `200` with the bare JSON array of the
  patient's `form_soap` rows (every column, in table order) that a
  `forms` row of encounter `eid` names by `form_id`, whatever its
  `formdir` or `deleted`, one per such form, by form; none is `404` with
  an empty `text/html;charset=utf-8` body. `…/soap_note/:sid` answers the
  first such row with id `sid` as a bare object, or the same `404`.
- **AP6.57** `POST /api/patient/:pid/encounter/:eid/soap_note` (ACL
  `encounters/notes`, `write` or `addonly`) checks `subjective`,
  `objective`, `assessment` and `plan`, each optional and, when not
  empty, 2 to 65535 bytes; failures are `400` with the messages alone as
  the body (`AP6.38`'s form). A non-empty array or an object there is
  `500` with `strlen(): Argument #1 ($string) must be of type string,
  array given` (`stdClass` for an object). It inserts the note (dated
  now, `activity` 1, the `pid`, the four fields, absent ones null) and a
  `forms` row (dated now, the encounter, `SOAP`, `authorized` 1, the
  note's id, the `pid`, `soap`), and answers `201` with
  `{"sid": <note id>, "fid": <form id>}`. Neither the patient nor the
  encounter need exist.
- **AP6.58** `PUT /api/patient/:pid/encounter/:eid/soap_note/:sid` (ACL
  `encounters/notes`, `write`) checks as `AP6.57`; a note `AP6.56` does
  not find is `404` as there; else it sets the four fields (absent ones
  null), the date now and `activity` 1 on the note through its `soap`
  form, and answers `200` with `{"sid": "<sid>"}`, the path's text.

## Vitals

From `EncounterRestController::getVitals` and `getVital`,
`EncounterService::getVitals` and `getVital`, `VitalsService::search`,
`createResultRecordFromDatabaseResult`, `getVitalsForPatientEncounter` and
`getVitalsForForm`, `MeasurementUtils`, and
`SearchFieldStatementResolver::resolveStringSearchField` (`BINARY` matches).

- **AP6.59** `GET /api/patient/:pid/encounter/:eid/vital` (ACL
  `encounters/notes`) answers `200` with the bare JSON array of the vitals
  whose `forms` row is `vitals` and not deleted, whose patient's `pid`
  and encounter number are written exactly `pid` and `eid` (`9801x` and
  `09801` match nothing), by encounter date and then vitals date, newest
  first; none is `404` as `AP6.56`. A vitals record is `pid`, `puuid`,
  `eid`, `euuid`, `user_uuid` and `user_npi` (the user whose username is
  the vitals' `user`), `id`, `form_id`, `uuid`, `date`, `external_id`,
  `note`, the measurements (decimals as text at their column's scale),
  `temp_method`, `BMI_status`, `last_updated`, `date_created` (the form's
  date), then each measurement's unit as `<name>_unit`, then `details`
  when it has any: each `form_vital_details` row by its `vitals_column`
  (the last of a column kept), with `interpretation_codes`,
  `interpretation_title`, `vitals_column`, `interpretation_list_id`,
  `interpretation_option_id`, `reason_code`, `reason_status`,
  `reason_description`, `id`. With the global `units_of_measurement` `2` or
  `4`, weight is converted to kilograms, height and the circumferences to
  centimetres, temperature to Celsius (zero as null, others as
  `number_format(…, 6)`, with thousands commas), and the units are metric.
  `…/vital/:vid` answers the record of the vitals written exactly `vid`
  when its `eid` and `pid` equal the path's as PHP's `==` compares a
  number and a string, as a bare object; else `404` as `AP6.56`.

- **AP6.60** `POST /api/patient/:pid/encounter/:eid/vital` (ACL
  `encounters/notes`, `write` or `addonly`) checks `temp_method`, `note`
  and `BMI_status` (each optional, 1 to 255 bytes when not empty), then
  `bps`, `bpd`, `weight`, `height`, `temperature`, `pulse`, `respiration`,
  `BMI`, `waist_circ`, `head_circ` and `oxygen_saturation` (each optional,
  numeric when not empty; a boolean is not), answering failures as
  `AP6.57`. A non-empty `uuid` that is not 8-4-4-4-12 hex (after taking
  out `urn:`, `uuid:` and braces) is `500` with `Invalid UUID string:
  <it>`. It inserts vitals with a new uuid (and its `uuid_registry` row):
  each body field whose name matches a column in any case and whose value
  is numeric or not empty (the later of two such names wins) sets it as
  `FormVitals`'s setter does: the measurements above only when numeric;
  `oxygen_flow_rate`, `inhaled_oxygen_concentration` and the `ped_` columns
  `0` when not numeric; `note`, `user` and `groupname` when not empty;
  `temp_method` and `BMI_status` as given; `activity` when a non-zero
  number (else `1`); `date` without `-`, `:` and spaces, padded with `0` to
  `YYYYMMDDHHMMSS` (null when that is no date and time, where MySQL stores
  its zero date; now when not given); `pid` the path's when numeric. Every
  other column is null. It then adds a `forms` row (now, the encounter,
  `Vitals`, the vitals id, the `pid`, the user and group, `authorized`
  1, `vitals`) and answers `201` with `{"vid": <id>, "fid": <form id>}`.
  Non-empty `details` are then `500` (`Insert failed. SQL error Column
  'vitals_column' cannot be null …`), the vitals and form kept. Neither
  the patient nor the encounter need exist.
- **AP6.61** `PUT /api/patient/:pid/encounter/:eid/vital/:vid` (ACL
  `encounters/notes`, `write`) checks as `AP6.60`; vitals `AP6.59`'s
  `…/vital/:vid` does not answer are `404` as `AP6.56`; else it sets every
  column `AP6.60` sets, from the body alone (absent ones null, `user` and
  `groupname` too), with the date now, `activity` 1 and the path's `pid`,
  keeping the uuid, and answers `200` with `{"vid": "<vid>"}`; non-empty
  `details` then end as in `AP6.60`.

- **AP6.62** `GET /api/medical_problem` (ACL `encounters/notes`) and
  `GET /api/patient/:puuid/medical_problem[/:muuid]` (ACL
  `encounters/notes`; with `:muuid` `patients/med`) answer, as
  `ConditionService::getAll` and `search` give them
  (`src/Services/ConditionService.php`), the medical problems: `lists`
  rows of type `medical_problem` whose `pid` is a patient's (missing
  `lists`, `patient_data` and `form_encounter` uuids made first), one row
  for each encounter linked to it through `issue_encounter` (else one),
  by id and then by link. Each is every `lists` column in table order
  (dates as `AP6.29`), then `patient_id` (the `pid`), `encounter_uuid`,
  `puuid`, `patient_uuid`, `condition_uuid`, `last_updated_time` (the
  `modifydate`), `verification_title` (the `condition-verification`
  option's title) and `provider_id`, `provider_npi`, `provider_uuid` and
  `provider_username` (the user whose username is `user`, in any case);
  a `diagnosis` other than null and `""` becomes `AP6.64`'s coding. The
  global list takes no filters: query parameters only go into its links.
  `:puuid` not a patient's uuid, or `:muuid` not any `lists` row's, is
  `400` with `{"uuid": {"invalid or nonexisting value": "value <it>"}}`
  in `validationErrors`. Otherwise the answer is `200` with the rows in
  `data` (perhaps none) and `links` as `AP6.29`'s, `first` only.
- **AP6.63** `GET /api/medical_problem/:muuid` (ACL `encounters/notes`)
  answers `AP6.62`'s first row of the problem `:muuid` as a bare `data`
  object with `links` `[]`, else `404` with `data` and `links` `[]`;
  `:muuid` not a uuid is `500` with `UUID columns must be a valid UUID
  string`.
- **AP6.64** `BaseService::addCoding` (`src/Services/BaseService.php`)
  makes `""`'s and `"0"`'s coding `[]`; else, for each `;`-separated
  `TYPE:CODE…` (or a bare `CODE`, its type null), an entry keyed by the
  code (as a PHP array key: a canonical decimal integer becomes one, and a
  repeated key keeps its first place with the last entry) of `code`,
  `description`, `code_type` and `system`, encoded as a JSON list when
  the keys are `0`, `1`, … and an object otherwise. The `system` is
  `CodeTypesService::getSystemForCodeType`'s FHIR URL for the type, else
  its `CODE_TYPE_OID` entry, else null.
- **AP6.65** A code's `description` is
  `CodeTypesService::lookup_code_description`'s (`custom/code_types.inc.php`
  `lookup_code_descriptions`): for an active `code_types` entry whose
  `ct_key` is the type, the first row of its `ct_external` code set whose
  code matches in any case (and the modifier, when a third part is given
  and not `0`), as `define_external_table` orders and filters it, giving
  its long description, or, when that is empty, its short one. A set whose
  table this schema does not have (the SNOMED sets before an import) gives
  none, where OpenEMR fails.

- **AP6.66** `POST /api/patient/:puuid/medical_problem` (ACL
  `patients/med`, `write` or `addonly`) takes only `title`, `begdate`,
  `enddate` and `diagnosis` from the body (`ConditionRestController::post`)
  and checks, as `ConditionValidator`'s insert context
  (`src/Validators/ConditionValidator.php`) does: `title` (required, 2 to
  255 bytes), `begdate` (required, `YYYY-MM-DD`), `diagnosis` (optional, 2
  to 255 bytes), `enddate` (optional, `YYYY-MM-DD`) and `puuid` (the
  path's, `Patient UUID is invalid` unless a patient's uuid). Failures are
  `400` with the messages in `validationErrors`; an array or object to
  check is `500` with PHP's `strlen()` (or, for a date,
  `date_create_from_format()`) argument error. It inserts a `lists` row
  (now, `activity` 1, `medical_problem`, the patient's `pid`, a new uuid
  and its `uuid_registry` row) with the four fields as
  `buildInsertColumns` stores them (`AP6.48`; an empty date null) and
  answers `201` with `{"id": <id>, "uuid": "<uuid>"}` in `data`.
- **AP6.67** `PUT /api/patient/:puuid/medical_problem/:muuid` (ACL
  `patients/med`, `write`) takes the same four fields. `:puuid` not a
  patient's uuid is `400` with `{"uuid": "Condition not found"}`; then no
  fields is `500` with `count(): Argument #1 ($value) must be of type
  Countable|array, string given`; then it checks as `AP6.66` with every
  field optional (`title` and `begdate` still not empty when given) and
  `uuid` the path's `:muuid` (`Condition UUID is invalid` unless any
  `lists` row's, and `must be a valid UUID (valid format)`). A `:muuid`
  that is not a medical problem of the patient is then `400` as above.
  Else it sets the fields as `buildUpdateColumns` does (`AP6.49`) and
  answers `200` with `AP6.63`'s row in `data`.
- **AP6.68** `DELETE /api/patient/:puuid/medical_problem/:muuid` (ACL
  `patients/med`, `write`): `:muuid` not any `lists` row's uuid or
  `:puuid` not a patient's is `400` with `{"UUID": ["invalid or
  nonexisting value"]}`; else it deletes the patient's medical problem
  `:muuid`, if it is one, and answers `200` with `{"uuid": "<muuid>"}` in
  `data` either way.

- **AP6.69** `GET /api/allergy`, `GET /api/allergy/:auuid` and `GET
  /api/patient/:puuid/allergy[/:auuid]` (ACL `patients/med`) answer as
  `AP6.62` and `AP6.63` do, for the `lists` rows of type `allergy`, as
  `AllergyIntoleranceService::search` gives them
  (`src/Services/AllergyIntoleranceService.php`; missing `lists`,
  `patient_data`, `users` and `facility` uuids made first): each row once
  (the first, by id and then by user and facility id), every `lists`
  column, then `patient_id`, `practitioner` and `practitioner_uuid` (the
  uuid of the user whose username is `user`, in any case), `practitioner_npi`,
  `organization` and `organization_uuid` (the facility named as that
  user's `facility`), `puuid`, `patient_uuid`, `reaction_title` and
  `reaction_codes` (the `reaction` list's option) and `verification_title`
  (the `allergyintolerance-verification` option's). A `diagnosis` other
  than null and `""`, and a `reaction` whose option has codes (both not
  PHP-empty), become `AP6.64`'s coding. OpenEMR leaves `practitioner_uuid`
  and `organization_uuid` as the uuid's 16 bytes, so an answer holding one
  that is not UTF-8 (almost every one) is `500` with `Malformed UTF-8
  characters, possibly incorrectly encoded`; one that is gives those bytes
  as text.
- **AP6.70** `POST /api/patient/:puuid/allergy` (ACL `patients/med`,
  `write` or `addonly`), `PUT /api/patient/:puuid/allergy/:auuid` and
  `DELETE /api/patient/:puuid/allergy/:auuid` (ACL `patients/med`,
  `write`) are `AP6.66`–`AP6.68` for allergies
  (`AllergyIntoleranceRestController`, `AllergyIntoleranceValidator`):
  `comments` is taken too (optional, unchecked), `begdate` is optional,
  the rows are of type `allergy`, the uuid check is named `Allergy UUID`,
  the not-found message is `Allergy not found`, and `PUT` answers
  `AP6.69`'s row (so `500` as there).

- **AP6.71** `GET /api/patient/:pid/medication[/:mid]`,
  `…/surgery[/:sid]` and `…/dental_issue[/:did]` (ACL `patients/med`)
  answer, as `ListService::getAll` and `getOne` read them
  (`src/Services/ListService.php`), the `lists` rows of type
  `medication`, `surgery` or `dental` whose `pid` (and `id`) equal the
  path's as MySQL compares a number with text (`AP6.56`; no patient check):
  every column in table order (dates as `AP6.29`), newest `date` first
  (then the larger id). The list is a bare JSON array, `[]` when none;
  one row is a bare object, else `404` as `AP6.56`.
- **AP6.72** `POST /api/patient/:pid/…` (ACL `patients/med`, `write` or
  `addonly`), `PUT …/:id` and `DELETE …/:id` (ACL `patients/med`,
  `write`), as `ListRestController` gives them: the body with the path's
  `type` and `pid` (and `id`) is checked as `ListService::validate` does:
  `title` (required, 2 to 255 bytes), `type`, `pid` (required, numeric),
  `diagnosis` (optional, 2 to 255 bytes), `begdate` and `enddate`
  (optional, `YYYY-MM-DD HH:MM:SS`); failures are `400` with the messages
  bare, an array or object `500` as `AP6.66`. `POST` inserts a row (now,
  `activity` 1, the path's `pid` and type, a new uuid and its
  `uuid_registry` row, and the four fields; absent ones null) and answers
  `201` with `{"id": <id>}`. `PUT` sets the four fields (absent ones null)
  on the row `id` of that patient and type and answers `200` with
  `{"id": "<id>"}`, or `404` as `AP6.56` when there is none. `DELETE`
  deletes that row, if any, and answers `200` with `true`. An empty
  `begdate` or `enddate` is stored null, where OpenEMR's MySQL stores its
  zero date.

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
| AP6.71, AP6.72 | `api_validate::tests` (date and time); golden cases `api-medication-*`, `api-surgery-*`, `api-dental-*` (lists, none, a loose pid, one, a loose id, another patient's, another type's; posts, invalid, empty, a bad pid, the created row; puts, another patient's, invalid; deletes, another patient's, none) |
| AP6.69, AP6.70 | `api_conditions::tests` (binary uuids); golden cases `api-allergy-*` (lists, one, a reaction's coding, a problem's uuid, bad uuids, a patient's, none, one of a patient's, another patient's, unknown; the 500s of a user and of a blank user; posts, minimal, invalid, missing, an unknown patient, the created rows; puts, nothing, blank, a problem, another patient's, an unknown patient or uuid, a bad uuid; deletes) |
| AP6.66–AP6.68 | golden cases `api-problem-post*`, `api-problem-put*`, `api-problem-delete*`, `api-problem-after-*` (all fields, minimal, invalid, missing, types, an array, an object, empty, an unknown or bad patient, not JSON, the created rows; an update, nothing, unlisted fields, invalid, blank, another patient's, an unknown or bad patient, an allergy, an unknown or bad uuid; deletes of an allergy, another patient's, unknown, a bad patient, a problem, and what is left) |
| AP6.62–AP6.65 | `api_conditions::tests` (array keys); `codes::tests` (systems); golden cases `api-problem-*` (the global list with and without query parameters, one, an allergy's uuid, a bad uuid, a patient's, none, an unknown or bad patient, one of a patient's, another patient's, an unknown or bad problem) |
| AP6.60, AP6.61 | `api_vitals::tests` (dates, uuids, saved values); golden cases `api-vital-post*`, `api-vital-put*`, `api-vital-after-p*` (all fields, empty, invalid, not JSON, unknown patient, details, a bad uuid, a boolean, odd values, the created rows, an update, another encounter, deleted, invalid, the updated row) |
| AP6.59 | `openemr-db` `vitals::tests` (number formats, records, units, details); `api_vitals::tests`; golden cases `api-vital-*` (a list, another encounter, none, text ids, one with details, zeros, deleted, another encounter, unknown) |
| AP6.56–AP6.58 | `api_soap::tests` (path numbers, the checks); golden cases `api-soap-*` (lists, none, text ids, one, nulls, another encounter, unknown, creates, invalid, an array, not JSON, the created rows, an update, another encounter, invalid, dotted ids, the updated row) |
| AP6.53–AP6.55 | `api_encounters::tests` (integers, empty, taxonomy codes); golden cases `api-encounter-post*`, `api-encounter-put*`, `api-encounter-after-p*` (valid, minimal, missing, a bad or empty class, unknown and not-uuid patients, not JSON, the created rows, no user, an update, a facility, bad fields, unknown encounter, another patient's, nothing to set, the updated row) |
| AP6.50–AP6.52 | golden cases `api-encounter-*` with `golden/fixtures.sql` (a list, query parameters, unknown codes and missing facilities, none, not a uuid, unknown patient, one, upper case, another patient's, unknown, a bad patient); `newer` drops `provider_taxonomy`, which the recorded image predates |
| AP6.47–AP6.49 | `api_validate::tests::dates_are_real_and_written_in_full`; `api_patients::tests::values_are_stored_as_openemr_builds_its_columns`; `openemr-db` `patients::tests::the_active_status_is_settled_as_openemr_settles_it`; golden cases `api-patient-post*`, `api-patient-put*`, `api-patient-after-post` (valid, missing, invalid, types, not JSON, inactive, the created rows, an update with a death date, no fields, invalid, not a uuid, unknown uuid, reactivating the dead) |
| AP6.44–AP6.46 | `api_patients::tests` (pages, sorts, links); `openemr-db` `patients::tests` (suffixes, formatted names, the join's repetitions); golden cases `api-patient-*` with `golden/fixtures.sql` (the list, contains and exact searches, case, wildcards, unknown parameters, limits, offsets, `_maxresults`, sorts, negative pages, one with name history and addresses, suffixes, not a uuid, unknown uuid) |
| AP6.41–AP6.43 | `api_validate::tests::mysql_reads_the_number_text_begins_with`; golden cases `api-practitioner-post*`, `api-practitioner-put*`, `api-practitioner-after-put` (valid, missing, invalid, an unknown facility, a facility id as text with a space, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.38–AP6.40 | `api_validate::tests` (PHP's `is_numeric`, email and URL filters, Particle's messages, bodies that are not objects); golden cases `api-facility-post*`, `api-facility-put*`, `api-facility-after-put` (valid, missing, invalid, empty, not JSON, typed values and unknown fields, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.36, AP6.37 | `api_records::tests` (`site_is_set_in_place_or_last`, `an_unbound_query_answers_text`); golden cases `api-user-*` (a field, `id`, `username`, `title`, `notes`, case, unknown parameters, one in either case, not a uuid, unknown uuid) |
| AP6.34, AP6.35 | golden cases `api-practitioner-*` with `golden/fixtures.sql` (the list, a field, a username or'd with the address book, `npi` empty and given, `title`, one, one without an `npi`, not a uuid, unknown uuid) |
| AP6.29–AP6.33 | `openemr-server` `api_records::tests` (`query_parameters_are_read_as_php_reads_them`, `links_drop_limit_and_offset_and_keep_count`, `an_unbound_query_answers_text`); golden cases `api-facility-*` (list, exact and case-sensitive search, empty value, numbers as text unbound, paging ignored, one by uuid in either case, not a uuid, unknown uuid) |
| AP6.28 | `tests/oauth.rs` `golden_oauth_matches_openemr`, golden cases `api-list-*` (case and accents, query ignored, equal `seq`, `null` notes, unknown list, a name outside `AP6.24`'s characters) |
| AP6.24–AP6.27 | `openemr-server` `api::tests` (`routes_resolve_in_table_order`, `the_scope_a_route_needs`, `patient_only_resources_are_patient_requests`) and `tests/oauth.rs` `api_scopes_and_acl` |
| AP6.9, AP6.21 | `openemr-server` `api::tests::the_route_table_is_the_specs`, `route_patterns_match_one_segment_per_parameter` |
| AP6.9 | `openemr-schema` `tests/api_routes.rs` `the_route_table_lists_openemrs_routes`: the table's rows, methods, paths, and ACLs equal those read from OpenEMR 8.6.0's route file, when that file is present |
