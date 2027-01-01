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
  `AP6.26`). A signed-in session may stand in for the token (`AP6.124`). Amended 2026-12-06: the authorization server exists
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
- **AP6.6** On the four routes marked "patient scope", OpenEMR's route file
  puts the token's patient in place of the one in the path for a request made
  for a patient, and `GET /api/patient/:puuid/employer` then checks no ACL.
  No such request arrives: the server offers no `patient/` scope for these
  resources, and a patient request is refused before its route (`AP6.26`). So
  the path's patient and the ACL check always hold.
- **AP6.7** `GET /api/patient/:puuid/employer` refuses a `puuid` that is
  not a UUID with `400` and `{"validationErrors": {"uuid": ["Invalid UUID
  format"]}}`.
- **AP6.8** A route answered by `responseHandler` with no result answers
  `404` with an empty body.

- **AP6.132** A request that changes data (any method but `GET`), here and
  in the FHIR API, is one database transaction, kept only when its answer is
  a success (a status below 400). A refusal or a failure at any step leaves
  the database as it was, and the audit event (`AU5.19`) is written apart
  from it, whatever the answer. Two answers are errors though all that was
  asked is stored, and there it stays: an allergy's update whose record
  cannot be written as JSON (`AP6.70`), and the `404`s of `AP6.91`.
  **Differs from OpenEMR**, where each statement stands alone, so a failure
  part way leaves what came before it.
  A service run (`AP6.120`, `AP6.122`) commits its own work.
- **AP6.133** The cause of a "Server Error" goes to the service log once,
  with no value from the request or the database (`W0.30`): for a database
  error its code, table and constraint, not its text. A panic is a "Server
  Error" too, undoes the transaction, and is audited.
- **AP6.134** A missing uuid (`AP6.33`) is given once. When two requests
  find the same row without one, the first to lock the row gives it and the
  other leaves it, so an id that has been answered stays valid, and
  `uuid_registry` holds no uuid that no row has.

- **AP6.135** A number OpenEMR takes as one more than the largest in use (a
  patient's `pid`, an address's or telephone number's id) is taken in turn:
  a second request waits for the first one's transaction to end. **Differs
  from OpenEMR**, where the second fails on the number the first took.

- **AP6.136** A text longer than its column, not refused by an earlier
  check, is `400` naming how many characters the field takes, and nothing is
  written. No text is cut. **Differs from OpenEMR**, where MySQL cuts it or
  the request is a `500`.

- **AP6.143** A text that holds a NUL (U+0000), in a body or a query, of this
  API or the FHIR API, that reaches the database is `400` "A text holds a NUL
  character, which can't be stored or searched for", and nothing is written.
  **Differs from OpenEMR**, whose MySQL text can hold one; PostgreSQL's
  cannot.
- **AP6.144** A write holding a number or date that the database does not
  take (out of its column's range, or not readable as one; `NaN` and
  `Infinity` are no integers) is `422`, and nothing is written. A value an earlier requirement reads otherwise is
  answered as it says. **Differs from OpenEMR**, where MySQL changes the
  value or the request is a `500`.

- **AP6.137** The file of an upload (`AP6.96`) goes with its transaction
  (`AP6.132`): when that is not kept, at whichever step it ends, the file is
  removed, one written in part too. When the database's answer to the commit
  is lost, so that the document may be stored, the file stays, and the
  service log names it by its uuid. A server that stops between writing the
  file and the commit leaves the file. **Differs from OpenEMR**
  (`library/classes/Document.class.php`, `createDocument`), which writes the
  file first and leaves it when the row then fails.

- **AP6.138** What belongs to an encounter marked with a sensitivity is
  left out for a user who lacks the ACL `sensitivities/<it>`, as though it
  did not exist, as `fhir:FH7.33` hides it. These reads leave it out: the
  encounter itself (`AP6.51`, `AP6.52`), its SOAP notes (`AP6.56`), its
  vitals (`AP6.59`), a medical problem's row for it (`AP6.62`, `AP6.63`),
  a surgery or dental issue whose first link (`issue_encounter`) is to it
  (`AP6.71`), its procedure orders (`AP6.85`, `AP6.86`), and the documents
  filed under it (`AP6.93`; `AP6.94` is `403`). A list with nothing left
  answers as an empty one. The answer to a medical problem's `PUT` leaves it
  out too, though the change is made. Allergies and medications are always
  shown, as harm could come of not knowing them. **Differs from OpenEMR**,
  whose standard API returns all of it, though its own screens hide the
  encounter. **Decided by the maintainer (2026-12-24).**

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
  limited to its own Tasks and referrals.", code `0`. Of the FHIR API it may
  `GET` `/fhir/Task` and `/fhir/ServiceRequest`, or one of either, and `PUT`
  `/fhir/Task/:uuid` (`FH7.344`, `FH7.345`); any other is the same `403`
  (`BearerTokenAuthorizationStrategy::addressBookClientMayCall`).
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
  "Route not found", code `0`. Every route of `AP6.9` is served, after its
  scope (`AP6.26`) and ACL (`AP6.27`) checks pass. Amended 2026-12-07: the
  interim `501` for a route not yet implemented is gone.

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
  a repeated name keeps its first place and its last value, and a `.` or
  space in a name is `_`), each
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
  `external_provider`. Compare `abook_type` with those values and both
  `abook_type` and `physician_type` with `list_options.option_id` under
  `openemr_ci` (`SC2.23`), as in `PractitionerService::search`. Each row is every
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
  `abook_type`, or `null` when none), and `last_updated`, never `username`.
  As in `UserService::search`, compare both `list_options.list_id` with
  `abook_type` and `option_id` with `users.abook_type` under `openemr_ci`
  (`SC2.23`). Missing uuids are not made: a user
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
  `username`, checked before the rest, is refused ("Username is invalid",
  `Callback::INVALID_VALUE`) on a create when a user has it already, without
  regard to case, and on an update unless it is the one the user has.
  **Differs from OpenEMR**, which stores it: a username is how sign-in,
  tokens and the ACL find a user, so changing one here gives its holder
  another user's rights.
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
  patients whose column contains its value under `openemr_ci` (`SC2.23`),
  ignoring case and accents. `%` and `_` are wildcards. Each of `ss`, `phone_home`,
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
  `suffix`, when empty (PHP's `empty`), the last word of `lname` when there
  is another word before it and it is `Jr`, `Jr.`, `Sr` or `Sr.` (without
  regard to case, written so) or `II`, `III` or `IV` (in capitals), else
  `null`; words being separated by spaces or commas; then `provider_uuid`, the uuid of the user
  `providerID` names when that user's `npi` is neither null nor empty,
  else `null`; `previous_names`; and `addresses`. `previous_names` takes the
  patient's `patient_history` rows, by `id`, whose `history_type_key` is
  `name_history`, each once, and one of those sharing a uuid: `previous_name_first`,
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
  then each of its active addresses once (`contact` rows for `patient_data`
  and the patient's `pid`, their `contact_address` rows with `status` `A`,
  by `id`, and their `addresses` row): the address's `id`, its contact's `id`, its
  `contact_address` `id`, `period_start` (today at `00:00:00` when null),
  `period_end`, `type` (`both` when null), `use` (`home` when null),
  `priority` `0`, `line1`, `line2`, `city`, `district`, `state`,
  `postal_code` (its `zip`), `country_code` (its `country`), each `""`
  when null.
  **Differs from OpenEMR** (decided by the maintainer 2026-12-07): it finds
  the suffix anywhere inside the surname, so that "Ivanova" gets `IV` and
  "Smith III" `II`; and it joins the history rows with the addresses, so
  that each address is repeated once per history row and each history row
  without a uuid once per address.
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
  `discharge-disposition` option's title). Use `openemr_ci` (`SC2.23`) for
  `class_code` and `discharge_disposition` against `list_options.option_id`
  and for the discharge list's `list_id`. Both location mappings use
  `FH7.82`. Times are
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
  `… (valid format)`). As in `BaseValidator::validateCode`, both
  `list_options.list_id` and `option_id` use `openemr_ci` (`SC2.23`) for
  class validation here and in `AP6.55`. Failures are `400` as `AP6.38`.
- **AP6.54** It then takes the next encounter number (`sequences.id` plus
  one, stored back), a new uuid (with its `uuid_registry` row), `date`
  today (`YYYY-MM-DD`) when empty, and the patient's `pid`; a given
  `provider_taxonomy` becomes the code when it is, upper-cased and trimmed,
  a taxonomy code (`NNNXXXXXXX`, ten characters ending `X`) among the
  provider's additional codes (`users_taxonomy`) and not its primary
  (`users.taxonomy`), else `""`. It inserts the body's `form_encounter`
  columns as `AP6.48`, then a `forms` row: the date, the number,
  `New Patient Encounter`, the new row's id, the `pid`, the user's
  username and group (`groups.name`, matching `groups.user` byte for byte
  as in `UserService::getAuthGroupForUser`), `authorized` the given
  `provider_id` (clamped to a `tinyint`), `newpatient`. It answers
  `201` with the encounter (`AP6.50`) and `encounter`, its number.
- **AP6.55** `PUT /api/patient/:puuid/encounter/:euuid` (ACL
  `encounters/auth_a`, `write`) checks, in order: `pc_catid` not empty
  when given; `class_code` an `_ActEncounterCode` option when given and
  not empty; `puuid` as `AP6.53`; `euuid` (`Encounter UUID`) an
  encounter's and a uuid; `user` (`Encounter Author`) required, a
  user's `users.username` under `openemr_ci` (`SC2.23`), a string;
  `group` (`Encounter Provider Group`)
  required, a string. The `user` and `group` come only from the body. It
  then sets `facility` to the name of the facility `facility_id` when
  there is one; drops `date` without the ACL `encounters/date_a`; answers
  `500` when the encounter's sensitivity is set and the user lacks the
  ACL `sensitivities/<it>`; resolves a given `provider_taxonomy` as
  `AP6.54` (against the given, else the stored, provider), and without
  one clears it when a given `provider_id` differs from the stored one (as
  integers); and updates the columns as `AP6.49` on the encounter's number
  and the patient's `pid`, a given `encounter` ignored (**differs from
  OpenEMR**, which renumbers the encounter and leaves its forms, notes and
  charges under the old number). It answers `200` with the patient's encounter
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
  `forms` row of encounter `eid` with `formdir` `soap` names by
  `form_id`, whatever its `deleted`, one per such form, by form. Compare
  the directory under `openemr_ci` (`SC2.23`) here and in `AP6.58`, as
  `EncounterService::updateSoapNote` does. **Differs from OpenEMR:** also
  require the form and note to agree on the patient so a misfiled note
  cannot be read or changed through a different patient's visit.
  OpenEMR matches any `forms` row by `form_id` on read, so a form
  of another kind with the same id lists another visit's note, or one note
  twice; none is `404` with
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
  first. Both standard reads compare `forms.formdir` byte for byte
  (`getVitalsForPatientEncounter` and `getVitalsForForm` use
  `SearchModifier::EXACT`). **Differs from OpenEMR:** require
  `form_vitals.pid = forms.pid` as well as matching form ids, so a
  conflicting link cannot assign one patient's readings to another.
  No match is `404` as `AP6.56`. A vitals record is `pid`, `puuid`,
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
  'vitals_column' cannot be null …`), and nothing is stored (`AP6.132`;
  **differs from OpenEMR**, which keeps the vitals and the form). Neither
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
  `provider_username` (the user whose username is `user`). The
  `SearchModifier::EXACT` filter compares `lists.type` byte for byte.
  Use `openemr_ci` (`SC2.23`) for `lists.user` against `users.username`
  and for the verification list's `list_id` and `option_id` against the
  list name and `lists.verification`. A `diagnosis` other than null and
  `""` becomes `AP6.64`'s coding. The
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
  `ct_key` matches the type exactly (a PHP array key), take the first
  matching row of its `ct_external` set as `define_external_table` orders
  and filters it. Use its long description or, when empty, its short one.
  Compare `code` in `codes`, `valueset` and `valueset_oid`, the ICD
  `formatted_dx_code`, `formatted_sg_code` and `pcs_code`, and the SNOMED
  `conceptid` as text under `openemr_ci` (`SC2.23`). The same collation
  applies to `modifier` when the third part is nonempty and not `0`, and
  to the `(disorder)` and `(procedure)` suffix filters on
  `sct_concepts.fullyspecifiedname` and `sct2_description.term` (tables
  from `library/standard_tables_capture.inc.php`). A set whose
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
  answers `200` with `AP6.63`'s row in `data`. As in `ConditionService`
  and `AllergyIntoleranceService`, the owner lookup, update and delete
  (`AP6.68`, `AP6.70`) compare `lists.type` under `openemr_ci` (`SC2.23`).
  The patient and issue identifiers must still match. The read back
  uses the exact type (`AP6.62`), so updating a row whose type differs
  only in case succeeds with `data` equal to `[]`.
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
  (the `allergyintolerance-verification` option's). Use the type, user
  and verification comparisons of `AP6.62`, and `openemr_ci` (`SC2.23`)
  for `users.facility` against `facility.name` and the reaction list's
  `list_id` and `option_id` against `reaction` and `lists.reaction`.
  A `diagnosis` other than null and `""`, and a `reaction` whose option has codes (both not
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
  one row is a bare object, else `404` as `AP6.56`. The `ListService`
  queries here and in `AP6.72` compare `lists.type` with the path's type
  under `openemr_ci` (`SC2.23`). The patient and row ids still have to match.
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

## Appointments

- **AP6.73** `GET /api/appointment` and `GET /api/patient/:pid/appointment`
  (ACL `patients/appt`), as `AppointmentRestController` and
  `AppointmentService::getAppointmentsForPatient` give them. Every
  appointment route first gives a uuid to each event, patient, user, and
  facility row without one (`AP6.29`). A row of
  `openemr_postcalendar_events` is joined to its patient (`pc_pid`), its
  provider (`pc_aid`), and its facility and billing location with their
  `Location` uuids (`FH7.82`); `pc_pid` and `pc_aid` are text compared with a
  number as MySQL compares them (`AP6.56`). The fields, in order, are
  `pc_eid`, `pc_uuid`, `fname`, `lname`, `DOB`, `pid`, `puuid`,
  `pce_aid_uuid`, `pce_aid_fname`, `pce_aid_lname`, `pce_aid_npi`,
  `pc_aid`, `pc_apptstatus`, `pc_eventDate`, `pc_startTime`,
  `pc_endTime`, `pc_time`, `pc_facility`, `pc_billing_location`,
  `pc_catid`, `pc_pid`, `pc_title`, `pc_website`, `pc_informant`,
  `facility_name`, `facility_uuid`, `billing_location_name`, and
  `billing_location_uuid`; rows are in `pc_eid` order, in a bare JSON
  array, `[]` when none. With no patient named (the first route, or a
  `:pid` of exactly `0`) every row is answered and every value that is
  not null is a string; otherwise numbers are numbers. A `:pid` is
  trimmed and, if all digits, loses its leading zeros; one that is then
  empty or `0` answers `[]`; else the rows are those whose `pc_pid`
  equals it as text and whose patient exists.
- **AP6.74** `GET /api/appointment/:eid` and
  `GET /api/patient/:pid/appointment/:eid` (ACL `patients/appt`) answer
  an array of the row whose `pc_eid` equals `:eid` as MySQL compares
  them, with `AP6.73`'s fields and `pc_duration` (after `pc_time`),
  `pc_room` (after `pc_catid`), and `pc_hometext` (after `pc_pid`);
  numbers are numbers. Without a row the first answers `404` as
  `AP6.56`. The second answers `404` with
  `{"message": "record not found"}` unless the row has a patient, `:pid`
  is numeric, and their integer values are equal.
- **AP6.75** `POST /api/patient/:pid/appointment` (ACL `patients/appt`,
  `write` or `addonly`) checks the body with the path's `pid`:
  `pc_catid`, `pc_duration`, `pc_facility`, and
  `pc_billing_location` (required, numeric); `pc_title` (required, 2 to
  150 bytes); `pc_hometext` and `pc_apptstatus` (required strings);
  `pc_eventDate` (required, `YYYY-MM-DD`); `pc_startTime` (required,
  5 bytes); `pc_aid` (optional, numeric, a user's id); `pid` (as
  `AP6.73` reduces it, digits naming a patient); and `pc_website`
  (optional string). Failures are `400` with the messages bare, an array
  or object read as text `500`. It inserts a row with a new uuid and its
  `uuid_registry` row, the reduced `pid` as `pc_pid`, the checked
  fields (`pc_aid` and `pc_website` null when absent), `pc_time` now,
  `pc_informant` the token user's id, `pc_eventstatus` and
  `pc_sharing` 1, and `pc_multiple` 0; text too long for its column is
  cut and a number outside its column's range is brought to its limit, as
  MySQL does outside strict mode. `pc_startTime` is read as `H:MM` or
  `HH:MM`, and `pc_endTime` is that plus `pc_duration` seconds, both
  within one day. It answers `200` with `{"id": <pc_eid>}`. This differs
  from OpenEMR for a `pc_startTime` in any other form: it is stored as
  midnight, where PHP's `strtotime` reads some other forms.
- **AP6.76** `DELETE /api/patient/:pid/appointment/:eid` (ACL
  `patients/appt`, `write`) answers `404` as the second route of
  `AP6.74` does under the same conditions; otherwise it deletes the row of
  that `pc_eid` and patient and answers `200` with
  `{"message": "record deleted"}`.

## Immunizations

- **AP6.77** `GET /api/immunization` (ACL `patients/med`), as
  `ImmunizationRestController` and `ImmunizationService::search` give it,
  after `AP6.33` for `immunizations` and `patient_data`: every row, in
  `id` order, in `AP6.29`'s answer. The query takes no search field. Links
  are `AP6.30`'s with `site` set. Each row has `id`, `uuid`, `puuid`,
  `administered_date`, `cvx_code`, `cvx_code_text`, `manufacturer`,
  `lot_number`, `added_erroneously`, `administered_by_id`,
  `administered_by`, `education_date`, `note`, `create_date`,
  `update_date`, `amount_administered`, `amount_administered_unit`,
  `amount_administered_unit_title`, `expiration_date`, `route`,
  `administration_site`, `site_display`, `site_code`,
  `completion_status`, `reason_code`, `refusal_reason`,
  `refusal_reason_codes`, `refusal_reason_cdc_nip_code`,
  `refusal_reason_description`, `provider_uuid`, `provider_npi`,
  `provider_username`, `primarySource`, `euuid`, `facility_uuid`, and
  `facility_location_uuid`, from the patient, the `CVX` code, the site,
  unit, and refusal-reason list options, the administering user, and the
  encounter whose facility has a `Location` uuid (`FH7.82`). As in
  `ImmunizationService::search`, compare the CVX type key and code,
  the list and option ids for site, dose unit and refusal reason, and
  `information_source` below under `openemr_ci` (`SC2.23`). The numeric
  code type must also match. `administered_date`,
  `create_date`, `education_date`, and `expiration_date` are
  `YYYY-MM-DDTHH:MM:SS+00:00`; this differs from OpenEMR where a site sets
  a time zone, whose offset PHP writes. `amount_administered` is a number,
  `0` when null. `primarySource` is true for a `new_immunization_record`
  naming who gave it, and for `other_provider`, `birth_certificate`,
  `school_record`, or `public_agency`.
- **AP6.78** `GET /api/immunization/:uuid` (ACL `patients/med`) answers
  `AP6.77`'s row for `:uuid` as the single record of `AP6.29`, numbers as
  numbers, with `primarySource` always `false`: OpenEMR compares the
  prepared query's number with a string. No such row is `404` with empty
  `data`; a `:uuid` that is not a uuid is `500` "UUID columns must be a
  valid UUID string", code `0`.

## Drugs

- **AP6.79** `GET /api/drug` (ACL `patients/med`), as
  `DrugRestController` and `DrugService::search` give it, after giving
  uuids to `drugs` rows without one (`AP6.33`, with `table_id`
  `drug_id`): every drug joined to each of its inventory lots and each of
  its prescriptions, so a drug can appear more than once, in `AP6.29`'s
  answer with `AP6.77`'s links. The query takes no search field. Each row
  has `drug_id`, `uuid`, `name`, `ndc_number`, `form`, `size`,
  `unit`, `route`, `related_code`, `active`, `drug_code`,
  `rxnorm_drugcode`, `manufacturer`, `lot_number`, `expiration`,
  `drug_last_updated`, and `drug_date_created`. `rxnorm_drugcode` is
  the prescription's when it has one, else the drug's `drug_code`, else
  `""`. When it is not empty, `drug_code` is its coding (`AP6.65`'s
  form), read as `RXCUI` when it is the drug's own code with no type; a
  code with no description takes the drug's name. Rows are in `drug_id`
  then inventory then prescription order; this differs from OpenEMR, which
  fixes no order.
- **AP6.80** `GET /api/drug/:uuid` (ACL `patients/med`) answers the first
  of `AP6.79`'s rows for `:uuid` as the single record of `AP6.29`,
  numbers as numbers. No such row, or a `:uuid` that is not a uuid, is
  `404` with empty `data`.

## Prescriptions

From `src/Services/PrescriptionService.php` and
`src/RestControllers/PrescriptionRestController.php`.

- **AP6.81** `GET /api/prescription` (ACL `patients/rx`) lists one
  patient's records: every `prescriptions` row and every medication list
  entry that no `lists_medication` row ties to a prescription, with the
  members `PrescriptionService::getBaseSql` selects, and `drugcode`
  (`AP6.64`'s coding of a non-empty `rxnorm_drugcode`, a code without a
  description taking the drug's). A prescription's row has
  `request_intent_title` `Order`, and `category_title` `Home/Community`
  when its own is empty. The information source is named from the
  `medication_adherence` list, as OpenEMR does. Use `openemr_ci` (`SC2.23`)
  for `lists.type` against `medication` (including the owner lookup in
  `AP6.82`), `lists.user` against `users.username`, and both `list_id` and
  `option_id` for `drug_route`, `drug_interval`, `drug_units` and
  `medication_adherence` (adherence and information source).
  The refusals, in order and
  each `400` under `patient.uuid`: no or an empty `patient_uuid`; one that
  names no patient; a user without `patients/demo`. Every other parameter
  names a column the value must equal exactly: `source_table`, `drug`,
  `active`, `intent`, `category`, `intent_title`, `category_title`,
  `rxnorm_drugcode`, `status`, `dosage`, `quantity`, `note`, `unit`,
  `route`, `diagnosis`; any other name is `500` "invalid search field
  identifier". **Differs from OpenEMR:** it also takes other column names,
  and answers one that does not exist (`_limit` among them) with `200` and
  an HTML page quoting the query. The rows are ordered by source, then
  uuid; OpenEMR fixes no order.
- **AP6.82** `GET /api/prescription/:uuid` (ACL `patients/rx`) answers
  `AP6.81`'s record for `:uuid`. A uuid that is invalid, unknown, or of a
  patient who does not exist is `400` "invalid or nonexisting value"; a
  user without `patients/demo` is refused as in `AP6.81`.
- **AP6.83** `POST /api/prescription` (ACL `patients/rx`, `write` or
  `addonly`) stores a prescription from the body's `INSERTABLE_FIELDS` and
  answers `201` with its `id` and `uuid`. Refusals, each `400`: `drug` or
  `patient_id` absent, null, or empty; `patient_id` not a positive integer
  or its digits; no such patient; no `patients/demo`; a non-zero numeric
  `encounter` that is not that patient's. Values are converted as
  `buildInsertColumns` and MySQL's non-strict mode convert them.
  **Differs from OpenEMR:** a `txDate` that is absent or no date, which
  OpenEMR stores as `0000-00-00`, is stored as today, since the column
  cannot be null; a bad `start_date` or `end_date` is stored as null.
- **AP6.84** `DELETE /api/prescription/:uuid` (ACL `patients/rx`, `write`)
  sets `active` to `0` and `date_modified` to now, answering
  `{"message": "record deleted"}`. Refused as `AP6.82` refuses; also
  "invalid or nonexisting value" for a medication list entry, and under
  `patient.uuid` when a `patient_uuid` parameter is not the owner's.

## Procedures

From `src/Services/ProcedureService.php` and
`src/RestControllers/ProcedureRestController.php`.

- **AP6.85** `GET /api/procedure` (ACL `patients/med`) lists every
  `procedure_order` with `activity` `1`, newest `date_ordered` first and
  undated last, with the members `ProcedureService::getAll` selects, its
  numbers as text (`AP6.29`), and `order_uuid`. `order_codes` is by
  sequence; `reports` by sequence, then newest `date_report` first, each
  with its `results`. A non-empty `order_diagnosis` is split at `;` and
  each part at `:`; the codes' `diagnoses` stay as stored. An order with
  codes also has the first code's `procedure_name`, `procedure_code`, and
  `procedure_order_title`, and its split `diagnoses` when not empty. An
  order whose first report has results also has the first result's members.
  The query selects nothing; it appears only in the links. Rows without a
  uuid are given one first.
- **AP6.86** `GET /api/procedure/:uuid` (ACL `patients/med`) answers one
  active order: as `AP6.85`, with numbers as numbers, every column of its
  codes, reports, and results, the codes' non-empty `diagnoses` split, the
  first code's `diagnoses` even when empty, and of the first result only
  `result_status`, `result_code`, `result_text`, and `result_uuid`. A uuid
  that is no order's is `400` ("invalid or nonexisting value" under
  `uuid`); an inactive order is `404`. **Differs from OpenEMR:** OpenEMR
  answers `500` ("Malformed UTF-8 characters") for any order that has a
  report, because the report's and result's binary `uuid` stay in the
  answer; this server answers the order, with each `uuid` as text.

## Insurance companies

From `src/Services/InsuranceCompanyService.php`, `AddressService.php`,
`PhoneNumberService.php`, `src/Validators/InsuranceCompanyValidator.php`,
and `src/RestControllers/InsuranceCompanyRestController.php`. All five
routes need ACL `acct/bill`, the writes with `write`. Companies without a
uuid are given one first.

- **AP6.87** `GET /api/insurance_company` lists companies by id with their
  address, work and fax numbers, and X12 partner name, one row for each
  pairing of address and numbers. It takes `uuid`, `name` (any part
  under `openemr_ci`, `SC2.23`), `cms_id` and `alt_cms_id` (exact), and
  `ins_type_code` and `inactive` (the number the value begins with);
  parameters are all required to match, and an array's values any. For
  `uuid` and the two numbers, only what follows the last `|` is read. Any
  other parameter, or a `uuid` that is none, is `400`
  ("invalid or unsupported search parameter" under `search`). **Differs
  from OpenEMR:** a known code system before `|` is not translated.
- **AP6.88** `GET /api/insurance_company/:iid` answers every column of the
  company whose id is the number `iid` begins with, as a bare object;
  otherwise `404` with an empty body.
- **AP6.89** `GET /api/insurance_type` answers the
  `insurance_type_codes` names as an object keyed `1`, `2`, …, in id
  order.
- **AP6.90** `POST /api/insurance_company` refuses with `400` first by the
  company's rules (`name` required) and then by the address's, then stores
  the company with the next `sequences` number and answers `201`
  `{"iid": …}`. An absent `x12_default_partner_id` is stored as `0`. An
  address is stored only when `city` and `state` are both given; a
  non-empty `phone` is stored as a work number, country code `+1`, from its
  first run of three, three, and four digits, or empty.
- **AP6.91** `PUT /api/insurance_company/:iid` refuses as `AP6.90` does
  (`name` is still required); an unknown company is `404`. Given columns
  replace stored ones; `inactive` is not changed. Given address members are
  merged into the stored address, replacing every address of the company or
  adding one. A `phone` replaces the work numbers. It answers `200`
  `{"iid": …}` with the path's text. As OpenEMR does: a company with no
  telephone number of any type stores the new one and answers `404`; one
  with only other types answers `200` and stores nothing; and an `iid`
  that is not a number but begins with one changes the company, then
  answers `404` if the body has address members.

## Documents

From `src/RestControllers/DocumentRestController.php`,
`src/Services/DocumentService.php`, `library/classes/Document.class.php`,
`controllers/C_Document.class.php` (`retrieve_action`),
`library/sanitize.inc.php` (`isWhiteFile`), and
`src/BC/Crypto/ContextualEncryptionTrait.php`. The reads need ACL
`patients/docs`, the upload with `write` or `addonly`. Documents without a
uuid are given one first. Each route answers `400` ("Invalid pid" under
`pid`) unless a patient has the number `pid` begins with.

- **AP6.92** The `path` parameter names a category: parts separated by `/`,
  each matched to a category name under `openemr_ci` (`SC2.23`), with the
  name's spaces and the part's underscores removed. The first element, empty
  when the path
  begins with `/`, is not checked; the second may be any category; each
  later one MUST be a child of the one before, where an unknown name's
  parent and id are both taken as nothing. The category chosen is the one
  the last element names.
- **AP6.93** `GET /api/patient/:pid/document` answers the patient's
  documents in the category, those deleted left out, each as `filename`,
  `hash`, `id`, `mimetype`, and `docdate`. A path `AP6.92` rejects, or no
  document, is `404` with an empty body. A document the user could not
  download by `AP6.94`'s `aco_spec` is left out. **Differs from OpenEMR**,
  which lists it.
- **AP6.94** `GET /api/patient/:pid/document/:did` sends the file of the
  document whose id is the number `did` begins with. It is `403`
  `Access denied` unless the document is the patient's and the user passes
  the `aco_spec` of every category it is in. The file is
  `<site>/documents/` then the last `path_depth` directories and the name
  from the stored `url`, decrypted (`AP6.96`) when the row says it is
  encrypted. No file, or an empty one, is `400` with an empty body. The
  answer is an attachment named by the document (`unknownName` without a
  name), with its media type (`application/octet-stream` without one;
  `text/*` adds `charset=utf-8`), not to be stored by caches. **Differs
  from OpenEMR:** a deleted document is `400` as one with no file, where
  OpenEMR sends it; ownership is checked even when `pid` is not all digits,
  where OpenEMR then sends any patient's document; only files under the
  site's `documents` are read; a name outside ASCII, or with `%`, is sent
  with an ASCII stand-in and `filename*`, where OpenEMR answers `500`.
  CouchDB documents are `501` until CouchDB is supported.
- **AP6.95** `POST /api/patient/:pid/document` takes `multipart/form-data`
  with a file `document`, up to 30 MiB; without one it is `400` ("A valid
  document file is required" under `document`). Every other request keeps
  the service's body limit, and no body is read before the token is
  accepted; one too large is `413`. It is `404` with an empty
  body, storing nothing, when `secure_upload` is on and the file's media
  type (`AP6.97`) is not on the active `files_white_list` (`list_id` compared
  under `openemr_ci`, `SC2.23`; the media type or `type/*` matched byte-for-byte
  against each active `option_id`, as PHP `in_array` in `isWhiteFile`), when
  `AP6.92` rejects `path`, or when the file
  is empty. Otherwise it stores the file (`AP6.96`) and a `documents` row
  numbered from `sequences`, with the name, size, SHA3-512 digest, media
  type, owner, today's date, and the `eid` parameter as the encounter; files
  it under the category, if the path named one; and answers `true`.
  **Differs from OpenEMR:** a `pid` that is not all digits is the invalid
  `pid` answer, where OpenEMR stores the file under no patient; `revision`
  is the time of the upload, not a zero date; no thumbnail is made; with
  `document_storage_method` set to CouchDB the answer is `501`.
- **AP6.96** A new file is `<site>/documents/<pid>/<uuid>`, with the
  directory and file readable by their owner only. With `drive_encryption`
  on (the default) its content is encrypted as `encryptForFilesystem` does:
  `AC4.56`'s form under the **database** keys of the current version, made
  if missing as `AC4.61` makes them. Reading, content with no version
  prefix is in the clear.
- **AP6.97** The media type is told from the content, never the name:
  PDF, PNG, GIF, JPEG, TIFF, DICOM, and ZIP by their signatures (a ZIP
  that is an office document is not `application/zip`); then JSON, HTML,
  XML, and scripts by how text begins; other text without control
  characters is `text/plain`; anything else is
  `application/octet-stream`. **Differs from OpenEMR,** which asks
  libmagic: fewer types are told apart, so text that libmagic would call
  something narrower, such as CSV, is `text/plain` here.

## Employers

From `EmployerRestController`, `EmployerService`, `TokenSearchValue`,
`DateSearchField`, `SearchFieldStatementResolver` and `CodeTypesService`.
The route reads `employer_data`; its ACL and UUID checks are `AP6.6` and
`AP6.7`.

- **AP6.98** `GET /api/patient/:puuid/employer` answers a list (`AP6.29`)
  of the patient's `employer_data` rows, by `id`: `id`, `uuid`, `name`,
  `street`, `street_line_2`, `postal_code`, `city`, `state`, `country`,
  `date`, `start_date`, `end_date`, `pid`, `puuid`, `created_by`,
  `user_uuid` (the creating user's), `occupation`, `occupation_codes`,
  `industry_codes_display`, `industry`, `industry_codes`, and
  `occupation_codes_display`; the codes and displays are the `codes` and
  `title` of the `OccupationODH` and `IndustryODH` list options. Compare
  both list and option ids under `openemr_ci` (`SC2.23`), as in
  `EmployerService`. A UUID that names no patient selects nothing.
- **AP6.99** The query's parameters search, and every one must hold; a
  parameter given as an array holds when any of its values does. Under
  `openemr_ci` (`SC2.23`), `name` is contained in the name, with `%` and
  `_` as wildcards, and `occupation` and `industry` equal the column. Of
  `system|code` the code is searched, written `<type>:<code>` when the
  system is one OpenEMR has code types for. `pid` takes a UUID, and so
  selects nothing. `puuid` is replaced by the path's patient. Any other
  name (`_limit` and `_offset` among them), or a value its parameter does
  not take, is `400` with "invalid or unsupported search parameter" under
  `search`.
- **AP6.100** `start_date` and `end_date` take
  `[prefix]yyyy[-mm[-dd]][Thh:mm[:ss[.f]]][Z|±hh:mm]`, which stands for the
  whole period it names, a part out of range being brought into it. A
  value with a zone is read there and compared in the database's local
  time. `eq` (the default) selects a column inside the period, `ne`
  outside it, `lt` and `eb` before its start, `le` up to its end, `gt` and
  `sa` after its end, `ge` from its start. Any other prefix, `ap`
  included, is `400`. A row without the date matches none of them.
- **AP6.101** **Differs from OpenEMR:** an `id` parameter is `400` as an
  unsupported one; OpenEMR's query names `id` ambiguously and answers
  `500` with the SQL statement in the body (`W0.30`). A user without the
  ACL gets `403` for a `puuid` that is no UUID too, where OpenEMR answers
  `400` first.

## Insurance policies

From `InsuranceRestController`, `InsuranceService`, `CoverageValidator`,
`ListOptionRule` and `ListService`. A policy is a row of `insurance_data`.
The routes first give a uuid to every policy, patient and insurer without
one. A **record** is every column of the row, `subscriber_DOB` so spelt.

- **AP6.102** `GET /api/patient/:puuid/insurance` answers a list (`AP6.29`)
  of the patient's records, each with `puuid` and the insurer's
  `insureruuid`, `ins_type_code` and `cqm_sop`; ordered by `type`, then
  current policies (no `date_end`, or one after today), those with a future
  `date_end` first, then `date` and `date_end` downward and
  `policy_number` upward. It searches as `AP6.99` does, comparing `type`
  and `policy_type` as codes and `plan_name` by containment under
  `openemr_ci` (`SC2.23`). The other filters are
  `policy_number` and `group_number` exactly; `date` and `date_end` as
  `AP6.100` periods, by day; `uuid`. A path or `uuid` that is no UUID, and
  any other name, is `400` under `search`.
- **AP6.103** `GET .../insurance/:uuid` answers the one record as the list
  shows it; `404` with empty `data` when the patient has none such; `500`
  "UUID columns must be a valid UUID string" (`AP6.5`) when either id is no
  UUID.
- **AP6.104** A write is checked as `CoverageValidator` checks it: `type`
  `primary`, `secondary` or `tertiary` (only `primary` under
  `insurance_only_one`); a numeric `provider`; lengths; `sub_relation`,
  `state_list`, `country_list` and `sex` list options; `accept_assignment`
  `TRUE` or `FALSE`; `policy_type` empty or one of OpenEMR's codes; dates
  `Y-m-d`; no other policy of the patient with the same `type` and `date`;
  `date_end` present whenever `date` is (it may be empty) and not before
  it. With the subscriber's names and social security number all given, a
  `self` relationship needs the patient's number and a current or previous
  name, and any other relationship needs a different number.
- **AP6.105** `POST` takes `type` as `primary` when absent, answers `400`
  `{"puuid::INVALID_PUUID": "Patient uuid invalid"}` for no such patient,
  else stores the checked body and answers the record; a column the body
  does not give is empty, and `date_end` empty is null.
- **AP6.106** `PUT .../insurance/:insuranceUuid` refuses the patient as
  `AP6.105` does, checks the body with every field optional except `type`
  (`primary` when absent) and the uuid of an existing policy, and refuses
  another patient's policy with `{"uuid": "Insurance policy not found"}`.
  It replaces the record: a column the body does not give becomes null
  (`accept_assignment` and `policy_type` empty). A uuid that is no UUID is
  `500` "Invalid UUID string: <it>" when the body has a `date`.
- **AP6.107** `GET .../insurance/$swap-insurance?type=&uuid=` needs write
  access, and in one transaction gives the policy `uuid` the `type`, and the
  patient's latest policy of that `type` (compared under `openemr_ci`,
  `SC2.23`), if any, the policy's former type;
  it answers `{"src": record, "target": record or null}`. It is refused when
  the `type` already holds another policy with the source's `date`, or when
  either record would not pass an update (`AP6.106`). While the two trade
  places one waits without its end date (**differs from OpenEMR**, where a
  policy with an end date fails there, also when `type` is the one it has);
  an update that fails
  midway is `500` "Failed to update insurance policy with uuid: <uuid>" and
  changes nothing. A `uuid` that is no UUID is `500` "Invalid UUID string:
  <it>".
- **AP6.108** **Differs from OpenEMR:** the swap's policy MUST belong to the
  patient in the path, else it is refused as an unknown one; OpenEMR
  changes another patient's policy. A swap without `type` or `uuid` is
  `400` naming the missing key; OpenEMR answers `500` with the PHP file
  and line (`W0.30`).

## Reopening charges

From `InsuranceReopenChargesRestController`, `PolicyReopenService`,
`EffectiveInsuranceRule` and `CoverageDay`. Both routes need the
`$reopen-charges` scope, `patients/demo` and `acct/bill` write. Each
answers `400` `{"puuid::INVALID_PUUID": "Patient uuid invalid"}` for no
such patient.

- **AP6.109** The policy **in force** for a type on a day is the patient's
  policy of that type that has started by then (no `date` counts as
  started) and not ended (`date_end` absent or not before the day), the
  latest `date` then the highest id winning; one whose `provider` is no
  insurer id leaves the type with none. The types with one, in the order
  `primary`, `secondary`, `tertiary`, are numbered from 1 as they stand.
- **AP6.110** An encounter of the patient is a **candidate** for the policy
  `insuranceUuid` (level 1, 2 or 3 by its type) when: it has an active,
  billed charge other than a copayment; no claim of it with status over 1
  went to the policy's insurer; on its date the policy is in force and
  numbered as its level (so a `secondary` with no `primary` in force never
  is); `last_level_closed` is at least the level less 1; and its balance is
  above zero. The balance is the active charges other than copayments and
  the drug sales, less the payments and adjustments not deleted.
- **AP6.111** `GET .../insurance/:insuranceUuid/$reopen-charges` answers
  `{"encounters": [...]}`, latest date then number first, each
  `encounter`, `date`, `last_billed_to` (the insurer of its latest claim
  with status over 1, else null) and `balance` (two decimals, as text). A
  policy that is not the patient's, or a uuid that is none, has no
  candidates.
- **AP6.112** `POST` takes `{"encounters": [...]}`, each a positive whole
  number or its digits, else `400` "A list of encounter numbers is
  required" under `encounters`. Each distinct one that is a candidate is
  reopened in its own transaction, the encounter locked: its active charges
  become unbilled with no `bill_date`; `last_level_billed` and
  `last_level_closed` become the level less 1, `stmt_count` 0 and
  `last_stmt_date` null. It answers `{"reopened": [...]}`, those done, in
  the order asked.

## Patient messages

From `MessageRestController` and `MessageService`; a message is a `pnotes`
row. In these and the transaction routes, an id in the path that is not
all digits is read as MySQL reads text compared with a number (`9801x` is
`9801`), except where a new row would be filed (`AP6.118`).

- **AP6.113** `POST /api/patient/:pid/message` and `PUT .../message/:mid`
  need `body` (2 to 65535 bytes), `to`, `from`, `groupname` and `title`
  (2 to 255) and `message_status` (2 to 20), else `400` with the
  validator's messages alone. A **line** is a newline, the local time
  `Y-m-d H:i`, ` (<from> to <to>) ` and the body.
- **AP6.114** `POST` stores an active, authorized message of the patient
  whose body is the line, `user` `from`, `assigned_to` `to`, and answers
  `201` `{"mid": <id>}`. `PUT` adds the line to the patient's message
  `mid` and replaces the rest, and answers `200` `{"mid": "<as given>"}`;
  `DELETE` marks it deleted and answers `200` `true`. `PUT` and `DELETE`
  answer so when the patient has no such message, changing nothing.

## Patient transactions

From `TransactionRestController` and `PatientTransactionService`; a
transaction is a `transactions` row, its fields rows of `lbt_data`. A
**row** here is `form_id`, `title`, `groupname`, `authorized`, and `body`,
`refer_date`, `refer_diag`, `refer_from`, `refer_to`, `refer_risk_level`,
`refer_vitals`, `refer_authorization`, `refer_visits`,
`refer_validFrom` and `refer_validThrough`, each the field's value or
empty; one for each `form_id`, group and title, `form_id` null for a
transaction with no fields.

- **AP6.115** `GET /api/patient/:pid/transaction` answers a list
  (`AP6.29`, its links naming the `site`) whose `data` holds one element,
  the array of the patient's rows (matching `lbt_data.field_id` under
  `openemr_ci`, `SC2.23`), or is empty when there are none.
- **AP6.116** `POST` with an empty or absent `type` is `500` "type is not
  valid" (`AP6.5`). A `LBTref` needs `referralDate` (`Y-m-d`), `body` (2
  to 150 bytes), and `groupname` and `referByNpi` as strings. It stores the
  transaction (`title` the `type`, the caller as `user`, authorized) and
  its eleven fields together: `refer_from` and `refer_to` are the ids of
  the users with `referByNpi` and `referToNpi`, `refer_risk_level` is
  `riskLevel` in lower case, a field not given is null; and answers `201`
  `data` `[{"id": n, "form_id": n}]`.
- **AP6.117** `PUT /api/transaction/:tid` sets the transaction's date to
  now, replaces each field it already has (`lbt_data.field_id` compared under
  `openemr_ci`, `SC2.23`) whose new value PHP does not call
  empty, and answers `200` with `data` the array of its rows.
- **AP6.118** **Differs from OpenEMR:** a `POST` of a message or
  transaction MUST name a patient by all digits, else `404` with an empty
  body; OpenEMR stores it under no patient. A transaction that fails its
  checks, or has no `groupname`, MUST NOT be stored (`400`); OpenEMR
  stores the failed one while answering `400`, and answers a missing
  `groupname` with the SQL statement and file names (`W0.30`). The FHIR Task a
  referral makes is `AP6.139`'s.

## A saved referral's task

From `PatientTransactionService`, `ReferralTaskService::afterSave`,
`ReferralNoticeService` and `ReferralNoticeRepository`, read at 8.6.0. An **own task** is the referral's as in `FH7.342`; it is **open**
unless completed, cancelled, entered in error, failed or rejected.

- **AP6.139** After `AP6.116` or `AP6.117` stores a `LBTref`, each open own
  task of another owner than its recipient MUST become `cancelled`, reason
  "The referral was sent to another recipient.", or "The referral no longer
  names a recipient." when none is named, by the caller and with the next
  version. This is done whether or not `fhir_referral_tasks` is on.
- **AP6.140** When `fhir_referral_tasks` is on, the referral has no reply
  date, its recipient is a practitioner or organization as `FH7.122` reads
  them, and that recipient has no own task that OpenEMR did not set aside, one
  is made: `requested`, `order`, `fulfill`, the referral its focus, the
  recipient its owner, the referrer its requester, authored now. The
  referral, patients and users without a uuid get one first.
- **AP6.141** With `fhir_referral_notify_recipient` also on, a new task's
  recipient is told and a `referral_notice` records how: `direct_unavailable`
  when they have a Direct address, which is not built here; else
  `email_queued` for an email in `email_queue` from
  `patient_reminder_sender_email`, naming the practice and its phone and
  nothing of the patient; `email_failed` with the reason when an address is
  missing or not valid; `no_address` when they have neither.
- **AP6.142** The referral stays saved when its task or notice fails, and the
  failure is logged. **Differs from OpenEMR:** two saves of one referral take
  turns however long the first takes; OpenEMR gives up after 5 seconds and
  makes no task. **Not yet:** completing the task of a referral that has a
  reply date (`recordReply`), which files the reply as a document; these
  routes cannot set that date.

## Background services

From `BackgroundServiceRestController`, `BackgroundServiceRunner` and
`BackgroundServiceRegistry`; a service is a `background_services` row.
A name matches under `openemr_ci` (`SC2.23`). A **lease** is live while
`lock_expires_at` is later than now.

- **AP6.119** `GET /api/background_service` answers every service by
  `sort_order`, then name, and `GET .../:name` one, each as `name`,
  `title`, `active`, `running` (its lease is live), `execute_interval` and
  `next_run`; an unknown name is `404` `{"error": "Service not found"}`.
- **AP6.120** `POST .../:name/$run` forces only for a body whose `force` is
  the boolean `true`; a body that is not JSON is `400` `{"error": "Invalid
  JSON payload"}`. It answers `{"service", "status"}`: `skipped` (`409`)
  for an inactive service, or one with interval 0 unless forced;
  `already_running` (`409`) while its lease is live; `not_due` (`409`)
  before `next_run`, unless forced; else `executed` (`200`), or `error`
  (`500`). An unknown name is `404`, as above. The request holds no
  database connection while the run takes its own.
- **AP6.121** A run takes a lease of twice the interval, at least 60 minutes
  and at most a day, sets `next_run` an interval ahead, and ends the lease
  when the work is done, whether it succeeded or not, even if the caller has
  gone.
- **AP6.122** `POST /api/background_service/$run` runs, unforced, each
  service whose interval is above 0 and answers `200` `{"results": [{"name",
  "status"}]}`, an inactive one `skipped`. While another such request is at
  work it answers only `{"name": "orchestrator", "status":
  "already_running"}`.
- **AP6.123** **Differs from OpenEMR:** the work a service names is a PHP
  function. This server does that of `emailServiceRun` (`AC4.65`); any
  other answers `error`, as OpenEMR does for a function it cannot call.
  **Not yet:** the work of `phimail`, `MedEx`, `X12_SFTP`,
  `X12_SFTP_Receive` and `UUID_Service`. The server's own email loop obeys
  the `Email_Service` row (`AC4.65`).

## Session callers

The clinical user interface (`UI8`) signs in with the cookie session of
`/auth` (`AC4.41`) and calls the API from the same origin. It cannot be an
OAuth 2 public client: a public client is a patient's (`AC4.82`). Decided by
the maintainer, 2026-12-10.

- **AP6.124** **Differs from OpenEMR**, whose API takes bearer tokens only. A
  request to a standard API route with **no `Authorization` header** and the
  cookie of a signed-in session is made by that session's user, whose role is
  `users`. The session is checked as `AC4.63` (the user still active, same
  password hash, not idle past `timeout`); a session that fails the check, or
  no session, goes on to the bearer check, so the answer is the same
  `401` as for no token. A request on a user who is inactive, or is
  `oe-system`, is `401` as a bearer token's.
- **AP6.125** An `Authorization` header of any kind, even an invalid one,
  makes the request a bearer request alone: the cookie is not tried.
- **AP6.126** A request that is not `GET`, `HEAD`, or `OPTIONS` MUST carry
  the session's form token in `x-csrf-token` (`AC4.45`). Without it, or with a
  wrong one, it is `403` with message "The form token is missing or wrong",
  and nothing is done. The session cookie is `HttpOnly` (`AC4.42`).
- **AP6.127** A session caller holds `api:oemr` and every `user/` scope any
  route needs, so no scope refuses it; **the ACL of the route alone decides**
  (`AP6.3`, `AP6.9`): a user without `admin/super` is `403` on a facility
  write. It never holds a `patient/` or `system/` scope.
- **AP6.128** A session request has no token, so it writes no token audit
  event (`AP6.17`). Its `api` event (`AU5.17`) names the user and an empty
  client.
- **AP6.129** The FHIR API (`FH7`) takes the session as `AP6.124`–`AP6.128`
  do, for reads only: the session holds `api:fhir` and every `user/` read
  and search scope a FHIR route needs, and no write scope, so a FHIR write
  (`FH7.200`–`FH7.217`) by session is `401`, as for a token without the
  scope, and no form token is asked. Amended 2026-12-18, when the first FHIR
  writes were built. For a read the route's ACL alone decides, as in
  `AP6.127`. A route that `W0.42` or `FH7` marks "refused" is refused as
  before. Evidence: the same live test, `assert_session_api` (a Bundle
  with the cookie, `401` without, `403` on `Group` for a user without
  `admin/users`).

## Additions for the user interface

Two things the clinical user interface (`UI8`) needs that OpenEMR's API
does not give. Decided by the maintainer, 2026-12-12. OpenEMR's own screens
read these from the database directly.

- **AP6.130** **Differs from OpenEMR**, whose appointment lists take no
  query. `GET /api/appointment` and `GET /api/patient/:pid/appointment`
  (`AP6.73`) take a query parameter `date`, the last one given when there
  are several. Absent or empty, the answer is `AP6.73`'s. Otherwise it
  MUST be a real day written `YYYY-MM-DD`, or the answer is `400` with
  `{"message": "date must be a day, written YYYY-MM-DD"}`; the rows are then
  only those whose `pc_eventDate` is that day, in `AP6.73`'s fields and
  order. A repeating appointment is a single row (`pc_recurrtype`): it is
  answered on its first day only, where OpenEMR's calendar
  (`interface/main/calendar/modules/PostCalendar/pnuserapi.php`) shows it
  on each day it repeats.
- **AP6.131** **Not in OpenEMR.** `GET /api/visit_category` (ACL
  `encounters/auth_a`, `write` or `addonly`, as the encounter
  `POST` of `AP6.53`) answers, in a bare JSON array, the visit
  categories a new encounter may take, as
  `C_EncounterVisitForm::getVisitCategoriesForTemplate`
  (`interface/forms/newpatient/C_EncounterVisitForm.class.php`) offers
  them: rows of `openemr_postcalendar_categories` with `pc_active` 1,
  `pc_cattype` 0 (patients) or 3 (groups, only when the global
  `enable_group_therapy` is true), and `pc_constant_id` not `no_show`
  (compared under `openemr_ci`, `SC2.23`),
  each kept only when its `aco_spec` allows the caller `write`
  (`AC4.11`; an empty spec allows), in `pc_seq` order, then
  `pc_catid`. Each is `{"pc_catid": <number>, "pc_catname": <text>,
  "pc_cattype": <number>}`; the name is not translated (the caller
  translates it, as `xl_appt_category` would). The authorization server
  offers no scope for this route, so only a signed-in session
  (`AP6.127`) reaches it.

## Routes

- **AP6.9** The standard API is these 101 routes: OpenEMR's 100, in its
  order, then the one this rewrite adds (`AP6.131`). ACL is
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
| 101 | `GET` | `/api/visit_category` | `encounters/auth_a/write,addonly` | `C_EncounterVisitForm::getVisitCategoriesForTemplate` | Not in OpenEMR (`AP6.131`) |

## Not yet specified

The patient context of a SMART launch on the standard API (`AP6.6`) and
OpenEMR's local `APICSRFTOKEN` interface. For this project's session
interface see `AP6.124`–`AP6.129`. For API logging see `AU5.16`–`AU5.20`.

## Evidence

| Id | Test |
| --- | --- |
| AP6.1 | `api::tests` (`route_patterns_match_one_segment_per_parameter`, `routes_resolve_in_table_order`, `the_route_table_is_the_specs`, `sites_are_checked_before_tokens`); live `staff_call_the_standard_api` (a path and a method not in the table) |
| AP6.2, AP6.3 | live `staff_call_the_standard_api` (`version` and `product` with `api:oemr` alone, refused without it) and `api_scopes_and_acl` (the resource scope, the ACL, and a route's second check) |
| AP6.4, AP6.5 | golden `api` suite: the four keys, `400`, `500` and the lists' links; the error body, in each refusal |
| AP6.6 | `api::tests::no_patient_scope_reaches_the_patient_scope_routes`; live `api_scopes_and_acl` (a patient request) |
| AP6.7 | golden case `api-employer-bad-uuid` |
| AP6.8 | golden case `api-list-unknown` |
| AP6.10, AP6.12 | golden `api` suite (`openemr-server/tests/golden/api`): unknown sites, no token, unparsable and foreign tokens, recorded against OpenEMR 8.6.0 |
| AP6.11–AP6.23 | `openemr-server` `tests/oauth.rs` `staff_call_the_standard_api` and its helpers `api_refusals*`: each check in order, with a password-grant token |
| AP6.71, AP6.72 | `openemr-db` live `tests/clinical_lookups.rs`, `api_validate::tests` (date and time); golden cases `api-medication-*`, `api-surgery-*`, `api-dental-*` (lists, none, a loose pid, one, a loose id, another patient's, another type's; posts, invalid, empty, a bad pid, the created row; puts, another patient's, invalid; deletes, another patient's, none) |
| AP6.81–AP6.84 | `openemr-db` live `tests/clinical_lookups.rs`, `api_prescriptions::tests`; golden cases `api-prescription-*` (lists, with each refusal and filter; one of each kind, orphaned, unknown, bad; posts, each refusal, minimal, full, the created rows; deletes, and what is left) |
| AP6.85, AP6.86 | `tests/procedures.rs` (an order with reports); golden cases `api-procedure-*` (the list, with a query; one bare, orphaned, inactive, unknown, bad; two with reports, where this server differs) |
| AP6.87–AP6.91 | `api_insurance_companies::tests`; golden cases `api-insurance-*` (each search and refusal; one, loose, unknown; the types; each post and put, with the rows they leave) |
| AP6.79, AP6.80 | golden cases `api-drug-*` (the list, with a query; a drug with lots and its own code, with a typed code, with a prescription's code, with none; an unknown and a bad uuid) |
| AP6.77, AP6.78 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-immunization-*` (the list, with a query, one given, refused, by a nurse, of no patient, an unknown and a bad uuid) |
| AP6.73–AP6.76 | `api_appointments::tests`; live `appointments_are_listed_made_and_deleted` (`openemr-server/tests/appointments.rs`). golden cases `api-appointment-*` (lists, one, loose and unknown ids, a patient's, none, unknown or text patients, another patient's; posts, minimal, invalid, empty, an unknown or text patient, the created row; deletes, and what is left) |
| AP6.69, AP6.70 | `openemr-db` live `tests/clinical_lookups.rs`, `api_conditions::tests` (binary uuids); golden cases `api-allergy-*` (lists, one, a reaction's coding, a problem's uuid, bad uuids, a patient's, none, one of a patient's, another patient's, unknown; the 500s of a user and of a blank user; posts, minimal, invalid, missing, an unknown patient, the created rows; puts, nothing, blank, a problem, another patient's, an unknown patient or uuid, a bad uuid; deletes) |
| AP6.66–AP6.68 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-problem-mixed-type-*`, `api-problem-post*`, `api-problem-put*`, `api-problem-delete*`, `api-problem-after-*` (all fields, minimal, invalid, missing, types, an array, an object, empty, an unknown or bad patient, not JSON, the created rows; an update, nothing, unlisted fields, invalid, blank, another patient's, an unknown or bad patient, an allergy, an unknown or bad uuid; deletes of an allergy, another patient's, unknown, a bad patient, a problem, and what is left) |
| AP6.62–AP6.65 | `openemr-db` live `tests/clinical_lookups.rs`, `openemr-db` live `tests/codes.rs`, `api_conditions::tests` (array keys); `codes::tests` (systems); golden cases `api-problem-*` (the global list with and without query parameters, one, an allergy's uuid, a bad uuid, a patient's, none, an unknown or bad patient, one of a patient's, another patient's, an unknown or bad problem) |
| AP6.60, AP6.61 | `api_vitals::tests` (dates, uuids, saved values); golden cases `api-vital-post*`, `api-vital-put*`, `api-vital-after-p*` (all fields, empty, invalid, not JSON, unknown patient, details, a bad uuid, a boolean, odd values, the created rows, an update, another encounter, deleted, invalid, the updated row) |
| AP6.59 | `openemr-db` live `tests/clinical_lookups/forms.rs`, `openemr-db` `vitals::tests` (number formats, records, units, details); `api_vitals::tests`; golden cases `api-vital-*` (a list, another encounter, none, text ids, one with details, zeros, deleted, another encounter, unknown) |
| AP6.56–AP6.58 | `openemr-db` live `tests/clinical_lookups/forms.rs`, `api_soap::tests` (path numbers, the checks); golden cases `api-soap-*` (lists, none, text ids, one, nulls, another encounter, unknown, creates, invalid, an array, not JSON, the created rows, an update, another encounter, invalid, dotted ids, the updated row) |
| AP6.53–AP6.55 | `openemr-db` live `tests/clinical_lookups.rs`, `api_encounters::tests` (integers, empty, taxonomy codes); golden cases `api-encounter-post*`, `api-encounter-put*`, `api-encounter-after-p*` (valid, minimal, missing, a bad or empty class, unknown and not-uuid patients, not JSON, the created rows, no user, an update, a facility, bad fields, unknown encounter, another patient's, nothing to set, the updated row) |
| AP6.50–AP6.52 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-encounter-*` with `golden/fixtures.sql` (a list, query parameters, unknown codes and missing facilities, none, not a uuid, unknown patient, one, upper case, another patient's, unknown, a bad patient); `newer` drops `provider_taxonomy`, which the recorded image predates |
| AP6.47–AP6.49 | `api_validate::tests::dates_are_real_and_written_in_full`; `api_patients::tests::values_are_stored_as_openemr_builds_its_columns`; `openemr-db` `patients::tests::the_active_status_is_settled_as_openemr_settles_it`; golden cases `api-patient-post*`, `api-patient-put*`, `api-patient-after-post` (valid, missing, invalid, types, not JSON, inactive, the created rows, an update with a death date, no fields, invalid, not a uuid, unknown uuid, reactivating the dead) |
| AP6.44–AP6.46 | `api_patients::tests` (pages, sorts, links); `openemr-db` `patients::tests` (suffixes, formatted names, each address and name once); golden cases `api-patient-*` with `golden/fixtures.sql` (the list, contains and exact searches, case, wildcards, unknown parameters, limits, offsets, `_maxresults`, sorts, negative pages, one with name history and addresses, suffixes, not a uuid, unknown uuid) |
| AP6.41–AP6.43 | `api_validate::tests::mysql_reads_the_number_text_begins_with`; golden cases `api-practitioner-post*`, `api-practitioner-put*`, `api-practitioner-after-put` (valid, missing, invalid, an unknown facility, a facility id as text with a space, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.38–AP6.40 | `api_validate::tests` (PHP's `is_numeric`, email and URL filters, Particle's messages, bodies that are not objects); golden cases `api-facility-post*`, `api-facility-put*`, `api-facility-after-put` (valid, missing, invalid, empty, not JSON, typed values and unknown fields, an update and its read back, no fields, not a uuid, unknown uuid) |
| AP6.36, AP6.37 | `openemr-db` live `tests/collation.rs`, `api_records::tests` (`site_is_set_in_place_or_last`, `an_unbound_query_answers_text`); golden cases `api-user-*` (a field, `id`, `username`, `title`, `notes`, case, unknown parameters, one in either case, not a uuid, unknown uuid) |
| AP6.34, AP6.35 | `openemr-db` live `tests/collation.rs`, golden cases `api-practitioner-*` with `golden/fixtures.sql` (the list, a field, a username or'd with the address book, `npi` empty and given, `title`, one, one without an `npi`, not a uuid, unknown uuid) |
| AP6.29–AP6.33 | `openemr-server` `api_records::tests` (`query_parameters_are_read_as_php_reads_them`, `links_drop_limit_and_offset_and_keep_count`, `an_unbound_query_answers_text`); golden cases `api-facility-*` (list, exact and case-sensitive search, empty value, numbers as text unbound, paging ignored, one by uuid in either case, not a uuid, unknown uuid) |
| AP6.28 | `tests/oauth.rs` `golden_oauth_matches_openemr`, golden cases `api-list-*` (case and accents, query ignored, equal `seq`, `null` notes, unknown list, a name outside `AP6.24`'s characters) |
| AP6.24–AP6.27 | `openemr-server` `api::tests` (`routes_resolve_in_table_order`, `the_scope_a_route_needs`, `patient_only_resources_are_patient_requests`) and `tests/oauth.rs` `api_scopes_and_acl` |
| AP6.92–AP6.97 | `api_documents::tests`, `media_type::tests`; golden cases `api-document-*` (each path form; each download and refusal, with the four stated differences; each upload, and the lists they leave); `openemr-server` live `tests/documents.rs` (the encrypted file, its mode, the bytes read back, a category that refuses, CouchDB) and `a_large_document_is_taken` (the two body limits); `openemr-db` live `a_file_openemr_encrypted_reads_and_one_written_here_reads_back` (a file and keys from OpenEMR 8.6.0) |
| AP6.98–AP6.101 | `openemr-db` live `tests/clinical_lookups/social.rs`, `api_employers::tests`; golden cases `api-employer*` (the rows, each search parameter and date prefix, each refusal, and the stated difference) |
| AP6.102–AP6.108 | golden cases `api-insurance-policy-*` (the list, its order and each search; reads; each validation message; writes and what they leave; each swap outcome, with the stated differences) |
| AP6.109–AP6.112 | `reopen::tests` (the policy in force); golden cases `api-reopen-*` (each level and each reason an encounter is not a candidate; each refusal; reopening and what it leaves); `openemr-db` live `reopening_unbills_the_charges_and_sets_the_levels_back` |
| AP6.130, AP6.131 | `openemr-server` live `tests/appointments.rs` (`days`: one day with and without a patient, an empty date, five that are not days; `visit_categories_are_those_the_user_may_write`: inactive, group and `aco_spec` categories, and group therapy turned on) and `api::tests::the_route_table_is_the_specs` |
| AP6.124–AP6.129 | `openemr-server` live `tests/auth.rs` `sign_in_session_and_sign_out` (`assert_session_api`: read with the cookie, none without, a change needs the form token, the route runs with it, the ACL still refuses a facility write, an `Authorization` header keeps the cookie out) |
| AP6.119–AP6.123 | golden cases `api-service-*` (each status, forcing, leases, the run of all that are due); `openemr-db` live `tests/background.rs` (what a run leaves on the row) |
| AP6.113–AP6.118 | golden cases `api-message-*` and `api-transaction-*` (each validation message, each write and refusal, what the writes leave in a list, with the stated differences); `openemr-db` live `tests/notes.rs` (what a message write stores) |
| AP6.139–AP6.142 | `openemr-server` live `a_saved_referral_makes_its_recipients_task`; `referral_save::tests`; OpenEMR's tasks, notices and email for the same saves probed by hand 2026-12-31, not recorded as golden cases (not probed: a referral with no recipient, a Direct address) |
| AP6.41 | `openemr-server` live `a_practitioner_write_cannot_take_a_username` |
| AP6.132, AP6.133, AP6.136 | `openemr-server` live `a_failed_write_leaves_the_database_as_it_was`; `work::tests` |
| AP6.143 | `openemr-server` live `a_nul_is_refused_and_not_a_failure` |
| AP6.144 | `openemr-server` live `tests/oauth/writes.rs` `a_number_or_date_the_database_does_not_take_is_refused` |
| AP6.137 | `openemr-server` live `an_upload_that_is_not_kept_leaves_no_file`, `an_upload_refused_at_the_commit_leaves_no_file`; `api_documents::tests`, `work::tests` |
| AP6.138 | `openemr-server` live `the_standard_api_hides_sensitive_visits` |
| AP6.134, AP6.135 | `openemr-db` live `tests/together.rs` `a_missing_uuid_is_given_once`, `two_new_patients_get_two_numbers` |
| AP6.9, AP6.21 | `openemr-server` `api::tests::the_route_table_is_the_specs`, `route_patterns_match_one_segment_per_parameter` |
| AP6.9 | `openemr-schema` `tests/api_routes.rs` `the_route_table_lists_openemrs_routes`: the table's rows, methods, paths, and ACLs equal those read from OpenEMR 8.6.0's route file, when that file is present |
