# FH7 — FHIR API

OpenEMR 8.6.0's FHIR R4 API, from
`apis/routes/_rest_routes_fhir_r4_us_core_3_1_0.inc.php` and the
controllers it names. The resource sections describe the supported
reads, searches and writes. See `FH7.24` and `FH7.25` for what the server
advertises, `FH7.207` for the list of writes, and `FH7.11` for the response
to a route still awaiting implementation.

Requirement ids are `FH7.n` (`W0`).

## Routes and access

- **FH7.1** The FHIR API is the 136 routes below, under
  `/apis/<site>/fhir`, over 35 resource types. They are checked against
  OpenEMR's route file (`openemr-schema`
  `the_fhir_route_table_lists_openemrs_routes`). A route answered by a
  controller keeps its checks there, marked "(controller)".
- **FH7.2** For a staff caller, a route's access checks are OpenEMR's
  `aclCheckCore` for the token's user (`AC4.1`), every listed check in turn;
  `section/value`, then the permissions of which any one suffices.
- **FH7.3** For a token in a patient's context, the last column says what
  happens: **its patient**, no ACL check, and only what belongs to the
  token's patient; **its own record**, as that, and any other id is refused;
  **any**, no ACL check and no patient restriction (organizations, roles,
  medications); **directory view**, the practitioner list as OpenEMR shows it
  to patients; **refused**; **ACL applies**, the staff check of `FH7.2`; and
  **no restriction**, as for everyone. **Differs from OpenEMR:** where the
  ACL applies, such a token is refused here: neither the list of every drug
  nor an export of every patient is a patient's to have.
- **FH7.4** A write OpenEMR does not implement answers `405` with an
  `OperationOutcome` of severity `error` and code `not-supported`, its
  `details.text` the route file's reason.
- **FH7.5** Of the writes, only `QuestionnaireResponse`'s take a patient's
  token, as patient app writes held for review; any other write refuses it.
  The server offers no `patient/` scope to write with (`access:AC4.162`), so
  the refusal is `401`. **Not yet:** the patient app writes, which are
  refused with the rest.

## Requests

From `AuthorizationListener`, `BearerTokenAuthorizationStrategy`,
`HttpRestRouteHandler`, `HttpRestParsedRoute` and
`HttpRestRequest::buildResourceScopeContexts`. Refusals here are the
standard API's error bodies (`AP6.5`), not `OperationOutcome`s, and carry
`Content-Type: application/json`.

- **FH7.6** A site is checked as `AP6.10` checks it. When the global
  `rest_fhir_api` is off, every FHIR path is `404` "Route not found".
  **Differs from OpenEMR**, whose dispatcher does not read it, as in
  `AP6.11`.
- **FH7.7** `/fhir/metadata`, `/fhir/.well-known/smart-configuration`, and
  `/fhir/OperationDefinition` with anything below it need no token.
- **FH7.8** Every other path needs a bearer token checked as
  `AP6.12`–`AP6.18` and `AP6.20`. Unlike the standard API (`AP6.19`), no
  `api:` scope is required, `api:fhir` included, and a staff, system or
  patient user may call.
- **FH7.9** A request takes the first route of the table whose method and
  path match, as `AP6.24` matches; none is `404` "Route not found". An
  `OPTIONS` request is answered by the server's cross-origin handling before
  this. **Differs from OpenEMR**, which answers it `404`.
- **FH7.10** It needs the scope `<context>/<resource>.<p>`: the resource the
  path's second segment, `*` for an operation with none; `<p>` the operation,
  else `r` or `s`, `c`, `u`, `d` as `AP6.26`; the context `user`, `system` or
  `patient` by the user, and `patient` when the token's scopes name the
  resource only in that context (a request in a patient's context,
  `FH7.3`). Without it, `401` "Unauthorized". Then `FH7.2`'s checks.
- **FH7.11** **Interim:** a route not yet built answers `501` "Not
  implemented" after these checks, in a patient's context as well. Each FHIR
  request is audited as `AU5.16`–`AU5.19` audit the standard API's.
  A client limited to an address book entry has the routes of `AP6.15`.

## A request in a patient's context

From `BearerTokenAuthorizationStrategy` (`populateTokenContextForRequest`,
`checkUserHasAccessToPatient`), `AuthorizationListener`, the Patient routes,
and OpenEMR's answers to a token bound to a synthetic patient.

- **FH7.26** The token's patient is, for a patient user, that patient; for a
  staff user, the `patient` of the token's stored launch context
  (`api_token.context`), and only when the token holds the scope
  `launch/patient` or `launch`, that uuid is a patient with a `pid` above 0,
  and the user still holds ACL `patients`/`demo`. A system user has none.
- **FH7.27** A request in a patient's context (`FH7.10`) without such a
  patient is `401` "Unauthorized". With one, no ACL check is made and only
  that patient's data is answered.
- **FH7.28** `GET /fhir/Patient/:uuid` answers the token's patient (the uuid
  in either case) and refuses any other, existing or not, with "patient id
  invalid"; `GET /fhir/Patient` finds only the token's patient, every search
  parameter holding as well. The other routes answer as `FH7.3`'s table and
  their own sections say.
- **FH7.29** **Differs from OpenEMR:** the refusal of another patient is
  `403`, where OpenEMR answers `500`; and an `_id` naming another patient finds
  no one, where OpenEMR replaces it with the token's patient.

## What the server says it can do

From `SMARTConfigurationController`, `Capability::SUPPORTED_CAPABILITIES` and
OpenEMR's answers. Both documents describe this server **as it behaves**, as
the sign-in discovery document does (`AC4.80`), so they name less than
OpenEMR's.

- **FH7.23** `GET /fhir/.well-known/smart-configuration` answers `issuer`,
  `jwks_uri`, `authorization_endpoint`, `token_endpoint`,
  `introspection_endpoint`, `scopes_supported` (the discovery document's),
  `response_types_supported` `["code"]`, `code_challenge_methods_supported`
  `["S256"]`, `grant_types_supported` (the discovery document's),
  `token_endpoint_auth_methods_supported` (`client_secret_basic`,
  `client_secret_post`, `private_key_jwt`) and `capabilities`:
  `launch-standalone`, `client-confidential-symmetric`,
  `client-confidential-asymmetric`, `client-public`, `context-banner`,
  `context-style`, `context-standalone-patient`, `sso-openid-connect`,
  `permission-user`, `permission-patient`, `permission-offline`, `permission-v1`, `permission-v2`
  and `authorize-post`. **Differs from OpenEMR:** `issuer` is the one in the
  ID tokens, `<base>` (`AC4.80`); OpenEMR gives the FHIR base, which does not
  match its own tokens, so an app that checks them refuses them. Not claimed
  until built: `launch-ehr`, `context-ehr-patient`,
  `context-ehr-encounter` (nothing here launches an app).
- **FH7.24** `GET /fhir/metadata` answers a `CapabilityStatement` (FHIR
  4.0.1, `application/json`): `status` `draft`, `experimental` true, the SMART
  security service with the capabilities of `FH7.23`, and the resources
  built: `Patient`, with its profiles, `read`, `search-type` and the search
  parameters of `FH7.18` and `FH7.19`; and `Encounter`, with `read`,
  `search-type` and those of `FH7.30`; `Condition`, with those of
  `FH7.38`; `AllergyIntolerance`, with those of `FH7.44`; `Immunization`, with those
  of `FH7.50`; `MedicationRequest`, with those of `FH7.55`;
  `Observation`, with those of `FH7.61`; `Practitioner`, with those of
  `FH7.73`; `Organization`, with those of `FH7.78`; `Location`, with those of
  `FH7.82`; `Procedure`, with those of `FH7.87`; `DiagnosticReport`, with those
  of `FH7.93`; `Goal`, with those of `FH7.97`; `CarePlan`, with those of `FH7.101`; and
  `CareTeam`, with those of `FH7.105`; `RelatedPerson`, with those of `FH7.109`; `Device`, with those of `FH7.114`; `Specimen`, with those of `FH7.118`; `ServiceRequest`, with those of `FH7.122`; `DocumentReference`, with those of `FH7.132`; `Coverage`, with those of `FH7.158`; `Appointment`, with those of `FH7.162`; `Provenance`, with those of `FH7.166`; `Medication`, with those of `FH7.169`; `MedicationDispense`, with those of `FH7.172`; `PractitionerRole`, with those of `FH7.175`; `Person`, with those of `FH7.178`; `Group`, with those of `FH7.181`; `Task`, with those of `FH7.184`; `Media`, with those of `FH7.187`; `Questionnaire`, with those of `FH7.190`; `QuestionnaireResponse`, with those of `FH7.193`; `ValueSet`, with those of `FH7.196`; and each with every search parameter its section has built since, `_lastUpdated` among them where `FH7.312`–`FH7.317` take it, and with `create` and `update` where those are built. **Differs from OpenEMR**, whose
  statement claims 35 resources, the US Core server and Bulk Data statements
  it `instantiates`, and `status` `active`. The Bulk Data statement and the
  export operations are named here only while `FH7.332` has them on.
- **FH7.25** A resource, interaction or search parameter MUST NOT be named
  there before it is built.

## Patient

From `FhirPatientRestController::getOne`, `FhirPatientService::parseOpenEMRRecord`
and `UtilsService`. The patient read is the standard API's record
(`AP6.45`), so what that derives holds here too: a suffix from the end of
the surname when the column is empty, and each address and previous name
once, where OpenEMR differs (`AP6.45`).

- **FH7.12** `GET /fhir/Patient/:uuid` answers `200` with the `Patient`
  resource. No patient with that uuid is `404` with the body `[]`; an id
  that is not a uuid is `400` `{"validationErrors": {"_id": "The search field
  argument was invalid, improperly formatted, or could not be parsed.  Inner
  message: UUID columns must be a valid UUID string"}}`.
- **FH7.13** The resource holds: `id`; `meta` with `versionId` "1",
  `lastUpdated` from `last_updated`, and the three US Core patient profiles;
  `active`; a generated narrative of first and last name; the `official`
  name and an `old` one for each previous name (without its prefix, which
  OpenEMR looks for under a name no record has); each address that has a
  line, city, district, state, postal code or country, `old` once it has
  ended; phones and emails; `birthDate`; `gender`; `deceasedDateTime` or
  `deceasedBoolean` false; the social security and patient numbers as
  identifiers; the language, or data-absent `unknown`; and the provider with
  an NPI as `generalPractitioner`. A member with no value is left out.
- **FH7.14** The US Core extensions come from OpenEMR's lists: birth sex,
  race, sex and interpreter needed always; ethnicity, gender identity and
  tribal affiliation only when the patient has a value. A value its list does
  not know is the unknown code of that extension; a declined race is
  `ASKU`.
- **FH7.15** Times are the stored local time with the database session's
  offset written after it, as OpenEMR appends its own; addresses' carry
  milliseconds. Titles are not translated. **Differs from OpenEMR**, which
  translates race and language names into the session's language, English for
  an API request unless the site sets otherwise.
- **FH7.16** The narrative escapes `&`, `<` and `>` in the names. **Differs from
  OpenEMR**, which puts them into the XHTML as they are, so that a name can
  write markup into the document a viewer shows (the golden case
  `api-fhir-patient-unknown-values` leaves `text.div` out of the comparison
  for this).

## Patient search

From `FhirPatientRestController::getAll`, `FhirPatientService`'s search
parameters, `FhirServiceBase::getAll` and `FhirResourcesService::createBundle`,
and OpenEMR's answers.

- **FH7.17** `GET /fhir/Patient` answers `200` with a `Bundle` of type
  `collection`: `meta.lastUpdated` the local time without offset, `total` the
  number of entries, a `self` link to the path without its query, and an
  entry per patient (`fullUrl`, then the `Patient` of `FH7.13`), in uuid
  order; no `entry` member when none is found.
- **FH7.18** Parameters all hold together; a parameter's comma-separated
  values are alternatives; a value that is empty is not a parameter. `name`
  searches `patient_data.fname`, `mname`, `lname` and `title`, `family` the
  last name and `given` the first and middle. A value matches the start of
  one, or anywhere for `:contains`, under `openemr_ci` (`SC2.23`). The
  characters `%`, `_` and backslash are literal. `:exact` compares the whole
  value byte for byte. Another name modifier is ignored. `_id` is the uuid.
  `identifier` compares `ss` and `pubpid`, and `gender` compares `sex`, by
  whole-value equality under `openemr_ci`, ignoring a system before `|`.
- **FH7.19** `birthdate` is a year, month or day, with an optional prefix:
  `eq` (the default) and `ne` inside and outside that period, `gt` and `sa`
  after it, `lt` and `eb` before it, `ge` and `le` from its start and to its
  end. A patient with no birth date is not found. A date that does not exist
  finds no one; text that is not a date is `400` with an `OperationOutcome`
  (`error`, `invalid`, diagnostics "Search parameter 'birthdate' must be a
  FHIR date or dateTime, such as 2020-01-31 or 2020-01-31T13:45:00Z.").
- **FH7.20** `_count`, when a whole number above 0, is the most patients
  returned, and only then does `_offset` skip that many patients. Any
  parameter OpenEMR does not know finds no one. **Differs from OpenEMR:**
  with a name search its later pages can repeat a patient and leave another
  out.
- **FH7.21** **Differs from OpenEMR:** a parameter given twice holds both
  times, as FHIR requires; OpenEMR keeps the last, so that
  `birthdate=ge1975&birthdate=le1980` also returns those born before 1975.
- **FH7.312** `_lastUpdated` is when the record last changed, as
  `DateSearchField` reads a date-time: a year, month, day, minute, second or
  fraction of a second, with the prefixes of `FH7.19`, is the period from its
  first to its last instant (to the millisecond); a part out of range is
  brought within it, the year 0 to 1; a value naming a zone (`Z`, `+05:00`,
  at most 15:59 from UTC) is moved to the server's time, one naming none is
  in it. A patient never changed is not
  found. Text that is not a date-time is `400` as `FH7.19`, naming
  `_lastUpdated`; the `ap` prefix and modifiers are `501`.
- **FH7.319** `email` searches `email` and `email_direct`, `phone` searches
  `phone_home`, `phone_biz` and `phone_cell`, and `telecom` searches all five
  as `identifier` does (`FH7.18`). `address` searches `patient_data.street`,
  `street_line_2`, `postal_code`, `city` and `state`, and `addresses.line1`,
  `line2`, `zip`, `city`, `state` and `district` as `name` does (`FH7.18`).
  `address-city`, `address-postalcode` and `address-state` search only the
  corresponding parts. As in `FhirPatientService` and `PatientService::search`,
  all address conditions must hold on one row of the left join to active
  additional addresses. Each condition can match a patient column or that
  row's additional address. A patient with no active additional address
  keeps the patient columns. Compare `contact.foreign_table_name` to
  `patient_data` and `contact_address.status` to `A` under `openemr_ci`
  (`SC2.23`) when searching and returning the addresses.
  **Differs from OpenEMR:** an
  empty value is passed over, as for the other parameters.
- **FH7.320** `active` is `true` or `false`, the stored 1 or 0, with `:exact`
  or no modifier; any other value or modifier finds no one, as
  `FhirPatientService` refuses them. `generalPractitioner` (`Practitioner/`
  and a uuid, or the uuid) finds the patients whose provider is that user with
  an NPI. **Differs from OpenEMR**, which compares the reference with the
  stored uuid's bytes and so finds no one.
- **FH7.321** `:missing` takes one value, `true` or `false`, as
  `SearchFieldStatementResolver` does: `true` finds the patients with every
  column of the parameter empty (null, blank or spaces), and `false` those
  with one that has a value. For address parameters the test applies to
  the same joined row as the other address conditions (`FH7.319`).
  Any other value, or more than one, finds no one, as do `birthdate`,
  `_lastUpdated` and `generalPractitioner` either way, **as OpenEMR does**.
- **FH7.22** **Not yet:** other modifiers of `_id`, `identifier`, `gender`,
  `email`, `phone`, `telecom`, `birthdate` and `_lastUpdated`, the `ap` prefix
  and a time of day in `birthdate`. A search that uses one answers `501`,
  rather than a result that ignores it. `_sort` as `FH7.318`, `:missing` as
  `FH7.321`.

## Patient writes

From the routes `POST /fhir/Patient` and `PUT /fhir/Patient/:uuid`,
`RestControllerHelper::parseJsonRequestBody`, `FhirValidationService`,
`FhirPatientRestController`, `FhirPatientSerializer` and
`FhirPatientService` (`parseFhirResource`, `insert`, `update`). The
caller needs the route's scope and ACL first (`FH7.2`, rows 77 and 78); the
body is read only then.

- **FH7.200** The body: one larger than 2 MiB (2,097,152 bytes, by its
  `Content-Length` or as read) is `413` with an `OperationOutcome` of
  severity `error`, code `too-costly` and the text "Request body too
  large"; an empty one is `400`, code `invalid`, "Request body is empty or
  could not be read"; one that is not JSON is `400`, code `invalid`,
  "Invalid JSON: " and PHP's reason ("Syntax error", "Malformed UTF-8
  characters, possibly incorrectly encoded", "Control character error,
  possibly incorrectly encoded", "Single unpaired UTF-16 surrogate in unicode
  escape", or "Maximum stack depth exceeded" from 512 levels of nesting);
  and JSON that is neither an object nor an array is `400`, code
  `invalid`, "Request body must be a JSON object".
- **FH7.201** Then the resource, each refusal a `400` `OperationOutcome`
  of code `invalid`: no `resourceType`, or one that is not text or is
  empty, is "resourceType Not Found" (an array has none); one that is not a
  capital letter and letters and digits is "Invalid resourceType"; one that
  names no FHIR R4 domain resource is "Unsupported resourceType". A member
  `identifier`, `name`, `telecom`, `address`, `photo`, `contact`,
  `communication`, `generalPractitioner`, `link`, `contained`,
  `extension` or `modifierExtension` that is set and not a list (or
  object) is "Invalid FHIR resource", severity `fatal`; and a member
  `Patient` does not have is "Invalid content <member> Found", the first
  such member. The members it has are `id`, `meta`, `implicitRules`,
  `language`, `text`, `contained`, `extension`, `modifierExtension`,
  `identifier`, `active`, `name`, `telecom`, `gender`, `birthDate`,
  `deceasedBoolean`, `deceasedDateTime`, `address`, `maritalStatus`,
  `multipleBirthBoolean`, `multipleBirthInteger`, `photo`, `contact`,
  `communication`, `generalPractitioner`, `managingOrganization` and
  `link`.
- **FH7.202** **Differs from OpenEMR:** a `resourceType` naming another
  resource is "Unsupported resourceType"; OpenEMR checks the body's members
  against that resource and then makes a patient of it.
- **FH7.203** The patient's fields, from the resource:
  - the name marked `use` `official`, the first such, gives `lname` (its
    `family`), `fname` and `mname` (its first two `given`) and
    `title` (its first `prefix`); with no official name they are empty,
    so the patient is refused for want of a name; with no `name` at all
    they are not set;
  - `active` true or false gives `active` 1 or 0, any other value
    nothing;
  - `deceasedDateTime`, a date or a date and time with seconds and an
    offset (`Z` or `±hh:mm`, a fraction cut to microseconds), gives
    `deceased_date` in the server's time zone, a date at midnight; a year,
    or a year and month, gives nothing; any other text is `400`
    `{"validationErrors": {"deceasedDateTime": "deceasedDateTime is not a
    valid date"}}`; with none, `deceasedBoolean` false clears
    `deceased_date`;
  - of the addresses, the last with a `period` and no end; else, when the
    first has an end, the one ending last; else the first, gives `street`
    (its lines joined by a line feed), `postal_code`, `city` and `state`.
    An end that is a year, or a year and month, is its first day; one that
    is no date is no end. **Differs from OpenEMR**, where an address that
    ended later than the first replaces one with no end, and `strtotime`
    takes a year for a time of today;
  - each `telecom`: an email gives `email`, or `email_direct` when its
    `use` is `mobile`; a phone gives `phone_home`, `phone_cell` or
    `phone_biz` by its `use` (`home`, `mobile`, `work`), any other
    `use` nothing; a later one wins;
  - each identifier coded `SS` gives `ss`, and `PT` gives `pubpid`;
  - `birthDate` gives `DOB` and `gender` gives `sex`, as text, always
    (empty when absent).

  Values that are not text are taken as PHP makes them text.
- **FH7.204** `POST /fhir/Patient` creates the patient as the standard API
  does (`AP6.47`, `AP6.48`, the same checks and messages) and answers
  `201` with `{"pid": …, "uuid": …}`; a refusal is `400`
  `{"validationErrors": …}`. `PUT /fhir/Patient/:uuid` updates it as
  `AP6.49` does, the uuid checked the same way, and answers `200` with the
  patient as `GET /fhir/Patient/:uuid` reads it (`FH7.12`).
- **FH7.205** What OpenEMR fails on is `500` with `{"error": "An error
  occurred", "message": …, "code": 0}`, the message PHP's:
  - any `extension` in the list: "Call to a member function getUrl() on"
    and the item's PHP type (`array`, `string`, `int`, `float`,
    `bool`, `null`);
  - a `generalPractitioner` item that is not `null`, or an address whose
    `period` is set but empty: the `TypeError` of
    `UtilsService::parseReference` or `getPeriodTimestamps`;
  - an identifier coding whose identifier's `value` is not text: "Call to a
    member function getValue() on" and its type; a `type` that is text:
    "Cannot unset string offsets"; any other non-list `type`: "Cannot unset
    offset in a non-array variable";
  - a `name`, `telecom`, `address` or identifier item, or a coding, that
    is not a list: "$data expected to be array of values, saw "…""; a name's
    `given`, `prefix` or `suffix`, or an address's `line`, that is set
    and not a list: ""given" must be array of objects or null, string
    seen." (its member and PHP's `gettype`).
- **FH7.206** **Differs from OpenEMR:** the `TypeError` messages end before
  ", called in", where OpenEMR's go on to name the file and line on the
  server. So a `generalPractitioner` reference never reaches a patient
  here, as it never does in OpenEMR.
- **FH7.207** **Not yet:** the FHIR writes other than `Patient`'s,
  `Practitioner`'s (`FH7.208`–`FH7.212`), `Organization`'s (`FH7.213`–`FH7.217`),
  `Condition`'s (`FH7.218`–`FH7.224`), the `AllergyIntolerance` create
  (`FH7.225`–`FH7.228`), `Immunization`'s (`FH7.229`–`FH7.234`), `Goal`'s
  (`FH7.235`–`FH7.239`), `CarePlan`'s (`FH7.240`–`FH7.244`), `CareTeam`'s
  (`FH7.245`–`FH7.249`), `PractitionerRole`'s (`FH7.250`–`FH7.253`),
  `Person`'s (`FH7.254`–`FH7.257`), `Medication`'s (`FH7.258`–`FH7.261`),
  `Device`'s (`FH7.262`–`FH7.265`), `RelatedPerson`'s (`FH7.266`–`FH7.270`)
  the `Appointment` create (`FH7.271`–`FH7.274`), `Coverage`'s
  (`FH7.275`–`FH7.279`), `ServiceRequest`'s (`FH7.280`–`FH7.285`) and
  `Encounter`'s (`FH7.287`–`FH7.290`), `Observation`'s (`FH7.291`–`FH7.296`),
  `MedicationRequest`'s (`FH7.297`–`FH7.300`), `Task`'s (`FH7.301`–`FH7.306`),
  and those OpenEMR declines (`FH7.286`), answer `501`.

## Whose patient a write may touch

From `FhirGenericRestController` (`patientWrite`,
`enforcePatientCompartment`), read at 8.6.0. The refusals are `403`
`OperationOutcome` `forbidden`. They hold for the built writes of
`AllergyIntolerance`, `Appointment`, `CarePlan`, `CareTeam`, `Condition`,
`Coverage`, `Device`, `Encounter`, `Goal`, `Immunization`,
`MedicationRequest`, `Observation`, `RelatedPerson`, `ServiceRequest` and
`Task`, and `FH7.346` for `Medication`, `Person` and `PractitionerRole` too.

- **FH7.346** A write in a patient's context (`FH7.10`) is refused: "FHIR
  write endpoints do not accept patient-context tokens". No `patient/` scope
  to write can be granted, so such a request is `401` before this.
- **FH7.347** When the token is bound to a patient (`FH7.26`) but its scope is
  the user's, as an application launched from a chart has it, the body MUST
  name that patient, the uuid in either case, in the member the resource's
  patient is read from: `patient` of `AllergyIntolerance`, `Device`,
  `Immunization` and `RelatedPerson`, `beneficiary` of `Coverage`, `for` of
  `Task`, a `participant` of `Appointment`, else `subject`. It MUST name no
  other in `subject`, `patient`, `beneficiary`, `for`, or a `participant`'s
  `actor`, `member` or `individual`. References are read as the writes read
  them (`FH7.219`), and one with a `Patient` part that they would not resolve,
  such as another server's, counts as another patient. Else: "Request body
  must name the token-bound patient for this resource" when it does not name
  the patient there, or "Patient reference in request body does not match the
  token-bound patient" when it names another. This is checked once the body is
  read as JSON and before its other checks. So a `PUT` that names the bound
  patient changes no record of another's: each update compares the record's
  patient with the body's, and a device's (`FH7.265`), whose update does not,
  is `404` `[]` when it is another's.
- **FH7.351** **Differs from OpenEMR:** when the launch context of such a token
  names a patient that `FH7.26` does not accept, because the record is gone or
  the user may no longer see patients, a write of a resource `FH7.347` limits
  is `403` "The token's patient can't be reached". OpenEMR then sets no
  limit (`BearerTokenAuthorizationStrategy::populateTokenContextForRequest`,
  `enforcePatientCompartment`), so the application could write for any patient.
  A token whose context names no patient has the user's own rights, as there.

## Practitioner writes

From the routes `POST /fhir/Practitioner` and `PUT /fhir/Practitioner/:uuid`
(the latter calls `FhirPractitionerRestController::patch`),
`FhirPractitionerSerializer` and `FhirPractitionerService`. The body is read
and refused as `FH7.200` says, after the scope and the `admin/users` ACL.

- **FH7.208** The resource is checked as `FH7.201` says, its type
  `Practitioner` (`FH7.202` applies), its members `id`, `meta`,
  `implicitRules`, `language`, `text`, `contained`, `extension`,
  `modifierExtension`, `identifier`, `active`, `name`, `telecom`,
  `address`, `gender`, `birthDate`, `photo`, `qualification` and
  `communication`, the lists among them `identifier`, `name`, `telecom`,
  `address`, `photo`, `qualification`, `communication`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.209** The practitioner's fields: the official name as `FH7.203`
  says, without a title; of the addresses, the last with no end to its
  period (an address with no period has none), else, when the first has an
  end, the one ending last, an end being read, and OpenEMR differed from, as
  `FH7.203` says, giving `street`, `zip`, `city` and `state`;
  an email gives `email` whatever its `use`, and a phone `phone`,
  `phonecell` or `phonew1` by its `use` (`home`, `mobile`, `work`);
  and an identifier of the system `http://hl7.org/fhir/sid/us-npi` gives
  `npi`. Nothing else is taken: not `active`, `gender`, `birthDate` nor
  any extension.
- **FH7.210** What OpenEMR fails on is a `500` as `FH7.205` says: a
  `telecom`, `address`, `identifier` or `name` item that is not a list,
  a name's `given`, `prefix` or `suffix` or an address's `line` that is
  not a list, and an address `period` set but empty, its message ending as
  `FH7.206` says.
- **FH7.211** `POST` creates the practitioner as `AP6.41` and `AP6.42`
  do, with the user name OpenEMR makes, the last and first names followed by
  PHP's `uniqid`, and answers `201` with `{"id": …, "uuid": …}`; `PUT`
  updates it as `AP6.43` does and answers `200` with the practitioner as
  `GET /fhir/Practitioner/:uuid` reads it (`FH7.73`). A refusal is `400`
  `{"validationErrors": …}`.
- **FH7.212** **Differs from OpenEMR:** a `PUT` that gives nothing to change
  is `400` `{"validationErrors": "Invalid Data"}`, as `AP6.43` answers;
  OpenEMR builds an `UPDATE` with no columns and answers `200` with the
  database's error, its query and the server's file paths.

## Organization writes

From the routes `POST /fhir/Organization` and `PUT /fhir/Organization/:uuid`
(the latter calls `FhirOrganizationRestController::patch`), both for
`admin/super`; `FhirOrganizationSerializer`, `FhirOrganizationService` and
`FhirOrganizationFacilityService`. The body is read and refused as
`FH7.200` says.

- **FH7.213** The resource is checked as `FH7.201` says, its type
  `Organization` (`FH7.202` applies), its members `id`, `meta`,
  `implicitRules`, `language`, `text`, `contained`, `extension`,
  `modifierExtension`, `identifier`, `active`, `type`, `name`, `alias`,
  `telecom`, `address`, `partOf`, `contact` and `endpoint`, the lists
  among them `identifier`, `type`, `alias`, `telecom`, `address`,
  `contact`, `endpoint`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.214** A `POST` whose `type` has a coding of the code `Ins` (in any
  case) makes an insurer; any other makes a facility, of these fields: `name`;
  the address chosen as `FH7.209` says, giving `street`, `postal_code`,
  `city` and `state`; each `telecom` whose system is `phone`, `email` or
  `fax`, under that name; and the identifiers of the systems
  `http://hl7.org/fhir/sid/us-npi` (`facility_npi`) and
  `urn:oid:2.16.840.1.113883.4.7` (`domain_identifier`). A `type` item
  that is not a list is a `500`, "Call to a member function getCoding() on"
  and its PHP type.
- **FH7.215** What else OpenEMR fails on is a `500` as `FH7.210` says, for
  the `telecom`, `address` and `identifier` items.
- **FH7.216** `POST` creates the facility as `AP6.38` and `AP6.39` do and
  answers `201` with `{"id": …, "uuid": …}`. `PUT` finds what the uuid
  names, whatever the body's type: no organization (or no uuid) is `400`
  `{"validationErrors": {"_id": "Invalid fhir resource id"}}`; a facility is
  updated as `AP6.40` does and answered `200` as
  `GET /fhir/Organization/:uuid` reads it (`FH7.78`). A refusal is `400`
  `{"validationErrors": …}`.
- **FH7.217** **Not yet:** making an insurer, and updating an organization that
  is not a facility (an insurer, a procedure provider, an address book
  entry): `501`.

## Condition writes

From the routes `POST /fhir/Condition` (ACL `patients/med` `write` or
`addonly`) and `PUT /fhir/Condition/:uuid` (`write`), each then
`patients/med`; `FhirGenericRestController`, `FhirValidationService`,
`FhirConditionService::parseFhirResource`, `FhirPayloadReader`,
`FhirDateTimeParser` and `ConditionService`. The body is read and refused
as `FH7.200` says.

- **FH7.218** The resource is checked as `FH7.201` says, its members `id`,
  `meta`, `implicitRules`, `language`, `text`, `contained`,
  `extension`, `modifierExtension`, `identifier`, `clinicalStatus`,
  `verificationStatus`, `category`, `severity`, `code`, `bodySite`,
  `subject`, `encounter`, the five `onset[x]` and five `abatement[x]`,
  `recordedDate`, `recorder`, `asserter`, `stage`, `evidence` and
  `note`, the lists among them `identifier`, `category`, `bodySite`,
  `stage`, `evidence`, `note`, `contained`, `extension` and
  `modifierExtension`. Another type R4 defines is `400` "resourceType must
  be Condition"; a type R4 does not define, "Unsupported resourceType".
  **Differs from OpenEMR:** OpenEMR first checks a body of another type
  against that type's members, so it may name an unknown member instead.
- **FH7.219** The record: the first category's first coding's code as
  `subtype`; the patient `subject` names (`Patient/` and a uuid, the same
  under this server's FHIR address, ignoring a query or fragment, as
  `UtilsService::parseReferenceString`), else none; from `code`, each
  coding's code (text, number or `true`) in its OpenEMR form, the type of
  its system then a colon unless it already holds one colon, joined by `;`
  as `diagnosis`, and the first `display`, else `code.text`, as `title`;
  `clinicalStatus` `resolved` as outcome 1, any other as 0, and
  `recurrence` also as occurrence 2; `verificationStatus`'s code; the
  `onsetDateTime` and `abatementDateTime` as `begdate` and `enddate`; and
  each note's text, joined by an empty line, as `comments`.
- **FH7.220** A date is a full FHIR date, or a date and time with an
  offset, its date taken where the server is; one that is not text, not
  such a date, before the year 1000 or not in the calendar is `400`
  `OperationOutcome` `invalid` "Invalid FHIR resource: see server logs
  for details (incident …)", the incident twelve random hexadecimal digits.
- **FH7.221** `POST` checks the record as `AP6.66` does (`title` 2 to 255
  characters, `begdate` required, `puuid` a patient) and refuses with `400`
  `{"validationErrors": …}`; else it adds the medical problem, active and
  dated now, and answers `201` `{"id": …, "uuid": …}`.
- **FH7.222** `PUT` refuses, with `400`: a body `id` that is not the
  path's (`OperationOutcome` "id in URL must match id in resource body");
  no patient (`{"validationErrors": {"subject": "Condition.subject is
  required and must reference a known patient"}}`) or an unknown one
  ("Patient reference could not be resolved: " and the uuid); the record
  checked as `AP6.67` does; and a uuid that is not that patient's medical
  problem (`{"uuid": "Condition not found"}`).
- **FH7.223** `PUT` then sets what the record holds and answers `200` with
  the problem as a problem list item (`FH7.37`), its asserted and recorded
  date when it was entered. If the owner lookup matches but the exact
  read back finds no row (`AP6.67`), answer `404` with `[]`. **Differs from
  OpenEMR:** roll back the failed write under `AP6.132`. PHP keeps the
  update despite the error response.
- **FH7.224** **Differs from OpenEMR:** a `PUT` that gives nothing to
  change is `500` `OperationOutcome` `exception` "The resource could not
  be updated: see server logs for details (incident …)", as OpenEMR's
  controller answers a failed query; OpenEMR's query fails as `FH7.212`
  says and answers `200` with the error.

## AllergyIntolerance writes

From the route `POST /fhir/AllergyIntolerance` (ACL `patients/med` `write`
or `addonly`, then `patients/med`); `FhirGenericRestController`,
`FhirAllergyIntoleranceService::parseFhirResource`,
`PractitionerAttributionPolicy` and `AllergyIntoleranceService::insert`.
The body is read and refused as `FH7.200` says.

- **FH7.225** The resource is checked as `FH7.218` says, its type
  `AllergyIntolerance`, its members those of `FH7.218` up to
  `modifierExtension`, then `identifier`, `clinicalStatus`,
  `verificationStatus`, `type`, `category`, `criticality`, `code`,
  `patient`, `encounter`, the five `onset[x]`, `recordedDate`,
  `recorder`, `asserter`, `lastOccurrence`, `note` and `reaction`, the
  lists among them `identifier`, `category`, `note`, `reaction`,
  `contained`, `extension` and `modifierExtension`.
- **FH7.226** The record: the patient `patient` names and the `code`
  (`diagnosis` and `title`) as `FH7.219` reads them, the title else the
  narrative `text.div` without its tags; `clinicalStatus` `resolved` as
  outcome 1, any other as 0, and any but `active` ends the allergy today,
  where `active` leaves no end; `criticality` `low` as `mild`, `high` as
  `severe`, any other as `unassigned`; `verificationStatus`'s code; the
  `onsetDateTime` as `FH7.220` reads it, with its time, as `begdate`; the
  first note's text as `comments`; and the codes of the first reaction's
  first manifestation, in their OpenEMR form joined by `;`, as `reaction`.
- **FH7.227** A `recorder` that names a `Practitioner` gives that user's
  username as `user`. One whose uuid is not a uuid or names no user, or
  that names another user when the caller lacks `admin/users`, is `400`
  as `FH7.220` says. A reference to anything else is ignored.
- **FH7.228** The record is checked as `AP6.70` does and refused with `400`
  `{"validationErrors": …}`; so, as in OpenEMR, an onset (stored with its
  time) is always refused, "begdate must be a valid date". Else the allergy
  is added, active and dated now, and answered `201` `{"id": …, "uuid": …}`.
  **Not yet:** `PUT /fhir/AllergyIntolerance/:uuid`, which meets the
  allergy update `AP6.70` answers with `500`: `501`.

## Immunization writes

From the routes `POST /fhir/Immunization` (ACL `patients/med` `write` or
`addonly`) and `PUT /fhir/Immunization/:uuid` (`write`), each then
`patients/med`; `FhirGenericRestController`,
`FhirImmunizationService::parseFhirResource`, `DoseUnit`,
`ImmunizationValidator` and `ImmunizationService`. The body is read and
refused as `FH7.200` says.

- **FH7.229** The resource is checked as `FH7.218` says, its type
  `Immunization`, its members those of `FH7.218` up to `modifierExtension`,
  then `identifier`, `status`, `statusReason`, `vaccineCode`, `patient`,
  `encounter`, `occurrenceDateTime`, `occurrenceString`, `recorded`,
  `primarySource`, `reportOrigin`, `location`, `manufacturer`,
  `lotNumber`, `expirationDate`, `site`, `route`, `doseQuantity`,
  `performer`, `note`, `reasonCode`, `reasonReference`, `isSubpotent`,
  `subpotentReason`, `education`, `programEligibility`, `fundingSource`,
  `reaction` and `protocolApplied`, the lists among them `identifier`,
  `performer`, `note`, `reasonCode`, `reasonReference`, `subpotentReason`,
  `education`, `programEligibility`, `reaction`, `protocolApplied`,
  `contained`, `extension` and `modifierExtension`.
- **FH7.230** The record: the patient's `pid` as `patient_id` (a patient
  that does not exist gives none); the first `vaccineCode` coding's code as
  `cvx_code`; `occurrenceDateTime` and `expirationDate` as dates
  (`FH7.220`); `status` `completed` (`Completed`, not in error),
  `entered-in-error` (in error) or `not-done` (`Refused`, not in error);
  `statusReason`'s and `site`'s first codes as `refusal_reason` and
  `administration_site`; `lotNumber`; a `doseQuantity.value` that is a
  number and not 0; the first note's text; the first `performer` whose actor
  names a `Practitioner` by uuid, as `FH7.227` allows it, as
  `administered_by_id`; the encounter's number; `recorded` with its time as
  `create_date`; and `primarySource`, true as `new_immunization_record` and
  false as `other_provider`.
- **FH7.231** A dose unit (the code, else the unit's text) is the first active
  `drug_units` entry (`list_id` compared under `openemr_ci`, `SC2.23`, with a
  non-empty PHP-trimmed title, ordered by `seq`, `list_id` and `option_id`)
  whose title is the code (byte-exact) or whose UCUM code (as `FH7.68` knows
  them) is; a code of a system other than UCUM matches none; a unit by name
  matches the PHP-trimmed title ASCII case-insensitively (`strcasecmp`) or its
  UCUM code exactly, as `DoseUnit::optionFor` does. A unit that matches none is `400`
  `{"validationErrors": {"doseQuantity": "Immunization.doseQuantity unit
  \"…\" names no unit in the Drug Units list; send one of its units as a
  UCUM code (mL, ug, g) or by name with no code"}}`, the system named after
  a code of another.
- **FH7.232** `POST` refuses an empty record (`{"data": "Invalid Data"}`),
  then checks it as `ImmunizationValidator` does (`patient_id` and
  `cvx_code`, of 1 to 4 digits, and `administered_date` required; a lot
  number of letters, digits, spaces and `.-_/`; a dose from 0 to 50), then
  refuses an encounter of another patient (`{"encounter": "Encounter
  reference does not belong to this patient"}`), each `400`; else it adds
  the immunization and answers `201` `{"id": …, "uuid": …}`. A `recorded`
  time names `create_date` twice in OpenEMR's insert, which fails: `500`
  `OperationOutcome` "An internal error occurred (incident …)". **Differs
  from OpenEMR:** OpenEMR prints the SQL error before that outcome; and
  where OpenEMR stores a zero `update_date`, this server stores when the
  row was made.
- **FH7.233** `PUT` refuses, with `400`: a body `id` that is not the
  path's (`FH7.222`); no known patient (`{"patient": "Immunization.patient
  is required and must reference a known patient"}`); the record checked as
  `FH7.232` with each field optional and the uuid named `Immunization
  UUID`; an immunization of another patient (`{"uuid": "Immunization not
  found"}`); an encounter of another patient; and nothing to change
  (`{"data": "No updatable Immunization fields were supplied"}`).
- **FH7.234** `PUT` then sets what the record holds and answers `200` with
  the immunization as `GET /fhir/Immunization/:uuid` reads it (`FH7.50`).

## Goal writes

From the routes `POST /fhir/Goal` and `PUT /fhir/Goal/:uuid` (ACL
`admin/super`, twice); `FhirGenericRestController`, `FhirGoalService` and
`CarePlanService` of type `goal`. A goal is a care plan form's rows
(`FH7.97`), its id the encounter's uuid, `-SK-` and the form's id. The body is
read and refused as `FH7.200` says.

- **FH7.235** The resource is checked as `FH7.218` says, its type `Goal`, its
  members those of `FH7.218` up to `modifierExtension`, then `identifier`,
  `lifecycleStatus`, `achievementStatus`, `category`, `priority`,
  `description`, `subject`, `startDate`, `startCodeableConcept`, `target`,
  `statusDate`, `statusReason`, `expressedBy`, `addresses`, `note`,
  `outcomeCode` and `outcomeReference`, the lists among them `identifier`,
  `category`, `target`, `addresses`, `note`, `outcomeCode`,
  `outcomeReference`, `contained`, `extension` and `modifierExtension`.
- **FH7.236** The row: `lifecycleStatus` (required, `400` `{"validationErrors":
  {"lifecycleStatus": "Goal.lifecycleStatus is required (FHIR R4 1..1)"}}`)
  as `plan_status`; `description.text` as description and code text; the
  first coding's code in its OpenEMR form (`FH7.219`), refused when it has
  no system or one OpenEMR does not know ("Goal.description.coding carries
  no system OpenEMR recognises, so the code cannot be stored without
  misattributing it"); its display as code text when there is no text; a
  description with none of these refused ("Goal.description is required
  (FHIR R4 1..1)"); `startDate` and the first target's `dueDate` as dates
  (`FH7.220`, where a year or a month is its first day). The patient is
  `subject`'s and the encounter that of the first extension
  `encounter-associatedEncounter`.
- **FH7.237** `POST` refuses, with `400` `{"validationErrors": …}`: no patient
  (`{"subject": "FHIR Goal requires a Patient reference"}`) or an unknown one;
  no encounter, one that is unknown or whose visit is deleted, and one of
  another patient (`encounter`). Else it files a `Care Plan Form` in the
  encounter, its id the next of `sequences`, under the caller and their
  group, with the row, and answers `201` `{"pid": …, "encounter": …,
  "form_id": …, "uuid": …}`. As in
  `EncounterService::getActiveEncounterByUuid`, any deleted form for the
  same encounter and patient whose directory matches `newpatient` under
  `openemr_ci` (`SC2.23`) rules out the encounter, even alongside a live
  one. A missing visit form alone does not. This applies to both writes
  here and in `FH7.242`–`FH7.243`, `FH7.295`–`FH7.296`, `FH7.299`–`FH7.300`
  and to `POST` in `FH7.282`.
- **FH7.238** `PUT` refuses, with `400`: an id that names no encounter and
  form (`{"uuid": "Invalid Goal id; expected encounter-uuid + \"-SK-\" +
  form-id"}`; the older `_` separator is read too); an encounter not found
  (`{"uuid": "Encounter not found for given Goal id"}`); no or an unknown
  patient; no goal form there (`{"uuid": "Care plan form not found for given
  encounter and form id"}`); and another patient's
  (`{"subject": "Care plan does not belong to the referenced patient"}`).
  Else the form's rows are replaced by the one. As in
  `CarePlanService::replace`, match the form directory and line type as
  in `FH7.97`, including when deleting the old lines. **Differs from
  OpenEMR** in checking the encounter's patient too. Refuse a conflicting
  owner as another patient's form, so that a malformed link cannot
  authorize an update. These rules apply to `FH7.243` as well.
- **FH7.239** `PUT` answers `200` with the goal OpenEMR makes of the
  form's id alone: `lifecycleStatus` `active`, the category
  `physiological`, and a subject missing as `unknown`; `GET` reads the
  goal as changed.

## CarePlan writes

From the routes `POST /fhir/CarePlan` (ACL `patients/med` `write` or
`addonly`) and `PUT /fhir/CarePlan/:uuid` (`write`), each then
`patients/med`; `FhirGenericRestController`, `FhirCarePlanService` and
`CarePlanService` of type `plan_of_care`. A care plan is a care plan form's
lines (`FH7.101`), filed and replaced as `FH7.237` and `FH7.238` say for
goals. The body is read and refused as `FH7.200` says.

- **FH7.240** The resource is checked as `FH7.218` says, its type
  `CarePlan`, its members those of `FH7.218` up to `modifierExtension`,
  then `identifier`, `instantiatesCanonical`, `instantiatesUri`, `basedOn`,
  `replaces`, `partOf`, `status`, `intent`, `category`, `title`,
  `description`, `subject`, `encounter`, `period`, `created`, `author`,
  `contributor`, `careTeam`, `addresses`, `supportingInfo`, `goal`,
  `activity`, `note` and `reasonCode`, the lists among them `identifier`,
  `instantiatesCanonical`, `instantiatesUri`, `basedOn`, `replaces`,
  `partOf`, `category`, `contributor`, `careTeam`, `addresses`,
  `supportingInfo`, `goal`, `activity`, `note`, `reasonCode`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.241** The lines: one for each `activity` with a `detail`, each with
  the plan's `status` and `period` (dates as `FH7.236` reads them), then
  the detail's: the first coding's code in its OpenEMR form (`FH7.236`), its
  display (else the code's text) as code text, else the code's text;
  `description`; `status`; `scheduledPeriod`'s start and end; and
  `scheduledString` as the proposed date. The patient is `subject`'s and
  the encounter `encounter`'s. Refused with `400` `{"validationErrors":
  …}`, the last noted winning: an `intent` other than `plan` ("Only
  CarePlan.intent \"plan\" is supported; \"…\" cannot be stored"); an
  activity of only a `reference` ("CarePlan.activity.reference is not
  supported; supply activity.detail"); and a code of no known system, whose
  line is dropped.
- **FH7.242** `POST` refuses, with `400`: no patient (`{"subject": "Patient
  reference is required for CarePlan"}`) or an unknown one; no encounter
  (`{"encounter": "Encounter reference is required for CarePlan"}`) or one
  unknown or deleted; no lines (`{"activity": "At least one care plan item is
  required"}`); and an encounter of another patient. Else it files the form
  as `FH7.237` does and answers `201` as there.
- **FH7.243** `PUT` refuses as `FH7.238` does, the messages naming
  `CarePlan`, a form of no care plan lines among them, and no lines; else
  the form's lines are replaced.
- **FH7.244** `PUT` answers `200` with the care plan OpenEMR makes of the
  form's id alone: `status` `active`, `intent` `plan`, the category
  `assess-plan`, and a narrative and subject missing as `unknown`.
  **Differs from OpenEMR:** a `scheduledString` that is neither a date nor a
  date and time is not kept; OpenEMR puts the text in a date column, which
  holds the zero date, and then reads that back.

## CareTeam writes

From the routes `POST /fhir/CareTeam` (ACL `patients/demo` `write` or
`addonly`) and `PUT /fhir/CareTeam/:uuid` (`write`), each then
`patients/demo`; `FhirGenericRestController`, `FhirCareTeamService` and
`CareTeamService::saveCareTeam`. The body is read and refused as `FH7.200`
says.

- **FH7.245** The resource is checked as `FH7.218` says, its type `CareTeam`,
  its members those of `FH7.218` up to `modifierExtension`, then
  `identifier`, `status`, `category`, `name`, `subject`, `encounter`,
  `period`, `participant`, `reasonCode`, `reasonReference`,
  `managingOrganization`, `telecom` and `note`, the lists among them
  `identifier`, `category`, `participant`, `reasonCode`, `reasonReference`,
  `managingOrganization`, `telecom`, `note`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.246** The team: the patient `subject` names; `status` when it is one
  of `active`, `inactive`, `proposed`, `suspended` and `entered-in-error`,
  else `active`; `name` when it is text, else empty; and for each
  participant with a member reference, the practitioner and the code of its
  first role's first coding. A member that is not a `Practitioner` by uuid is
  `400` as `FH7.220` says.
- **FH7.247** `POST` refuses, with `400` `{"validationErrors": …}`: no
  patient (`{"subject": "FHIR CareTeam requires a Patient subject
  reference"}`) or an unknown one, and a practitioner that names no user
  (`{"participant": "Practitioner reference could not be resolved: …"}`).
  Else it adds the team and a member for each practitioner (active, the
  role trimmed), made by the caller, and answers `201` with the team as
  `CareTeamService` reads it: `id`, `uuid`, `team_name`,
  `care_team_status`, `date` (when last changed), `pid`, `puuid`,
  `care_team_status_title`, `cate_team_status_title` (empty, as OpenEMR
  spells it), `providers` (each with its uuid, name, role and its title,
  physician type, its code and title, facility, the date they joined,
  status and note), and empty `facilities` and `contacts`.
- **FH7.248** `PUT` refuses, with `400`: an id that is not a uuid
  (`{"uuid": "invalid uuid format"}`); no team (`{"uuid": "CareTeam not
  found"}`); a `subject` of another patient (`{"subject": "CareTeam.subject
  does not match the stored care team's patient"}`); and an unknown
  practitioner. Else it sets the name and status, changes the member of each
  practitioner (the last of theirs), clearing its facility, start date and
  note, adds those who are not members, and makes the other members
  inactive.
- **FH7.249** `PUT` answers `200` with the team as `GET /fhir/CareTeam/:uuid`
  reads it (`FH7.105`, so `FH7.107` applies).

## PractitionerRole writes

From the routes `POST /fhir/PractitionerRole` (ACL `admin/users` `write` or
`addonly`) and `PUT /fhir/PractitionerRole/:uuid` (`write`), each then
`admin/users`; `FhirGenericRestController`, `FhirPractitionerRoleService`
and `PractitionerRoleService`. A role is the rows of `FH7.175`. The body is
read and refused as `FH7.200` says.

- **FH7.250** The resource is checked as `FH7.218` says, its type
  `PractitionerRole`, its members those of `FH7.218` up to
  `modifierExtension`, then `identifier`, `active`, `period`,
  `practitioner`, `organization`, `code`, `specialty`, `location`,
  `healthcareService`, `telecom`, `availableTime`, `notAvailable`,
  `availabilityExceptions` and `endpoint`, the lists among them
  `identifier`, `code`, `specialty`, `location`, `healthcareService`,
  `telecom`, `availableTime`, `notAvailable`, `endpoint`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.251** The role: the user `practitioner` and the facility
  `organization` name by uuid, and the first coding's code of the first
  `code` and of the first `specialty`.
- **FH7.252** Each code given must be an option of `us-core-provider-role` or
  `us-core-provider-specialty`. Compare list and option ids and the field ids
  for duplicate detection and updates as in `FH7.175`. Store the list's
  spelling for consistent new records (**differs from OpenEMR**, which
  stores the submitted spelling) (`{"code":
  "PractitionerRole.code is not an option of the us-core-provider-role
  list"}`). `POST` refuses, with `400` `{"validationErrors": …}`: no
  practitioner (`{"practitioner": "FHIR PractitionerRole requires a
  Practitioner reference"}`) or an unknown one; no organization or an
  unknown one (`organization`); a code its list lacks; and a user who
  already has a role at the facility (`{"role": "A PractitionerRole already
  exists for this practitioner/facility pair"}`). Else it adds the role and
  its codes and answers `201` `{"uuid": …}`.
- **FH7.253** `PUT` refuses an id that is not a uuid (`{"uuid": "invalid uuid
  format"}`), one that names no role (`{"uuid": "PractitionerRole not
  found"}`) and a code its list lacks; else it sets each code given (the
  user and facility are not changed) and answers `200` with the role as
  `GET /fhir/PractitionerRole/:uuid` reads it (`FH7.176`).

## Person writes

From the routes `POST /fhir/Person` (ACL `admin/users` `write` or
`addonly`) and `PUT /fhir/Person/:uuid` (`write`), each then
`admin/users`; `FhirGenericRestController`, `FhirPersonService` and
`PractitionerService`. A person is a user (`FH7.178`), written as the
standard API writes a practitioner. The body is read and refused as
`FH7.200` says.

- **FH7.254** The resource is checked as `FH7.218` says, its type `Person`,
  its members those of `FH7.218` up to `modifierExtension`, then
  `identifier`, `name`, `telecom`, `gender`, `birthDate`, `address`,
  `photo`, `managingOrganization`, `active` and `link`, the lists among
  them `identifier`, `name`, `telecom`, `address`, `link`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.255** The fields: the first identifier of the NPI system as `npi`;
  the `official` name, else the first, as `lname`, `fname` and `mname`
  (its first two given names) and `title` (its first prefix); the first
  address's first line as `street`, with `city`, `state` and `zip`; and
  each telecom with a value, a phone as `phone`, `phonecell` (`mobile`) or
  `phonew1` (`work`) and an email as `email`, a later one winning. As PHP
  indexes text, a prefix or line given as text gives its first character.
- **FH7.256** `POST` refuses a person without an NPI (`400`
  `{"validationErrors": {"identifier": "FHIR Person writes require an
  identifier with system http://hl7.org/fhir/sid/us-npi"}}`); else it adds the
  user as `AP6.41` does, refusing as there, and answers `201` `{"id": …,
  "uuid": …}`.
- **FH7.257** `PUT` changes the user as `AP6.43` does, refusing as there,
  and answers `200` with the person as `GET /fhir/Person/:uuid` reads it
  (`FH7.179`). A `PUT` that gives nothing to change is refused as
  `FH7.212` says.

## Medication writes

From the routes `POST /fhir/Medication` (ACL `admin/drugs` `write` or
`addonly`) and `PUT /fhir/Medication/:uuid` (`write`), each then
`admin/drugs`, as the screens that edit the drug list ask;
`FhirGenericRestController`, `FhirMedicationService` and `DrugService`. A
medication is a `drugs` row (`FH7.169`). The body is read and refused as
`FH7.200` says.

- **FH7.258** The resource is checked as `FH7.218` says, its type
  `Medication`, its members those of `FH7.218` up to `modifierExtension`,
  then `identifier`, `code`, `status`, `manufacturer`, `form`, `amount`,
  `ingredient` and `batch`, the lists among them `identifier`,
  `ingredient`, `contained`, `extension` and `modifierExtension`.
- **FH7.259** The drug: `status` `active` as active, any other as not; the
  first RxNorm coding's code as `drug_code` (`RXCUI:` and the code), else
  the first coding whose system OpenEMR knows, in its OpenEMR form; a code of
  no known system refused (`400` `{"validationErrors": {"code":
  "Medication.code.coding carries no system OpenEMR recognises, so the code
  cannot be stored without misattributing it"}}`); the first display, else
  `code.text`, as `name`; and the NCI code of `form` as its option of
  `drug_form` (eleven forms).
- **FH7.260** `POST` refuses a drug without a name (`{"name": "A medication
  name is required"}`); else it adds the drug and answers `201` `{"drug_id":
  …, "uuid": …}`.
- **FH7.261** `PUT` refuses a uuid that names no drug (`{"uuid": {"invalid or
  nonexisting value": "value …"}}`) and a body with nothing to set
  (`{"data": "No recognized fields to update"}`); else it sets what the body
  gives and answers `200` with the drug as `GET /fhir/Medication/:uuid`
  reads it (`FH7.170`).

## Device writes

From the routes `POST /fhir/Device` and `PUT /fhir/Device/:uuid` (ACL
`admin/super`, twice); `FhirGenericRestController`, `FhirDeviceService` and
`DeviceService`. A device is a `medical_device` row of `lists`
(`FH7.114`). The body is read and refused as `FH7.200` says.

- **FH7.262** The resource is checked as `FH7.218` says, its type `Device`,
  its members those of `FH7.218` up to `modifierExtension`, then
  `identifier`, `definition`, `udiCarrier`, `status`, `statusReason`,
  `distinctIdentifier`, `manufacturer`, `manufactureDate`,
  `expirationDate`, `lotNumber`, `serialNumber`, `deviceName`,
  `modelNumber`, `partNumber`, `type`, `specialization`, `version`,
  `property`, `patient`, `owner`, `contact`, `location`, `url`, `note`,
  `safety` and `parent`, the lists among them `identifier`, `udiCarrier`,
  `statusReason`, `deviceName`, `specialization`, `version`, `property`,
  `contact`, `note`, `safety`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.263** The row: the patient `patient` names; the first SNOMED CT
  coding of `type` as `diagnosis` (`SNOMED-CT:` and the code), and its
  display, else the first coding's, else the type's text, as `title`; the
  first carrier's `carrierHRF` as `udi`; and as `udi_data`, encoded as
  PHP's `json_encode` does, the carrier's device identifier, the
  manufacture and expiration dates (checked as `FH7.236` reads dates, the
  text kept as sent, trimmed), lot and serial numbers, distinct identifier
  and manufacturer.
- **FH7.264** `POST` refuses no patient (`400` `{"validationErrors":
  {"patient": "FHIR Device requires a resolvable Patient reference"}}`) or an
  unknown one; else it adds the device, active and dated now, and answers
  `201` `{"id": …, "uuid": …}`.
- **FH7.265** `PUT` refuses a uuid that names no row of `lists`
  (`{"uuid": {"invalid or nonexisting value": "value …"}}`); sets the
  diagnosis, title, UDI and its elements that the body gives (the elements
  replaced together, the patient never changed) where `type` equals
  `medical_device` under `openemr_ci` (`SC2.23`, as `DeviceService::update`
  does); answers a row of another type `404` `[]`; and else `200` with the
  device as `GET /fhir/Device/:uuid` reads it (`FH7.115`).

## RelatedPerson writes

From the routes `POST /fhir/RelatedPerson` (ACL `patients/demo` `write` or
`addonly`) and `PUT /fhir/RelatedPerson/:uuid` (`write`), each then
`patients/demo`; `FhirGenericRestController`, `FhirRelatedPersonService`,
`ContactRelationService` and `PersonService`. A related person is a
`person`, related to the patient's `contact` (`FH7.109`). The body is read
and refused as `FH7.200` says.

- **FH7.266** The resource is checked as `FH7.218` says, its type
  `RelatedPerson`, its members those of `FH7.218` up to `modifierExtension`,
  then `identifier`, `active`, `patient`, `relationship`, `name`,
  `telecom`, `gender`, `birthDate`, `address`, `photo`, `period` and
  `communication`, the lists among them `identifier`, `relationship`,
  `name`, `telecom`, `address`, `photo`, `communication`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.267** The person: the patient `patient` names; the first code of a
  `v3-RoleCode` or `role-code` coding as the relationship; the `official`
  name, else the first, as last, first and middle names; `gender`;
  `birthDate` (`FH7.220`); `active` as PHP judges it; each telecom with a
  value (system `phone` and use `home` unless given); and each address's
  two lines, city, state, postal code, country and use (`home` unless given).
- **FH7.268** `POST` refuses, with `400` `{"validationErrors": …}`: no
  patient (`{"patient": "FHIR RelatedPerson requires a resolvable Patient
  reference"}`) or an unknown one; no relationship (`{"relationship":
  "relationship code is required"}`) or one that is not an option of
  `related_person_relationship` (the message lists the options, in order);
  no first or last name; a birth date in the future (`{"birth_date": "Birth
  date cannot be in the future"}`); and a person of the same first and last
  names and birth date (`{"duplicate": "Possible duplicate person found: ID
  …"}`). Else it adds the person (its id from `sequences`), a contact for
  it and for the patient where there is none, the relation (active unless
  `active` is false), the telecoms (active) and the addresses with a line
  or city (each a new `addresses` row, `both`), and answers `201`
  `{"uuid": …, "person_id": …, "relation_id": …}`. For both writes,
  compare table names, `person.first_name` and `person.last_name` for
  duplicate checks (`PersonService::checkForDuplicates`), and the list id as
  in `FH7.109`. Validate submitted relationship codes exactly as PHP array
  keys in `ContactRelationService::unknownRelationshipMessage`.
- **FH7.269** `PUT` refuses, with `400`: no patient (`{"patient": "FHIR
  RelatedPerson PUT requires a patient reference identifying which patient
  owns this relationship"}`) or an unknown one; an id that is not a uuid
  (`{"uuid": "invalid uuid format"}`); an unknown relationship; a person
  who is not that patient's relation (`{"uuid": "RelatedPerson not
  found"}`); and a change to the person that names neither a first nor a
  last name (`{"name": "Either first name or last name is required"}`).
  Else it sets what the body gives of the person and the relation, and
  replaces the person's telecoms and addresses with those of the body.
- **FH7.270** `PUT` answers `200` with the related person as `GET
  /fhir/RelatedPerson/:uuid` reads it (`FH7.110`, so `FH7.111` applies).

## Appointment writes

From the route `POST /fhir/Appointment` (ACL `patients/appt` `write` or
`addonly`, then `patients/appt`); `FhirGenericRestController`,
`FhirAppointmentService` (`src/Services/FHIR/FhirAppointmentService.php`)
and `AppointmentService` (`src/Services/AppointmentService.php`). The
body is read and refused as `FH7.200` says. OpenEMR 8.6.0 has no
`PUT /fhir/Appointment/:uuid`.

- **FH7.271** The resource is checked as `FH7.218` says, its type
  `Appointment`, its members those of `FH7.218` up to
  `modifierExtension`, then `identifier`, `status`, `cancelationReason`,
  `serviceCategory`, `serviceType`, `specialty`, `appointmentType`,
  `reasonCode`, `reasonReference`, `priority`, `description`,
  `supportingInformation`, `start`, `end`, `minutesDuration`, `slot`,
  `created`, `comment`, `patientInstruction`, `basedOn`, `participant`
  and `requestedPeriod`, the lists among them `identifier`,
  `serviceCategory`, `serviceType`, `specialty`, `reasonCode`,
  `reasonReference`, `supportingInformation`, `slot`, `basedOn`,
  `participant`, `requestedPeriod`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.272** The appointment: `status` gives `pc_apptstatus` (`proposed`
  `-`, `pending` `^`, `booked` `*`, `arrived` `@`, `fulfilled` `>`,
  `cancelled` `x`, `noshow` `?`, `checked-in` `<`, `waitlist` `CALL`,
  anything else or none `-`); the first coding of `appointmentType` gives
  the category whose active `pc_constant_id` is its code (compared under
  `openemr_ci`, `SC2.23`), and the title
  from its display, else "Office Visit". Each participant's actor
  reference, read as `FH7.219` reads a patient's, with a uuid: a
  `Patient` the patient (a second, different patient is the `400` of
  `FH7.220`), a `Practitioner` or `Person` the provider when it names a
  user and the caller is that user or holds `admin/users` (else it is
  ignored, where `FH7.227` refuses), a `Location` the facility of
  that uuid, and the billing location the same. `start` and `end` are read
  as `FH7.220` reads a date, a full date or a time with its offset, its
  errors that `400`; the start, local where the server is, gives the date
  and the time to the minute, and with an end the length in seconds. The
  comment's tags are removed (`FH7.226`).
- **FH7.273** No patient found is `400` `{"validationErrors":
  {"participant": "Appointment requires a resolvable Patient participant
  reference"}}`, then no facility `… "Appointment requires a participant
  whose actor is a Location reference"`. A missing category is the active
  `office_visit` one, else 5, and a length that is not above zero 900
  seconds. Then the appointment is checked as `AP6.75` checks it, without
  the patient: an empty comment, for one, is `pc hometext must not be
  empty`, and no start leaves no date or time.
- **FH7.274** The appointment is stored as `AP6.75` stores it and answered
  `201` with it as `GET /api/appointment/:eid` reads it (`AP6.74`).

## Coverage writes

From the routes `POST /fhir/Coverage` and `PUT /fhir/Coverage/:uuid`, both
for `admin/super`; `FhirGenericRestController`, `FhirCoverageService`
(`src/Services/FHIR/FhirCoverageService.php`) and `InsuranceService`
(`src/Services/InsuranceService.php`). The body is read and refused as
`FH7.200` says.

- **FH7.275** The resource is checked as `FH7.218` says, its type
  `Coverage`, its members those of `FH7.218` up to `modifierExtension`,
  then `identifier`, `status`, `type`, `policyHolder`, `subscriber`,
  `subscriberId`, `beneficiary`, `dependent`, `relationship`, `period`,
  `payor`, `class`, `order`, `network`, `costToBeneficiary`,
  `subrogation` and `contract`, the lists among them `identifier`,
  `payor`, `class`, `costToBeneficiary`, `contract`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.276** The policy: the patient `beneficiary` names and the insurer
  the first `payor` names (an `Organization`), each read as `FH7.219`
  reads a patient, with a uuid; `subscriberId` as `policy_number`; the
  first coding of `relationship` as `subscriber_relationship`; a numeric
  `order` as `type` (2 `secondary`, 3 `tertiary`, any other
  `primary`); `period.start` as `date`, read as `FH7.220` reads a date
  but taking a year or a month as its first day; with a `period`, its end
  as `date_end` (none when absent), a year as its last day and a month as
  its last day; each `class` with a value, `group` as `group_number` and
  `plan` as `plan_name`; and the first `copay` of `costToBeneficiary`
  with a numeric `valueMoney.value` as `copay`.
- **FH7.277** A `status` `entered-in-error` is `400`
  `{"validationErrors": {"status": "FHIR Coverage.status=\"entered-in-error\"
  is not writable; OpenEMR has no equivalent state."}}`; another that is not
  the status the dates give (`draft` before the start, `cancelled` after
  the end, else `active`, today where the server is) is `400`, the
  message naming both. A patient that names no one is `400` `{"beneficiary":
  "Patient reference could not be resolved: " and the uuid}`, and an insurer
  that names no insurance company `{"payor": "Organization reference could
  not be resolved to an insurance company: " and the uuid}`. Then
  `accept_assignment` is `TRUE` and `policy_type` empty when not set, and
  a subscriber `self` takes each of the patient's names, birth date, sex,
  address, home phone and social security number not already set, the
  country only when it is in the country list.
- **FH7.278** `POST`, in that order (the status, the references, the
  defaults), then checks and stores the policy as `AP6.104` and `AP6.105`
  do, with no default `type`, and answers `201` with it as `AP6.103` reads
  it.
- **FH7.279** `PUT` resolves the references first, then refuses a uuid
  that names no policy (`400` `{"uuid": "Coverage not found"}`) and a
  patient not the policy's (`{"beneficiary": "Coverage.beneficiary does not
  match the stored coverage's patient"}`); the body's fields then replace
  the stored policy's, the status is checked against the result, the
  defaults applied, and the policy checked and stored as `AP6.106` does. It
  answers `200` with the coverage as `GET /fhir/Coverage/:uuid` reads it
  (`FH7.158`).

## ServiceRequest writes

From the routes `POST /fhir/ServiceRequest` (ACL `patients/med` `write` or
`addonly`) and `PUT /fhir/ServiceRequest/:uuid` (`write`), each then
`patients/med`; `FhirGenericRestController`, `FhirServiceRequestService`,
which writes only procedure orders,
`FhirServiceRequestProcedureOrderService`
(`src/Services/FHIR/ServiceRequest/FhirServiceRequestProcedureOrderService.php`)
and `ProcedureService` (`src/Services/ProcedureService.php`). The body is
read and refused as `FH7.200` says.

- **FH7.280** The resource is checked as `FH7.218` says, its type
  `ServiceRequest`, its members those of `FH7.218` up to
  `modifierExtension`, then those of the R4 `ServiceRequest` (from
  `identifier` to `relevantHistory`), the lists among them `identifier`,
  `instantiatesCanonical`, `instantiatesUri`, `basedOn`, `replaces`,
  `category`, `orderDetail`, `performer`, `locationCode`,
  `locationReference`, `reasonCode`, `reasonReference`, `insurance`,
  `supportingInfo`, `specimen`, `bodySite`, `note`, `relevantHistory`,
  `contained`, `extension` and `modifierExtension`.
- **FH7.281** The order: the patient `subject` names, the user
  `requester` names (a `Practitioner`) and the encounter `encounter` names,
  each read as `FH7.219` reads a patient, with a uuid; `status` as
  `order_status` (`completed` `complete`, `revoked` `canceled`, any other
  `pending`), and `entered-in-error` also as inactive; `intent` as
  `order_intent` when it is `order`, `plan`, `directive`, `proposal` or
  `option`; `priority`; the first category's first code as the order type
  (SNOMED CT `108252007` laboratory, `363679005` imaging, `103693007`
  clinical test, `387713003` procedure); `authoredOn` as `date_ordered`, read
  as `FH7.220` reads a date, with its time; `patientInstruction`; and the
  first note's text as `clinical_hx`. Each coding of `code` with a code is
  an order code, named by its display, else `code.text`, and titled by its
  display; the first coding of the first `reasonCode` gives the first code's
  diagnosis in its OpenEMR form (`FH7.219`).
- **FH7.282** Refused with `400` `{"validationErrors": …}`, in this order:
  another intent, or else (`{"intent": "ServiceRequest.intent \"…\" cannot be
  stored; OpenEMR supports order, plan, directive, proposal, option"}`);
  no code (`{"code": "ServiceRequest.code is required and must carry a
  coding with a code"}`, or with only `code.text` "ServiceRequest.code
  requires a coding with a code; code.text alone cannot be stored"); no
  patient (`{"subject": "FHIR ServiceRequest requires a Patient
  reference"}`) or one that names no one ("Patient reference could not be
  resolved: " and the uuid). A `POST` also refuses an encounter that names
  none, or whose visit form is deleted (`{"encounter": "Encounter reference
  could not be resolved: " and the uuid}`), a requester as `FH7.227` does,
  and an encounter of another patient (`{"encounter": "Encounter does not
  belong to the referenced patient"}`).
- **FH7.283** `POST` stores the order, active, ordered now when
  `authoredOn` is absent, `pending` and a laboratory order when not given,
  with its codes numbered from 1, and answers `201`
  `{"procedure_order_id": …, "uuid": …}`.
- **FH7.284** `PUT` takes no encounter or requester. It refuses a uuid that
  names no order (`400` `{"uuid": {"invalid or nonexisting value": "value
  …"}}`), an order of another patient (`{"uuid": "ServiceRequest not
  found"}`) and an order with a report (`{"code": "ServiceRequest codes
  cannot be replaced once results have been reported for the order"}`).
  Else it sets the fields given, removes the order's answers, specimens and
  codes, and stores the new codes.
- **FH7.285** `PUT` answers `200` with the order as `GET
  /fhir/ServiceRequest/:uuid` reads it (`FH7.122`); an inactive order, which
  that read does not find, is `404` `[]`.

## Writes OpenEMR declines

From the routes in `apis/routes/_rest_routes_fhir_r4_us_core_3_1_0.inc.php`
that call `RestControllerHelper::fhirWriteNotImplemented`
(`src/RestControllers/RestControllerHelper.php`).

- **FH7.286** `POST` and `PUT` of `Group`, `Location`, `DiagnosticReport`,
  `DocumentReference`, `MedicationDispense`, `Procedure` and `Provenance`
  answer, once the scope is held (`FH7.2`), with no ACL and without reading
  the body, `405` `OperationOutcome` `error` `not-supported` with OpenEMR's
  reason for that route, word for word.

## Encounter writes

From the routes `POST /fhir/Encounter` (ACL `encounters/auth_a` `write` or
`addonly`) and `PUT /fhir/Encounter/:uuid` (`write`), each then
`encounters/auth_a`; `FhirGenericRestController`, `FhirEncounterService`
(`src/Services/FHIR/FhirEncounterService.php`) and `EncounterService`
(`src/Services/EncounterService.php`). The body is read and refused as
`FH7.200` says.

- **FH7.287** The resource is checked as `FH7.218` says, its type
  `Encounter`, its members those of `FH7.218` up to `modifierExtension`,
  then those of the R4 `Encounter` (from `identifier` to `partOf`), the lists
  among them `identifier`, `statusHistory`, `classHistory`, `type`,
  `episodeOfCare`, `basedOn`, `participant`, `appointment`, `reasonCode`,
  `reasonReference`, `diagnosis`, `account`, `location`, `contained`,
  `extension` and `modifierExtension`.
- **FH7.288** The encounter: the patient `subject` names, read as
  `FH7.219` reads one but with any id; `class.code` as `class_code`;
  `period.start` as `date`, read as `FH7.220` reads a date, with its time;
  each participant with a reference, which must name a `Practitioner` by
  uuid (else the `400` of `FH7.220`), its type `REF` the referrer, `PPRF`
  the performer, else the first the performer; the first `reasonCode`'s
  text, else its first display, as `reason`; the facility whose uuid
  `serviceProvider` names (an `Organization`) as `facility_id`; and the
  first code of `hospitalization.dischargeDisposition`.
- **FH7.289** The author is the caller and the group theirs; the performer
  and referrer become `provider_id` and `referring_provider_id` as
  `FH7.227` resolves a recorder. `POST` takes the `office_visit` category
  (`pc_constant_id` compared under `openemr_ci`, `SC2.23`, else 5) and, with no
  performer, the caller as provider, then checks and
  stores the encounter as `AP6.53` and `AP6.54` do and answers `201` with it
  as that create reads it, without the standard API's envelope. A refusal
  is `400` `{"validationErrors": …}`.
- **FH7.290** `PUT` checks and changes the encounter as `AP6.55` does, the
  patient `subject` names as the patient, and answers `200` with it as `GET
  /fhir/Encounter/:uuid` reads it (`FH7.30`); an encounter that is not that
  patient's is `404` `[]`.

## Observation writes

From the routes `POST /fhir/Observation` (ACL `encounters/notes` `write` or
`addonly`) and `PUT /fhir/Observation/:uuid` (`write`), each then
`encounters/notes`; `FhirGenericRestController` and
`FhirObservationService::getWriteServiceForResource`
(`src/Services/FHIR/FhirObservationService.php`), with each service's
`supportsCategory` and `supportsCode` (`src/Services/FHIR/Observation/`).
The body is read and refused as `FH7.200` says.

- **FH7.291** The resource is checked as `FH7.218` says, its type
  `Observation`, its members those of `FH7.218` up to `modifierExtension`,
  then those of the R4 `Observation` (from `identifier` to `component`), the
  lists among them `identifier`, `basedOn`, `partOf`, `category`,
  `focus`, `performer`, `interpretation`, `note`, `referenceRange`,
  `hasMember`, `derivedFrom`, `component`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.292** A write goes to the first of these stores, in this order,
  that holds one of the body's categories (each category coding's code) and
  one of its codes (each `code` coding's code): social history
  (`social-history`; `72166-2`, `401201003`), vital signs (`vital-signs`;
  the vital signs' codes of `FH7.59`, with `96607-7` and the components),
  laboratory (`laboratory`; any code), observation forms (`survey`, `exam`,
  `social-history`, `vital-signs`, `imaging`, `laboratory`, `procedure`,
  `therapy`; any code), SDOH (`survey`, `sdoh`, `social-history`;
  `82810-3`, `86645-9` and the SDOH domain codes of `HistorySdohService`),
  sexual orientation (`social-history`; `76690-7`), occupation
  (`social-history`; `11341-5`, `86188-0`), advance directives
  (`observation-adi-documentation`; `75320-2`, `75787-2`, `78823-2`,
  `42348-3`), treatment intervention preferences and care experience
  preferences (their categories and LOINC codes). Refused with `400`
  `{"validationErrors": …}`: no code (`{"code": "Observation.code is
  required (FHIR R4 1..1)"}`), no category (`{"category": "Observation.category
  is required to route a write; it decides which store the code belongs
  to"}`), no store (`{"code": "Observation.code \"…\" is not a code OpenEMR
  stores under category \"…\""}`, each list joined by `", "`), and every
  store but vital signs, with OpenEMR's reason for it (`{"code":
  "Observation.code \"…\" cannot be written: " and the reason}`).
- **FH7.293** A vital sign is written as `FhirObservationVitalsService`
  (`src/Services/FHIR/Observation/FhirObservationVitalsService.php`) writes
  it, to a `form_vitals` row of the encounter, as `FH7.294`–`FH7.296` say.
- **FH7.294** The reading: of the `code` codings of `http://loinc.org`, the
  first that is writable or named below, else the first (none is `{"code":
  "Observation.code has no coding from http://loinc.org; vital signs are
  identified by their LOINC code"}`); a category `vital-signs` of
  `http://terminology.hl7.org/CodeSystem/observation-category` (else
  `{"category": …}`); not the panel `85353-1`, BMI `39156-5`, the average
  blood pressure `96607-7` or the temperature location `8327-9`, each refused
  with its reason; a code with columns (respiration, pulse, temperature,
  height, head circumference, weight, blood pressure's `bps` and `bpd`, the
  pulse oximetry columns of `59408-5` and `2708-6`, and the three pediatric
  percentiles), else "is not a vital sign OpenEMR can store"; a `subject`
  naming a `Patient` and an `encounter` naming an `Encounter`, each by uuid;
  and `effectiveDateTime`, required and read as `FH7.220` reads a date with
  its time. Each `component` with a LOINC code of a column the code stores,
  and `valueQuantity` for the first column (refused for blood pressure),
  gives a value: its `code`, else `unit`, converted to the column's unit as
  `VitalsStorageUnits` converts it (kilograms, grams, centimetres, metres and
  Celsius, rounded to six places), and refused when it cannot be converted,
  is not above zero, or is above the column's largest value. No value is
  `{"value": …}`. Each refusal is `400` `{"validationErrors": {field:
  message}}`, the messages OpenEMR's.
- **FH7.295** The patient and the encounter must be found, the encounter
  not deleted and the patient's. `POST` fills the vitals row of that
  encounter at that time when the reading's columns hold nothing there, and
  refuses one that holds a value (`{"code": "A \"…\" reading already exists
  for this encounter at this effectiveDateTime (Observation/…); POST does not
  overwrite a stored reading -- update that Observation with PUT"}`); else it
  makes the row, active, by the caller, with its `Vitals` form. It answers
  `201` `{"uuid": …}`, the observation's id (`FH7.59`).
  For both writes, compare `newpatient` and `vitals` under `openemr_ci`
  (`SC2.23`) as in `EncounterService::getActiveEncounterByUuid` and
  `VitalsService::getVitalsFormForEncounterDate`. **Differs from OpenEMR**
  by requiring the vitals row and form to agree on the patient (`AP6.59`).
  A conflicting link cannot transfer a reading to another patient.
- **FH7.296** `PUT` refuses an id that is not a uuid (`{"uuid": "Invalid
  Observation id"}`), one that names no vital sign or a vitals row of another
  patient (`{"uuid": "Observation not found for that id"}`), another code,
  another encounter and another time, then sets the reading's columns and
  answers `200` with the observation as `GET /fhir/Observation/:uuid` reads
  it.

## MedicationRequest writes

From the routes `POST /fhir/MedicationRequest` (ACL `patients/rx` `write` or
`addonly`) and `PUT /fhir/MedicationRequest/:uuid` (`write`), each then
`patients/rx`; `FhirGenericRestController`, `FhirMedicationRequestService`
(`src/Services/FHIR/FhirMedicationRequestService.php`) and
`PrescriptionService` (`src/Services/PrescriptionService.php`). The body is
read and refused as `FH7.200` says.

- **FH7.297** The resource is checked as `FH7.218` says, its type
  `MedicationRequest`, its members those of `FH7.218` up to
  `modifierExtension`, then those of the R4 `MedicationRequest` (from
  `identifier` to `eventHistory`), the lists among them `identifier`,
  `category`, `supportingInformation`, `reasonCode`, `reasonReference`,
  `instantiatesCanonical`, `instantiatesUri`, `basedOn`, `insurance`,
  `note`, `dosageInstruction`, `detectedIssue`, `eventHistory`,
  `contained`, `extension` and `modifierExtension`.
- **FH7.298** The prescription: `status` `completed` as active and ended
  today, `stopped` or `cancelled` as inactive, any other as active, each but
  `completed` with no end; `intent` (else `order`) with its title; the first
  category's first coding as `usage_category`, titled by its display or the
  code, else `community`, "Home/Community"; the first coding of
  `medicationCodeableConcept`, its display as `drug` and an RxNorm code as
  `rxnorm_drugcode`, else the concept's text as `drug` (a
  `medicationReference` with no drug is `400` `{"validationErrors":
  {"medication": "MedicationRequest.medicationReference is not supported;
  supply medicationCodeableConcept"}}`); the patient, encounter and
  requester (a `Practitioner`) by uuid, read as `FH7.219` reads a patient;
  `authoredOn` read as `FH7.220` reads a date; the first dosage instruction's
  text; a numeric `dispenseRequest.quantity.value` as `quantity`; and the
  first note's text.
- **FH7.299** The references are resolved: a patient that names no one is
  `400` `{"subject": "Patient reference could not be resolved: " and the
  uuid}`, an encounter that names none or whose visit form is deleted
  `{"encounter": "Encounter reference could not be resolved: " and the
  uuid}`, and the requester as `FH7.227` resolves a recorder. `POST` then
  stores it as `AP6.83` does (so `drug` and the patient are required, and an
  encounter must be the patient's), its treatment date the date
  `authoredOn` gives, else today, and answers `201` `{"id": …, "uuid":
  …}`; as there, the status's active flag is not stored.
- **FH7.300** `PUT` refuses no patient (`{"subject": "MedicationRequest.subject
  is required and must reference a known patient"}`), a uuid that names no
  prescription (`{"uuid": {"invalid or nonexisting value": "value …"}}`), a
  prescription of another patient (`{"uuid": "MedicationRequest not
  found"}`), a caller without `patients/demo` and another patient's
  encounter; then sets the fields read, the modified time now, and answers
  `200` with it as `GET /fhir/MedicationRequest/:uuid` reads it.

## Task writes

From the routes `POST /fhir/Task` and `PUT /fhir/Task/:uuid`
(`FhirTaskRestController`, `src/RestControllers/FHIR/FhirTaskRestController.php`),
for staff with `patients/med` (`write` or `addonly` for `POST`, `write`
for `PUT`); `FhirGenericRestController`, `FhirTaskWriteRules`
(`src/Services/FHIR/FhirTaskWriteRules.php`), `FhirTaskService` and
`TaskService` (`src/Services/TaskService.php`). The body is read and refused
as `FH7.200` says.

- **FH7.301** The resource is checked as `FH7.218` says, its type `Task`,
  its members those of `FH7.218` up to `modifierExtension`, then those of
  the R4 `Task` (from `identifier` to `output`), the lists among them
  `identifier`, `basedOn`, `partOf`, `performerType`, `insurance`, `note`,
  `relevantHistory`, `input`, `output`, `contained`, `extension` and
  `modifierExtension`.
- **FH7.302** The task, each refusal named by its element and worded as
  OpenEMR words it: a `status` (draft, requested, received, accepted,
  rejected, ready, cancelled, in-progress, on-hold, failed, completed,
  entered-in-error) and an `intent` (unknown, proposal, plan, order,
  original-order, reflex-order, filler-order, instance-order, option), both
  required; a `priority` (routine, urgent, asap, stat); a `code` of one
  coding from the task-code, SDC or SDOH clinical care systems' listed codes;
  `description` (at most 10,000 characters); `statusReason` and
  `businessStatus` as their text, else first display, else first code (at
  most 255); `for`, a local `Patient` by uuid, required; `focus`
  (ServiceRequest, Questionnaire), `owner` (Organization, Practitioner,
  PractitionerRole, Patient, RelatedPerson) and `requester` (Practitioner,
  PractitionerRole, Organization, Patient), local by uuid, a `Patient` owner or
  requester the task's patient; one `partOf` `Task`; `authoredOn` read as
  `FH7.220` reads a date with its time; and at most 50 `input`s (values
  Reference to Questionnaire, DocumentReference, Organization, Practitioner or
  PractitionerRole; Canonical, Url, String, Markdown, CodeableConcept) and
  `output`s (Reference to QuestionnaireResponse, Observation, Procedure or
  DocumentReference; String, Markdown, CodeableConcept), each with a type
  (one coding with a system and code, or text) and one value, its texts and
  codes within OpenEMR's lengths; an entry that is not an object is refused,
  and an object given for the list is read as its members.
- **FH7.303** The task's patient must be found, its parent must be a task
  of the same patient (and not the task itself, nor make a loop), and each
  reference to a ServiceRequest, RelatedPerson, QuestionnaireResponse,
  Observation, Procedure or DocumentReference must be found for the patient,
  and to a Questionnaire, Organization, Practitioner (a user whose
  `abook_type` is not `external_org` under `openemr_ci`, `SC2.23`, not an address
  book organization) or PractitionerRole on the server, as their reads find
  them; else `400` `{"validationErrors": …}`.
- **FH7.304** `POST` stores the task, version 1, by the caller, authored now
  when `authoredOn` is absent, with its inputs and outputs numbered from 0,
  and answers `201` with it as `GET /fhir/Task/:uuid` reads it and its
  version as an `ETag` (`W/"…"`).
- **FH7.305** `PUT` refuses an `If-Match` that is not a version (`400`
  `OperationOutcome` `invalid` "If-Match must be a version as
  W/\"{versionId}\""), answers `404` `[]` for a uuid that names no task,
  refuses another patient ("Task.for can't change: it must name the task's
  patient") and a final status that changes ("A task that is … can't become
  …; only entered-in-error can correct it"), and answers `412` `OperationOutcome`
  `conflict` when `If-Match` names another version. It then sets the task's
  fields but its author time, raises its version, and replaces its inputs and
  outputs.
- **FH7.306** `PUT` answers `200` with the task as `GET /fhir/Task/:uuid`
  reads it and its new version as an `ETag`.

## A referral's task

From `ReferralTaskService` and `ReferralTaskNotice` (`src/Services`), read at
8.6.0.

- **FH7.342** A referral's own task is one whose `code` is `fulfill`, whose
  `focus` is a `ServiceRequest`, and which is part of no other
  (`ReferralTaskService::isReferralTask`). While the referral is there,
  `PUT` refuses, naming the element, to change its `code` or `focus`, or its
  `owner` once it has one, or to give it a `partOf`; ids are compared
  without regard to case.
- **FH7.343** When `PUT` changes the status of a referral's own task to
  accepted, rejected, completed, failed or cancelled, `fhir_referral_tasks`
  is on, and the task's owner is the referral's recipient, the user who made
  the referral is sent a message about the patient titled "Referral", from
  the caller, in the words of `ReferralTaskNotice`, in English, with the
  reason given for one rejected, failed or cancelled. A referrer who is not
  an active user is sent none. The update stands when the message fails.

## A client limited to an address book entry

From `BearerTokenAuthorizationStrategy`, `FhirTaskRestController`,
`FhirTaskService` and `FhirServiceRequestReferralService`, read at 8.6.0. The
entry is the client's `address_book_uuid`; its routes are
`AP6.15`'s, and the scopes and ACL are the user's as for any client.

- **FH7.344** Such a client's reads and searches find only the tasks whose
  owner is the entry and, of service requests, only the referrals sent to it
  for which it has its own task (`FH7.342`) that OpenEMR did not set aside:
  no order, no other referral, and `404` for one read by id. What a search
  includes (`FH7.307`) is of those alone.
- **FH7.345** It may `PUT` a task it owns; another's is `404` as one that is
  not there. The task's `owner` MUST stay the entry, with the type it had,
  else `400` "Task.owner can't change: this client is limited to its own
  tasks".

## Encounter

From `FhirEncounterService`, `EncounterService::search` and OpenEMR's
answers. The record is the standard API's encounter (`AP6.50`).

- **FH7.30** `GET /fhir/Encounter/:uuid` answers the `Encounter`; none is
  `404` `[]`, and an id that is not a uuid `400` as `FH7.12`. `GET
  /fhir/Encounter` answers a `Bundle` (`FH7.17`), newest encounter number
  first, with `_id`, `patient` (a uuid, or `Patient/` and a uuid) and `date`
  (as `birthdate`, `FH7.19`, naming `date` in its refusal); `_count` and
  `_offset` as `FH7.20`; any parameter OpenEMR does not know finds no one.
- **FH7.31** The resource: `id`; `meta` with `versionId` "1" and
  `lastUpdated`; its uuid as an identifier; `status` `finished`; `class` from
  the class code (v3 ActCode, with the list's title), or data-absent
  `unknown`; `type` SNOMED check-up; `subject`; the provider and referrer
  with an NPI as participants, each with the start time; `period.start`; the
  reason as text; the discharge disposition; and the facility as
  `serviceProvider`, and its `location` when the facility has a `Location`
  uuid. Times are as `FH7.15`. **Not yet:** those uuids are made by
  OpenEMR's UUID service, which is not built (`AP6.123`), so a facility
  added here has no `location` until then.
- **FH7.32** In a patient's context only that patient's encounters are
  found; another's is `404` as one that does not exist.
- **FH7.33** **Differs from OpenEMR:** an encounter marked with a
  sensitivity is left out, for a staff caller who lacks the ACL
  `sensitivities/<it>`, as though it did not exist, as OpenEMR's own screens
  hide it and as `AP6.53` refuses to write it. OpenEMR's FHIR API returns it. **Decided by the
  maintainer (2026-12-08):** hidden, though a receiving system cannot tell
  that it lacks them.
- **FH7.34** **Differs from OpenEMR:** `_offset` skips that many encounters;
  OpenEMR ignores it here, so every page is the first. A parameter given
  twice holds both times (`FH7.21`).
- **FH7.35** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers,
  the `ap` prefix and a time of day: `501`.

## Condition

From `FhirConditionService`, its `Condition/` services and
`FhirConditionTrait`, and OpenEMR's answers.

- **FH7.36** A condition is one of: an **encounter diagnosis**, a
  `medical_problem` of `lists` once for each encounter `issue_encounter` links
  it to; a **problem list item**, an active `medical_problem` linked to none;
  or a **health concern**, an active `health_concern`. They are listed in that
  order, each by `lists` id. A diagnosis's id is its link's uuid, or, for a
  link made before 2025-11-15, the problem's. The encounter diagnosis
  service compares `lists.type` as a token under `openemr_ci` (`SC2.23`).
  The problem list item and health concern services use
  `SearchModifier::EXACT` for `lists.type`. For a concern, compare
  `list_options.list_id` with `Observation_Types` and `option_id` with
  `lists.subtype` under `openemr_ci`.
- **FH7.37** The resource: `id`; `meta` with `versionId` "1", `lastUpdated`
  (when the entry last changed) and the US Core profiles of its kind;
  `category` (and a health concern's subtype, from the list
  `Observation_Types`); `code` with the title as text; `subject`;
  `clinicalStatus`: `resolved` for a resolved link, else `inactive` when ended,
  `resolved` by outcome, `recurrence` when it has happened more than once,
  else `active`; `verificationStatus`, by default `confirmed` for a diagnosis
  and `unconfirmed` otherwise; `onsetDateTime`, `abatementDateTime` and a
  note. A diagnosis also has its `encounter`, `recordedDate` and asserted date
  from when it was linked, and a recorder with an NPI; the others'
  `recordedDate` is the onset.
- **FH7.38** `GET /fhir/Condition/:uuid` answers it, as `FH7.30`. `GET
  /fhir/Condition` takes `_id` (a diagnosis answers to either uuid),
  `patient` and `category`: `encounter-diagnosis`, `problem-list-item`,
  `health-concern`, or a subtype of health concern.
- **FH7.39** A patient's context and a sensitive encounter apply as
  `FH7.32` and `FH7.33`: the diagnoses of a hidden encounter are hidden.
- **FH7.40** **Differs from OpenEMR:** `code` also carries each diagnosis code
  of a known system (SNOMED CT, ICD-10-CM, ICD-9-CM, LOINC, RxNorm, CPT, NDC,
  NCI). OpenEMR sends the title only, so the receiving system gets no code.
- **FH7.41** **Differs from OpenEMR:** an unknown category finds nothing, where
  OpenEMR answers every diagnosis and problem; `_count` and `_offset` page,
  where OpenEMR ignores both; and a link without a uuid is given one, where
  OpenEMR answers `500`.
- **FH7.43** A scope may be limited to categories (`patient/Condition.rs?category=…`),
  as a user may grant it at consent. When every scope that allows a request
  is limited, only conditions of those categories are found, by id too; a
  limit by anything but `category`, or on a resource that cannot be limited
  here, gives nothing (`401` on `Patient` and `Encounter`).
- **FH7.42** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`.
- **FH7.349** A search also takes `code`, `clinical-status` and
  `verification-status`, FHIR tokens (`code`, `system|code`, `system|` or
  `|code`, the code without regard to case) matched with the codings of the
  condition as it is sent (`FH7.37`, `FH7.40`); `onset-date`, read as
  `FH7.312`, on when it began (`lists.begdate`), one with none not found; and
  `encounter`, a uuid or `Encounter/uuid`, which finds diagnoses alone. Each
  given must hold, and `FH7.39` and `FH7.43` apply first. **Differs from
  OpenEMR:** its services define these parameters, but its answers follow
  neither FHIR nor its own resources: `clinical-status` and
  `verification-status` name no column of its query, `code` is compared with
  all of `lists.diagnosis`, type prefix included, and one kind's failure or
  lack of the parameter leaves the search without the others' conditions, so
  a patient's active problems are answered as none. FHIR and US Core are
  followed (`W0.10`).

## AllergyIntolerance

From `FhirAllergyIntoleranceService`, `AllergyIntoleranceService::search` and
OpenEMR's answers.

- **FH7.44** An allergy is a `lists` entry of type `allergy`, active or not.
  Use the type, user, reaction and verification comparisons of `AP6.69`.
  `GET /fhir/AllergyIntolerance/:uuid` answers it as `FH7.30`; `GET
  /fhir/AllergyIntolerance` takes `_id` and `patient`, in `lists` id order,
  paged by `_count` and `_offset`. In a patient's context, only that
  patient's (`FH7.32`).
- **FH7.45** The resource: `id`; `meta` with `versionId` "1" and
  `lastUpdated`; a narrative of the title; `clinicalStatus`: `resolved` for a
  resolved outcome with an end date, `active` without an end date, else
  `inactive`; `verificationStatus` (default `unconfirmed`); `category`
  `medication`; `criticality` from the severity (`low` up to moderate, `high`
  from moderate to severe, `unable-to-assess` when unassigned); `code` from
  the diagnosis codes, each with its description or the title, else
  data-absent `unknown`; `patient`; the entering user with an NPI as
  `recorder`; and the reaction.
- **FH7.46** **Differs from OpenEMR:** a reaction without a code in the list
  `reaction` is sent as text, and each diagnosis code once. OpenEMR drops
  such a reaction altogether, and with two codes sends the last one twice.
- **FH7.47** **Differs from OpenEMR:** the narrative's title is escaped
  (`FH7.16`), and a severity that is not listed gives no `criticality`, where
  OpenEMR sends `null`. `_offset` pages. The search is in `lists` id order:
  `AllergyIntoleranceService` has no order, so OpenEMR's pages hold
  whichever allergies the database gives first. An entry with no entering user has no `recorder`, where OpenEMR names a
  user whose username is blank (an address-book contact).
- **FH7.48** `category` is `medication` for every allergy, food and
  environmental ones too, as OpenEMR sends it; OpenEMR does not record the
  kind. **Decided by the maintainer (2026-12-08):** kept, since leaving it out
  could make a system that checks drug allergies by category miss a real one.
- **FH7.49** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`.

## Immunization

From `FhirImmunizationService`, `ImmunizationService::search`, `DoseUnit` and
OpenEMR's answers. The record is the standard API's (`AP6.77`).

- **FH7.50** `GET /fhir/Immunization/:uuid` answers it as `FH7.30`; `GET
  /fhir/Immunization` takes `_id` and `patient`, in `immunizations` id order,
  paged by `_count` and `_offset` (OpenEMR ignores `_offset`). In a patient's
  context, only that patient's (`FH7.32`).
- **FH7.51** The resource: `id`; `meta`; `status`: `entered-in-error` when so
  marked, `completed` when the completion status is `Completed` or
  partly given (`FH7.53`), else `not-done`; `statusReason` `PATOBJ`, or `RELIG` for a religious exemption;
  the CVX `vaccineCode`; `patient`; `encounter` and its `location`;
  `occurrenceDateTime`, `recorded` and `expirationDate`; `primarySource`;
  `lotNumber`; `site`; `doseQuantity` with the unit of the list
  `drug_units`, coded when it is `mg`, `mcg`, `grams` or `mL`; the
  administering user with an NPI as `performer`; and a note.
- **FH7.52** **Differs from OpenEMR:** `statusReason` is sent only when the
  entry records a refusal (status `Refused`, or a refusal reason). OpenEMR
  says "patient objection" for every entry that is not `Completed`, those
  with no status at all included. Also: `expirationDate` is a date, not a
  time; and a code, display or site that is empty is left out, where OpenEMR
  sends `null`, a site unknown to its list as text. And `primarySource` is
  the entry's: OpenEMR sends `false` for any read or filtered search,
  whatever the entry says.
- **FH7.53** **Decided by the maintainer (2026-12-08).** A partly given dose
  (`Partially_Administered`) is `completed` with `isSubpotent` true: FHIR's way
  to say less than a full dose was given. **Differs from OpenEMR**, which
  reports it `not-done`. A dose with no completion status stays `not-done`,
  as OpenEMR reports it, although its form leaves the status unchosen by
  default: reporting it `completed` would risk a missed dose where none was
  given.
- **FH7.54** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`. A dose is not hidden with a sensitive encounter, as
  OpenEMR's immunization screen lists them all. An encounter at a facility
  with no `Location` uuid is not linked (`AP6.77`'s query, as OpenEMR's);
  see `FH7.31`.

## MedicationRequest

From `FhirMedicationRequestService`, `PrescriptionService::getAll`,
`FacilityService::getPrimaryBusinessEntity` and OpenEMR's answers. The record
is the standard API's (`AP6.81`): prescriptions, and medication list entries
that have none.

- **FH7.55** `GET /fhir/MedicationRequest/:uuid` answers it as `FH7.30`.
  `GET /fhir/MedicationRequest` needs `patient` or one `_id`, and finds
  nothing without; it takes `status` and `intent`, lists prescriptions first,
  and pages by `_count` and `_offset` (OpenEMR ignores `_offset`). In a
  patient's context, only that patient's (`FH7.32`).
- **FH7.56** The resource: `id`; `meta`; `status` (`active`, `completed` for
  an active entry with an end date, else `stopped`); `intent` (default
  `plan`); `category` (default `community`); the medication as its RxNorm code,
  or else its name; `subject`, `encounter`, `authoredOn`; `requester`, the
  prescriber with an NPI, else the primary business entity;
  `reportedReference`, the reporting user, else that entity; diagnosis codes
  as `reasonCode`; the dosage (text, timing, route, dose); `dispenseRequest`
  with refills and quantity; the US Core medication adherence extension when
  all three of its parts are recorded; and a note.
- **FH7.57** **Differs from OpenEMR:** `numberOfRepeatsAllowed` is the
  prescription's refills (OpenEMR always sends 0); a dose or quantity keeps
  its fraction (OpenEMR cuts 0.5 to 0); the route, timing and dose are sent
  without instructions too (OpenEMR then sends no dosage); a diagnosis code
  of an unknown type has no system (OpenEMR says SNOMED CT); and a medication
  entry with no entering user is not attributed to one (`FH7.47`).
- **FH7.58** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`. A prescription is not hidden with a sensitive encounter,
  as the medication list shows them all.

## Observation: vital signs

From `FhirObservationService`, `FhirObservationVitalsService`,
`VitalsService::search` and OpenEMR's answers. Only vital signs are built.

- **FH7.59** Each vital signs form gives fifteen observations: the panel, and
  one for each of respiratory rate, heart rate, oxygen saturation (twice,
  under its two LOINC codes, each with both codings), temperature and its
  location, height, head circumference, weight, BMI, blood pressure, and the
  three pediatric percentiles. Each has its own uuid in `uuid_mapping`.
  The following rules also apply to mapped observations in `FH7.69`,
  `FH7.148`, `FH7.151` and `FH7.156`.
  - Compare `Observation` and the source table exactly, as in the PHP
    checks in `FhirObservationService::populateSurrogateSearchFieldsForUUID`
    and `FhirObservationVitalsService` on update. Read `resource_path`
    as form-encoded query fields, as in `FhirObservationTrait` and
    `FhirObservationVitalsService::getCodeFromResourcePath`. Match the
    decoded category and nonempty code exactly, regardless of order.
    Use the last repeated scalar and ignore unrelated fields. Include
    the calculation in the identity of a blood pressure average.
  - **Differs from OpenEMR** in requiring the resource, table and category
    to agree in both directions. Looking up a code by target alone can
    reuse an id that a read or update cannot resolve. Skip array-valued
    keys for these fields. Reuse the first matching mapping by row id
    and allocate only once for a repeated code in one request.
  As in `FhirObservationVitalsService` calling `VitalsService::search`,
  a current form has `deleted = 0` and its directory matches `vitals`
  under `openemr_ci` (`SC2.23`). Require the same patient as in `AP6.59`.
- **FH7.60** Each has `id`, `meta` with `versionId` "1", `lastUpdated` and its
  US Core profiles, `status` `final`, category `vital-signs`, its LOINC code,
  `subject`, `encounter`, `effectiveDateTime` and the user with an NPI as
  `performer`. The value is a UCUM quantity, in the units the global
  `units_of_measurement` selects (`AP6.59`), or data-absent `unknown` when not
  recorded, with the recorded interpretation. Blood pressure and oxygen
  saturation have components; the panel names its members and carries the
  note.
- **FH7.61** `GET /fhir/Observation/:uuid` answers one. `GET /fhir/Observation`
  takes `category`, `code` (`FH7.329`), `_id`,
  `patient` and `date`; a component's code finds its observation; `_count` and
  `_offset` page.
- **FH7.62** A patient's context (`FH7.32`), a sensitive encounter
  (`FH7.33`) and a scope limited to categories (`FH7.43`) apply: a scope
  limited to other categories finds no vital sign.
- **FH7.63** **Differs from OpenEMR:** the second oxygen saturation carries the
  reading (OpenEMR sends it with neither a value nor a reason for none); and
  every vital signs form is answered, uuids made as needed, where OpenEMR
  leaves out a form that has none yet. A recorded detail with no
  interpretation adds none, where OpenEMR sends an empty code.
- **FH7.64** A search names a patient, an id, a category that is built
  (`vital-signs`, `laboratory`, `social-history`, `survey`, `exam`, `imaging`,
  `procedure`, `therapy`, `treatment-intervention-preference`,
  `care-experience-preference`, `observation-adi-documentation`) or a code of
  one of these records. One naming a patient alone, or nothing, answers every
  kind built, in OpenEMR's order of kinds. **Not yet:** another category:
  `501`; modifiers: `501`. `_lastUpdated` as `FH7.317`.
- **FH7.329** A `code` with no `category`, as `FhirObservationService::getAll`
  reads it: only the kinds whose service supports the first value whole, after
  its last `|` and before any comma is split, are asked; the laboratory and
  observation form services support any, the others their own codes, so
  `code=8310-5,72166-2` asks only those two. With a category every kind of it
  is asked. An empty `code` or `category` finds nothing.

## Observation: average blood pressures

From `FhirObservationVitalsService` and `VitalsCalculatedService`.

- **FH7.155** A reading is a current vitals form (`FH7.59`) with both pressures above
  zero. Of each patient's readings there is a mean of the last five, of those
  of the last three days, and of each encounter's; none where there are no
  readings. They are `vital-signs` with code `96607-7`, follow the other vital
  signs, the latest begun first, and `FH7.30`, `FH7.32` and `FH7.43` apply. A
  staff caller's average is made only from readings of encounters whose
  sensitivity they hold.
- **FH7.156** The resource: `id`, kept in `uuid_mapping` for the patient or
  encounter and the kind of mean; `meta` with the US Core profile and the last
  reading's time; `status` `final`; the code, with `text` saying which mean;
  `subject`; the encounter for its own; `effectivePeriod` of the readings; the
  mean systolic and diastolic pressures to a tenth in `mm[Hg]`; and each
  reading's blood pressure as `derivedFrom`.
- **FH7.157** **Differs from OpenEMR**, which stores averages when vitals are
  saved and answers what it stored: they are made when asked for, so none is
  out of date; a deleted form and a `0`, which OpenEMR keeps as "not
  recorded", are left out; and each says which mean it is. No golden case:
  OpenEMR answers none for readings it did not itself save.

## Observation: laboratory results

From `FhirObservationLaboratoryService`, `ProcedureService::search`,
`FhirObservationTrait` and OpenEMR's answers.

- **FH7.65** A laboratory observation is a result of a report of an active
  order's code. As in `ProcedureService::search`, exclude `DNR` and `TNP`
  (not reported, not performed) byte for byte (`NOT_EQUALS_EXACT`).
  Match the abnormal flag against `list_options.option_id` and the list id
  against `proc_res_abnormal` under `openemr_ci` (`SC2.23`).
  `category=laboratory` finds them, alone or with `vital-signs`, vital
  signs first; `code`, `patient`, `date` (the report's), `_id` and paging as
  `FH7.61`. A vital sign's `code` without `category` finds results with that
  code too. `FH7.62` applies, with `laboratory` for the category.
- **FH7.66** The resource: `id`; `meta` with `lastUpdated`, the report's date,
  and the US Core profile; `status`; category `laboratory`; the test's code and
  name; `subject`, `encounter`, `effectiveDateTime`; the ordering provider with
  an NPI as `performer`; the value, a quantity when a number, a coded concept
  when a known `TYPE:code`, else text, or data-absent `unknown`; the abnormal
  flag as `interpretation`; the comment as a note; the reference range; and the
  first specimen.
- **FH7.67** **Differs from OpenEMR**, each fault of which changes what a
  result means: a test with a name but no code keeps its name (OpenEMR sends
  "unknown"); a code that is not shaped like a LOINC code is not called one;
  a reference range with a zero, such as `0-5`, is sent (OpenEMR drops it), and
  one that is not two numbers is sent as text; and OpenEMR's own result
  statuses `prelim`, `correct`, `cancel` and `error` are `preliminary`,
  `corrected`, `cancelled` and `entered-in-error`, not `unknown`; and a specimen
  marked deleted is not referred to.
- **FH7.68** **Not yet:** a unit has its UCUM system and code only when it is
  one of the common laboratory units listed in `lab.rs`, else its text alone
  (OpenEMR runs a UCUM validator). A note of further specimens is not sent.

## Observation: observation form entries

From `FhirObservationObservationFormService`, `ObservationService::search`,
`FhirObservationTrait` and OpenEMR's answers.

- **FH7.142** An entry is an active `form_observation` row with a code, whose
  form is not deleted. For the entry, its parent and its parts, compare
  `forms.formdir` with `observation` under `openemr_ci` (`SC2.23`), as in
  `ObservationService::observationFormEncounter`. Match the form number
  and patient together. For the two `Observation_Types` joins compare the
  list id and both option ids (`ob_type`, `category`) under the same
  collation, as well as the nonempty performer's username.
  Its category is its `ob_type`, else `survey`. Searches
  of `vital-signs` and `laboratory` include those of that category; `exam`,
  `imaging`, `procedure` and `therapy` are these alone; `FH7.30`, `FH7.32` and
  `FH7.33` apply, and scopes limited to categories (`FH7.43`). They follow the
  other observations, the latest first.
- **FH7.143** The resource: `id`; `meta` with the US Core simple observation
  profile and the date; `status` (none stored is `preliminary`, one not known
  `unknown`); the category; `code`, LOINC when no type is named, with the
  code's description else the entry's; `subject`, `encounter`; `effective`
  from the dates and `issued`; the user as `performer`, or the patient whose
  answer it was, else data-absent; the value (coded when described, a quantity
  when a number, else words; data-absent when none and it has no parts);
  `hasMember` its parts; and `derivedFrom` the questionnaire response and the
  entry it is part of.
- **FH7.144** **Differs from OpenEMR:** an entry can be read by its id, where
  OpenEMR lists it and answers `404`; an entry of a deleted form is not
  answered; US Core's categories are named in its code system, not HL7's; and the encounter
  is sent.
  **Not yet:** a search of `sdoh` or another US Core category but those of
  `FH7.145` and `FH7.153` is `501`; the reason fields are not sent.

## Observation: stated preferences

From `FhirObservationTreatmentInterventionPreferenceService`,
`FhirObservationCareExperiencePreferenceService` and OpenEMR's answers.

- **FH7.145** A preference is a row of
  `patient_treatment_intervention_preferences` or
  `patient_care_experience_preferences`. A search takes the categories
  `treatment-intervention-preference` and `care-experience-preference`, or the
  preference codes; `FH7.30`, `FH7.32` and `FH7.43` apply. They follow the
  observation form entries, treatment first, each the latest first.
- **FH7.146** The resource: `id`; `meta` with the US Core profile and the date;
  `status`, `final` when none; the category; the LOINC code, named by the row
  or by OpenEMR's list; `subject`; `effectiveDateTime`; the value (yes or no,
  words, or a coded answer, LOINC when no system is named); and the note.
- **FH7.147** **Differs from OpenEMR:** a preference can be read by its id, where
  OpenEMR answers `404`; an answer with words and no code is text, not a coding
  that names LOINC; one with nothing written says so (`dataAbsentReason`); and a
  status that is none of FHIR's is `unknown`.

## Observation: occupation and sexual orientation

From `FhirObservationEmployerService`, `FhirObservationPatientService`,
`FhirObservationTrait`, `UuidMapping` and OpenEMR's answers.

- **FH7.148** An occupation is an `employer_data` row with an occupation or an
  industry, its observation's id the row's uuid. A sexual orientation is a
  patient's recorded one, its id kept in `uuid_mapping` as a vital sign's is.
  A search names them by code (`11341-5`, `76690-7`); `FH7.30`, `FH7.32` and
  `FH7.43` apply, as `social-history`.
- **FH7.149** The resource: `id`; `meta` with the US Core profile and when the
  row changed; `status` `final`; category `social-history`; the code; `subject`;
  the recording user (for a sexual orientation, the patient's provider) as
  `performer`, else data-absent; `effective` and `issued`; the answer, coded
  when the list has a code (occupation and industry codes in their CDC code
  systems), else its words; and for an occupation the industry as a
  `component`. Use the employer comparisons in `AP6.98`. Keep both
  `sexual_orientation` and its option id exact as PHP array keys in
  `FhirObservationPatientService::getListOption`.
- **FH7.150** **Differs from OpenEMR:** an industry not in the list keeps its
  words (OpenEMR sends the component with no value); a missing date is
  `_effectiveDateTime` data-absent, where OpenEMR puts the extension where a
  date belongs; `meta.lastUpdated` is the row's, not the time of the request;
  and a sexual orientation's id is made when first asked for, where OpenEMR
  answers nothing until something else has made it.

## Observation: pregnancy and screening history

From `FhirObservationHistorySdohService`, `HistorySdohService`, `UuidMapping`
and OpenEMR's answers.

- **FH7.151** A `form_history_sdoh` row that records a pregnancy status
  (`82810-3`) or intent (`86645-9`) is an observation of each, its id kept in
  `uuid_mapping`. The resource is `FH7.149`'s, with the US Core pregnancy
  profile, the last user to change it as `performer`, and the encounter. A
  sensitive encounter applies (`FH7.33`). Compare both list and option
  ids for `pregnancy_status` and `pregnancy_intent` under `openemr_ci`
  (`SC2.23`), as in `HistorySdohService::search`. `survey` is the observation form
  entries of that category: the screening history's social factors make no
  observation, as in OpenEMR, which maps no id for them.
- **FH7.152** **Differs from OpenEMR:** the encounter is sent and its
  sensitivity applied; `meta.lastUpdated` is the row's; and a search by both
  pregnancy codes answers both, where OpenEMR answers neither.

## Observation: advance directives on file

From `FhirObservationAdvanceDirectiveService`,
`PatientAdvanceDirectiveService` and OpenEMR's answers.

- **FH7.153** Each advance directive document (`FH7.140`) is also an observation
  that one is on file, with the document's id. The resource: `meta` with the US
  Core profile and when the file was revised; the document as supporting
  information; `status` `final`; category `observation-adi-documentation`; the
  code of its category (`78823-2` do not resuscitate, `75320-2` living will,
  `75787-2` power of attorney, else `42348-3`); `subject`; the document's date
  as `effectiveDateTime`; `issued`; the owner with an NPI as `performer`, else
  data-absent; and the value "Yes". `FH7.30`, `FH7.32`, `FH7.33` and `FH7.43`
  apply.
- **FH7.154** **Differs from OpenEMR**, in what a reader would act on:
  - the category the document is filed in says which kind it is, never its file
    name, from which OpenEMR calls a file named "declined living will" a living
    will;
  - a **do not resuscitate order is answered**: OpenEMR gives it a code that its
    own list does not hold, and answers nothing for it;
  - `meta.lastUpdated` and `issued` are the file's revision, not the time of the
    request;
  - a search that names no patient, an export's among them, answers every
    patient's that the reader may see (OpenEMR answers none).

## Observation: smoking

From `FhirObservationSocialHistoryService`, `SocialHistoryService::search`,
`FhirObservationTrait` and OpenEMR's answers.

- **FH7.69** Each patient's latest social history entry (`history_data`) gives a
  smoking status (LOINC `72166-2`) and, when a count is recorded, cigarette
  pack-years (SNOMED `401201003`), each with its own uuid in `uuid_mapping`.
  The `tobacco` column holds, between `|`, a note, the use, its date, the status
  (the list `smoking_status`) and the count. Match the list and option ids
  under `openemr_ci` (`SC2.23`) as in `ListService::getListOption`.
- **FH7.70** Each has `id`, `meta` with the US Core smoking status profile,
  `status` `final`, category `social-history`, its code, `subject`,
  `effectiveDateTime` and `issued` (the entry's date), and the user who made it
  as `performer`. `code`, `patient`, `date`, `_id` and paging as `FH7.61`;
  `FH7.62`'s patient context and category limit apply.
- **FH7.71** **Differs from OpenEMR:** the status is a coded concept with the
  list's title; OpenEMR sends the text `SNOMED-CT:…` unless that code system is
  installed. With no status chosen, the note is sent as text, or nothing;
  OpenEMR sends the column as stored, bars and all, for the status and for
  the pack-years, and answers a pack-years observation with no count recorded,
  where none is answered here. A fraction of a pack is kept.
- **FH7.72** A search of `social-history` answers smoking, the observation form
  entries of that category (`FH7.142`), and `FH7.148` and `FH7.151`.

## Practitioner

From `FhirPractitionerService`, `PractitionerService::search`,
`UsersRowPatientAllowlist` and OpenEMR's answers.

- **FH7.73** A practitioner is a `users` row with an NPI that signs in (has a
  username) or is an address book entry of type `spe`, `ord_lab` or
  `external_provider`. `GET /fhir/Practitioner/:uuid` answers one as
  `FH7.30`; `GET /fhir/Practitioner` takes `_id`, `name`, `family` and `given`
  (each a case-insensitive start), `active` and those of `FH7.322`, in
  `users` id order, paged by `_count` and `_offset`.
- **FH7.74** The resource: `id`; `meta`; `active`; the official name (title as
  prefix), or data-absent; a narrative of the first and last names; the NPI;
  the address; and the home, work and mobile telephone and e-mail.
- **FH7.75** In a patient's context the directory view: only the name,
  `active`, the NPI and the work telephone, never a home address, other
  number or e-mail; only `_id`, `active` and the name parameters filter, any
  other is ignored.
- **FH7.76** **Differs from OpenEMR:** `active=true` and `active=false` select by
  it (OpenEMR finds no one for either), and the narrative is escaped
  (`FH7.16`).
- **FH7.77** `_lastUpdated` as `FH7.313`; `email`, `phone`, `telecom` and the
  address parameters as `FH7.322`. **Not yet:** modifiers: `501`.
- **FH7.322** A staff search by `email` finds the users with that e-mail,
  `phone` the work, home or mobile telephone, and `telecom` any of these, each
  the whole value without regard to case, a system before `|` ignored;
  `address` those whose street, second street line, postal code, city or state
  starts with it (a write keeps an address's lines together in `street`,
  `FH7.209`), and `address-city`, `address-postalcode` and `address-state` the
  one part, from `FhirPractitionerService` and `FhirPersonService`. Values
  joined by commas are any of them, and a parameter given twice holds both
  (`FH7.21`). **Differs from OpenEMR:** an empty value is passed over, as for
  the other parameters; OpenEMR finds no one.

## Organization

From `FhirOrganizationService` and its `Organization/` services,
`AddressBookOrganizationService` and OpenEMR's answers.

- **FH7.78** An organization is, in this order: a facility with a name, NPI or
  CLIA number; an insurance company with a name or CMS id; a procedure
  provider (laboratory) with a name; or an address book entry of type
  `external_org` (`abook_type` compared under `openemr_ci`, `SC2.23`) without a
  username, named by its organization or person.
  `GET /fhir/Organization/:uuid` answers one as `FH7.30`; `GET
  /fhir/Organization` takes `_id`, `name` (a case-insensitive start) and those
  of `FH7.323`, paged by `_count` and `_offset`. A patient's token may read any (`FH7.3`).
- **FH7.79** The resource: `id`; `meta`; `active` (a facility always, an
  insurer unless marked inactive); the name, or data-absent; a narrative of
  it; the NPI, and a facility's CLIA number or an insurer's CMS ids; `type`
  `prov` or `ins`; the address; and work telephone, fax and e-mail. An address
  book entry has no narrative or `type`, and may have a web address.
- **FH7.80** **Differs from OpenEMR:** an address has no `period` (OpenEMR says
  each began a year before the request), and none is sent as `null` when
  there is nothing; the narrative is escaped (`FH7.16`); an unknown parameter
  finds nothing and `_count` and `_offset` page, where OpenEMR ignores all
  three and answers every organization.
- **FH7.81** `_lastUpdated` as `FH7.313`; `email`, `phone`, `telecom` and the
  address parameters as `FH7.323`. **Not yet:** modifiers: `501`.
- **FH7.323** `email`, `phone` and `telecom` (either) are a whole value without
  regard to case, a system before `|` ignored; `address`, `address-city`,
  `address-postalcode` and `address-state` a case-insensitive start. **As
  OpenEMR does**, each kind of organization takes only the parameters its
  service has and passes over the rest, so that a search by one it lacks
  answers every one of that kind: a facility the e-mail, telephone and its
  street, postal code, city, state and country; an insurance company only
  the address, its two lines, postal code, city, state and country; a
  laboratory none of them; an address book entry the e-mail, telephone and
  its two street lines, postal code, city and state
  (`FhirOrganizationService` and the services it maps,
  `MappedServiceTrait`).

## Location

From `FhirLocationService`, `LocationService`, `PlaceOfServiceEnum` and
OpenEMR's answers.

- **FH7.82** A location is a patient's home, a facility, or a user's home, in
  that order, each with its own uuid in `uuid_mapping`, made where there is
  none. As in `UuidMapping::createMissingResourceUuidsStep` and
  `LocationService`, match `target_uuid` by UUID and `resource` against
  `Location` under `openemr_ci` (`SC2.23`). Use that same comparison
  when joining locations to encounters, appointments, immunizations and
  practitioner roles. `GET /fhir/Location/:uuid` answers one as `FH7.30`; `GET
  /fhir/Location` takes `_id`, `name` and those of `FH7.324`, paged by
  `_count` and `_offset`.
- **FH7.83** The resource: `id`; `meta`; `status` `active`; the facility's name,
  or "Home Address"; a facility's NPI and place of service; the physical
  address and telephone, fax, e-mail and web address; and the primary
  business entity as `managingOrganization`.
- **FH7.84** A home's address and contacts are sent only to staff with
  `patients/demo` for a patient's, `admin/users` for a user's. In a patient's
  context there are only that patient's home, in full, and the facilities:
  no other home exists to it.
- **FH7.85** **Differs from OpenEMR:** an address has no `period` (`FH7.80`);
  `_count` and `_offset` page. A read of a uuid that names no location is
  `404`, where OpenEMR answers `400`.
- **FH7.86** `_lastUpdated` as `FH7.313`; the address parameters as
  `FH7.324`. **Not yet:** modifiers: `501`.
- **FH7.324** `address` is a case-insensitive start of the street, city, postal
  code or state, and `address-city`, `address-postalcode` and `address-state`
  of the one part, as `FhirLocationService` searches `LocationService`'s
  locations; a user's second street line is not searched. **Differs from
  OpenEMR:** a home whose address the caller may not see (`FH7.84`) is not
  found by it; OpenEMR finds it and leaves the address out.

## Procedure

From `FhirProcedureService`, its `Procedure/` services,
`ProcedureService::search`, `SurgeryService::search` and OpenEMR's answers.

- **FH7.87** A procedure is an active order with a code whose title is not
  `laboratory_test` (one with no title is not taken either), by its order's
  uuid; or a `surgery` entry of `lists`. As in
  `FhirProcedureOEProcedureService`, the title exclusion is byte-exact
  (`NOT_EQUALS_EXACT`). The procedure code join uses `FH7.93`'s comparison.
  `SurgeryService::search` compares `lists.type` with `surgery` and
  `lists.user` with the recorder's username under `openemr_ci` (`SC2.23`).
  Orders come first. `GET
  /fhir/Procedure/:uuid` answers one as `FH7.30`; `GET /fhir/Procedure` takes
  `_id`, `patient` and `date`, paged by `_count` and `_offset`. `FH7.32` and
  `FH7.33` apply, a surgery by the encounter it is linked to.
- **FH7.88** An order: `basedOn` its `ServiceRequest`; `status` `preparation`
  without a report, `in-progress` while a result is not `final`, else
  `completed`, `unknown` when that has no date; performed on the report's date,
  else the order's; the standard code, else the name, else data-absent;
  `subject`, `encounter`, the provider as `performer`, the diagnoses as
  `reasonCode` and the report's notes.
- **FH7.89** A surgery: `subject`, `encounter`, `status`, its codes, the date it
  was performed, the comments, and the entering user with an NPI as
  `recorder`.
- **FH7.90** **Differs from OpenEMR:** a surgery keeps its name, as the code's
  text; OpenEMR drops it, so a surgery without codes arrives unnamed. Its
  encounter is the linked one (OpenEMR matches the encounter number against
  the wrong column), and no `recorder` is named without an entering user.
  `_count` and `_offset` page.
- **FH7.91** A surgery's `status` is `completed` when it has an end date or
  began before today, else `in-progress`. **Differs from OpenEMR**, which
  says `completed` only with an end date, so most past surgeries, recorded
  with a date alone, are reported as still going on. Decided by the
  maintainer, 2026-12-10.
- **FH7.92** `_lastUpdated` as `FH7.313`. **Not yet:** `code`, modifiers: `501`.

## DiagnosticReport: laboratory

From `FhirDiagnosticReportService`, `FhirDiagnosticReportLaboratoryService`,
`ProcedureService::search` and OpenEMR's answers.

- **FH7.93** A laboratory report is a report of an active order's code whose
  title is `laboratory_test`. Match the title token under `openemr_ci`
  (`SC2.23`), as in `FhirDiagnosticReportLaboratoryService`. A title
  differing only in case can therefore appear here and in `FH7.87`.
  Use that collation for `procedure_order_code.procedure_code` against
  `procedure_type.procedure_code`. Filter result links as in `FH7.65`.
  `GET /fhir/DiagnosticReport/:uuid` answers one as
  `FH7.30`; `GET /fhir/DiagnosticReport` takes `_id`, `category`, `code` (`FH7.327`), `patient` and `date`;
  `category=LAB` is these, and a search naming none is the clinical note
  reports (`FH7.128`) and then these, paged by `_count` and `_offset`. `FH7.32` and `FH7.33`
  apply.
- **FH7.94** The resource: `id`; `meta` with the US Core profile; `basedOn` the
  order; `status`; category `LAB`; the panel's code and name; `subject`,
  `encounter`, `effectiveDateTime` and `issued`; the laboratory, else the
  primary business entity, and its director with an NPI as `performer`; the
  ordering provider as `resultsInterpreter`; and each result's observation
  (`FH7.65`) with its name.
- **FH7.95** **Differs from OpenEMR**, which answers **every report as
  `final`**: the status is the report's (`prelim` `preliminary`, `correct`
  `corrected`, `cancel` `cancelled`, `error` `entered-in-error`, `final` and
  `review` `final`, else `unknown`). Also: a panel with no standard code keeps
  its name (OpenEMR sends "unknown"); every report of an order is answered
  (OpenEMR keeps one of each order); and the laboratory is named even when its
  director has no NPI.
- **FH7.96** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`.
- **FH7.327** `code`, as `FhirDiagnosticReportService::getAll` and its two
  services read it. With no `category`, the parameter's whole first value,
  after its last `|` and before any comma is split, chooses the kind: a code
  in the list `Clinical_Note_Type` (LOINC when it has no type) is the
  clinical note reports, any other the laboratory reports. A note report
  matches when its `code` is a value's code with `LOINC:` before it, typed by
  the value's system; a laboratory report when its panel's `standard_code` is
  the code (with the LOINC system or none) or the code typed by its system;
  `unknown` selects panels with a null or space-only standard code, taking
  precedence over other alternatives in that parameter. Compare the
  `Clinical_Note_Type` list id under `openemr_ci` (`SC2.23`). Compare
  its `notes` and the note and panel codes under the same collation after
  removing trailing spaces. Each repeated parameter must match, with
  alternatives within it. An empty `code` finds nothing.

## DiagnosticReport: clinical notes

From `FhirDiagnosticReportClinicalNotesService`, `ClinicalNotesService::search`
and OpenEMR's answers.

- **FH7.128** A clinical note report is a `form_clinical_notes` row, with its
  `clinical_notes` form, whose category is in the list
  `Clinical_Note_Category` with a code. As in `ClinicalNotesService::search`,
  use `openemr_ci` (`SC2.23`) for `forms.formdir`, the category list and
  option ids, and the author's nonempty username. A null, empty or
  space-only category code counts as missing (`SearchModifier::MISSING`).
  As in `FhirDiagnosticReportClinicalNotesService::supportsCategory` and
  its token filter, compare the requested category with `LOINC:` prepended
  against the option's `notes` as in `FH7.327`.
  A search takes `category` as that code,
  with or without the LOINC system, by note id. `FH7.30`, `FH7.32` and
  `FH7.33` apply.
- **FH7.129** The resource: `id`; `meta` with the US Core profile and when the
  note changed; `status` `final`; the category and its name; the note's codes,
  else unknown; `subject`, `encounter`, `effectiveDateTime` and `issued` from
  the note's date; the author as `performer` and `resultsInterpreter` (a
  practitioner with an NPI, else the author's facility, else the primary
  business entity); and the text as `presentedForm`, else data-absent.
- **FH7.130** **Differs from OpenEMR:**
  - a note of a deleted form, or marked inactive, is not answered, where OpenEMR
    answers it as `final`;
  - a note with no author is not attributed to whichever user has a blank
    username, nor listed once for each;
  - a note without a date has no `effectiveDateTime`.
- **FH7.131** **Not yet:** a category that is neither `LAB` nor a note's is
  `501`; `media` and `result` links of a note; searching by both kinds of
  category at once.

## DocumentReference: clinical notes

From `FhirDocumentReferenceService`, `DocumentReference/FhirClinicalNotesService`
and OpenEMR's answers.

- **FH7.132** A clinical note document is a note of `FH7.128`'s table and form
  that is not a note report: it has no category, or one without a code.
  `GET /fhir/DocumentReference/:uuid` answers one as `FH7.30`; `GET
  /fhir/DocumentReference` takes `_id`, `category`, `type` (`FH7.328`), `patient` and `date`;
  `category=42348-3` is the advance directives (`FH7.140`),
  `category=clinical-note` is these, the latest first, and a search naming no
  category is these and then the filed documents (`FH7.136`), paged by `_count` and `_offset`. In a
  patient's context, only that patient's (`FH7.32`). Staff need `admin/super`
  (`FH7.1`), which holds every sensitivity.
- **FH7.133** The resource: `id`, and it as an identifier; `meta` with the US
  Core profile and when the note changed; `status` `current`; the note's codes
  as `type`, else unknown; category `clinical-note`; `subject`; `date`; as
  `author` a practitioner with an NPI when one wrote it, and the primary
  business entity; that entity as `custodian`; the text as `content`, else
  data-absent; and the encounter, with its start, as `context`.
- **FH7.134** **Differs from OpenEMR:**
  - a note of a deleted form, or marked inactive, is not answered, where OpenEMR
    answers it as `current`;
  - a note with no author is not attributed to a user with a blank username;
  - a note whose category has no code is answered here, where OpenEMR answers it
    neither as a document nor as a report;
  - `meta.lastUpdated` is when the note changed, not its date.
- **FH7.135** `_lastUpdated` as `FH7.313`. **Not yet:** any category but
  `clinical-note` and `42348-3`, or both at once, is `501`; a `type` sent to the
  filed documents (`FH7.328`), modifiers: `501`; `$docref`.
- **FH7.328** `type`, as `FhirDocumentReferenceService::getAll` reads it: with
  `category=clinical-note`, or with no category when its first code is a note
  type's (chosen as `FH7.327`), it is these documents, each matching when its
  `code` is one of the values as `FH7.327` compares a note report's; with
  `category=42348-3` it finds nothing, as OpenEMR's directive service takes no
  `type`; an empty `type` finds nothing. **Not yet:** any other `type` goes,
  in OpenEMR, to the filed documents, whose service reads it as a date compared
  with the text of their category codes; that is a decision for the maintainer
  (`tasks.md`), and is `501` until it is made. The capability statement does
  not name `type` for that reason.

## DocumentReference and Binary: filed documents

From `DocumentReference/FhirPatientDocumentReferenceService`,
`DocumentService::search`, `FhirDocumentRestController`, `Document` and
OpenEMR's answers.

- **FH7.136** A filed document is a `documents` row of a patient, neither deleted
  nor past its expiry. Reading and searching are `FH7.132`'s; filed documents
  follow the notes, by document id.
- **FH7.137** The resource: `id`, and it as an identifier; `meta` with when the
  file was revised; `status` `current`; `type` unknown; each category it is
  filed in, by name and with its codes, else data-absent; `subject`; `date`;
  the owner with an NPI as `author`, else the primary business entity; that
  entity as `custodian`; the encounter as `context`; and `content`: the URL of
  its `Binary`, the media type and the name.
- **FH7.138** `GET /fhir/Binary/:uuid` answers the file, decrypted, as an
  attachment of its name and media type, with the headers of the standard API's
  download (`AP6.94`). Staff need `admin/users` (`FH7.1`), the access of every
  category the document is filed in (`401` without), and its encounter's
  sensitivity; a patient's token gets only that patient's. No such document, a
  deleted or expired one, one of no patient or another's, and one whose file
  cannot be read are `404` with no body.
- **FH7.139** **Differs from OpenEMR:**
  - a deleted document is not answered (OpenEMR answers it as
    `entered-in-error`, with a link that does not work);
  - a document filed in no category is answered;
  - a document in several categories is one resource;
  - the length sent is the file's, not the size stored in the database, and a
    name with other than ASCII letters is still named;
  - a document of another patient is `404`, not `401`;
  - a sensitive encounter hides its file from staff without that sensitivity.
  The files of an export are `FH7.341`'s. **Not yet:** documents kept in
  CouchDB (`501`).
- **FH7.140** An advance directive is a filed document in a category coded
  `LOINC:42348-3`, `64298-3` (power of attorney), `84095-9` (do not
  resuscitate), `86533-7` (living will) or `104144-1` (mental health). It is a
  filed document (`FH7.136`–`FH7.139`) with: the US Core advance directive
  profile; an `urn:uuid:` identifier; category `42348-3`; its kind as `type`;
  and, when the patient's directives were verified by a user with an NPI, that
  user as `authenticator` with the time. They follow the other filed documents,
  the latest first (`PatientAdvanceDirectiveService::search`).
- **FH7.141** **Differs from OpenEMR:** the verification, which is recorded for
  the patient and not for a document, is given only to a directive that had not
  changed since; and `meta.lastUpdated` is when the file was revised, not the
  time of the request.

## Coverage

From `FhirCoverageService`, `InsuranceService::search` and OpenEMR's answers.

- **FH7.158** A coverage is an `insurance_data` row whose patient and insurer
  exist. `GET /fhir/Coverage/:uuid` answers one as `FH7.30`; `GET
  /fhir/Coverage` takes `_id` and `patient`, in OpenEMR's order (patient, rank,
  those still open first), paged by `_count` and `_offset`. In a patient's
  context, only that patient's (`FH7.32`). Staff need `admin/super` (`FH7.1`).
- **FH7.159** The resource: `id`; `meta` with the US Core profile and the start;
  the member number (the policy number, else data-absent) and any policy type
  as identifiers; `status`; `type` (the insurer's source of payment, else a
  kind from its type); `subscriberId`; `beneficiary`; `dependent` when the
  subscriber is not the patient; `relationship`, else unknown; `period`; the
  insurer as `payor`; the group and plan as `class`; the rank as `order`; and a
  copayment of at least a cent in USD. Nothing else of the subscriber.
- **FH7.160** **Differs from OpenEMR:** a policy whose end has passed is
  `cancelled` whether or not it has a start (OpenEMR calls one without a start
  `active`).
- **FH7.161** `_lastUpdated` as `FH7.313`, on the day the policy starts.
  `payor` and `type` as `FH7.331`. **Not yet:** `status`, modifiers: `501`
  (OpenEMR's `status` names a column `insurance_data` lacks, and fails).
  Creating and updating: `FH7.275`–`FH7.279`.
- **FH7.331** As `FhirCoverageService` defines them: `payor` matches a policy
  whose insurer's id, as stored, is one of the values whole (so
  `Organization/9851` matches none), and `type` one whose rank (`primary`,
  `secondary`, `tertiary`) is; each value typed by its system as `FH7.330`
  types one, compared as MySQL compares text; an empty one finds nothing.

## Appointment

From `FhirAppointmentService`, `AppointmentService::search` and OpenEMR's
answers.

- **FH7.162** An appointment is a calendar entry of a patient who exists.
  `GET /fhir/Appointment/:uuid` answers one as `FH7.30`; `GET
  /fhir/Appointment` takes `_id`, `patient` and `date` (the day), by event
  number, paged by `_count` and `_offset`. In a patient's context, only that
  patient's (`FH7.32`).
- **FH7.163** The resource: `id`; `meta` with when it changed; `status` from
  OpenEMR's status code (`pending` for one not listed); the calendar category
  as `appointmentType`; `start` (the day's start when no time is set) and
  `end`; and as participants the patient, the provider (a `Practitioner` with
  an NPI, else a `Person`) and the facility's location. The comment is not
  sent, as OpenEMR's search does not read it.
- **FH7.164** **Differs from OpenEMR:** a calendar entry with no patient, such as
  a break or a holiday, is not an appointment; the category's code system is
  one address, where OpenEMR's holds the id of a single appointment read; an
  entry never changed has no `lastUpdated`; and a patient's search finds an
  entry whose patient number has a leading zero, as a read of it names that
  patient (OpenEMR's search misses it).
- **FH7.165** **Not yet:** a repeating appointment is answered once, on its first
  day, **as OpenEMR does**, so its later days are not seen; modifiers: `501`. `_lastUpdated` as `FH7.313`.

## Provenance

From `FhirProvenanceService`, each service's `createProvenanceResource` and
OpenEMR's answers.

- **FH7.166** A provenance is derived from another resource; its id is
  `<Type>-PSK-<id>` (or `<Type>:<id>`), for the resources read here that have an
  author or a record of change. `GET /fhir/Provenance/:id` answers one; `GET
  /fhir/Provenance?_id=` answers those named. The resource: `id`; `target`;
  `recorded`, the target's `meta.lastUpdated`, else data-absent; and two agents
  on behalf of the primary business entity: the `author`, whom the target names
  (else that entity), and that entity as `transmitter`. Without a primary
  business entity there is none (`404`). An id naming no known resource is
  `400`.
- **FH7.167** The target is read **as the caller would read it**: it needs their
  scope for the target as well as for `Provenance` (`401` without), and the
  patient context, access and category limits of the target apply (`404` when
  the target would not be answered).
- **FH7.168** **Differs from OpenEMR**, which asks only for the `Provenance`
  scope (`FH7.167`); and answers `404` for the provenance of an observation it
  cannot read by id (`FH7.144`). **Not yet:** a search by anything but `_id`:
  `501`.
- **FH7.307** A search (`GET /fhir/<Type>`, `Provenance` apart) takes
  `_revinclude` as `FhirServiceBase::getAll` reads it: the last one given
  counts, and the parameter is then dropped whatever it says, so a value but
  `Provenance:target` finds what the search finds without it.
- **FH7.308** With `_revinclude=Provenance:target`, each resource found is
  followed in the `Bundle` by its provenance (`FH7.166`), its `fullUrl` the
  search's address and the provenance's id, and `total` counts both. A
  `Questionnaire` has one too, its author the primary business entity; a
  `Person` search that finds anyone is `500` "provenance record is not
  supported in this resource"; other resources have none. **Differs from
  OpenEMR:** provenances are included only for a caller who may read them
  (`FH7.167`); without that scope the search is answered as if none was asked
  for. OpenEMR includes them for anyone.
- **FH7.309** With `_count`, OpenEMR pages the resources and then keeps only
  the first `_count` entries, resources and provenances together, so a page
  of three holds two resources and one provenance. This is kept.
- **FH7.310** **Differs from OpenEMR:** with `_count`, the searches OpenEMR
  answers in parts (`Condition`, `DiagnosticReport`, `DocumentReference`,
  `Observation` and `Procedure`) are paged whole, as `FH7.311` pages them:
  the first `_count` entries, resources and provenances together. OpenEMR
  keeps the first `_count` of each part.
- **FH7.311** **Differs from OpenEMR:** every search pages its whole answer,
  in its order: `_offset` skips that many resources, then `_count` keeps
  that many. OpenEMR's searches but `Patient`, `Task` and `ServiceRequest`
  ignore `_offset`, so every page is the first, and those it answers in
  parts, such as `Condition`, `Organization` and `QuestionnaireResponse`,
  keep `_count` of each part.
- **FH7.313** `Encounter`, `AllergyIntolerance`, `Immunization`,
  `Practitioner`, `CareTeam`, `RelatedPerson`, `Device`, `Specimen`,
  `Coverage`, `Appointment`, `Medication`, `PractitionerRole`, `Person`,
  `Task`, `Media`, `Goal`, `CarePlan`, `MedicationRequest`, `ServiceRequest`,
  `Procedure`, `MedicationDispense`, `Condition`, `DocumentReference`,
  `DiagnosticReport`, `Organization` and `Location` searches take
  `_lastUpdated`, read as `FH7.312`, on the column OpenEMR's service names
  (`form_encounter.last_update`,
  `lists.modifydate`, `immunizations.update_date`, `users.last_updated`,
  `care_teams.date_updated`, `contact_relation.updated_date`,
  `procedure_specimen.updated_at`, `insurance_data.date`,
  `openemr_postcalendar_events.pc_time`, `drugs.last_updated`, the role
  code's `facility_user_ids.last_updated`, `task.last_modified`,
  `documents.date`, `prescriptions.date_modified` or a listed medication's
  `lists.modifydate`, an order's `procedure_order.date_ordered` or a
  referral's later of its date and its task's change, a procedure order's
  report date else its order date (as `date` reads it), a surgery's
  `lists.modifydate`, `drug_sales.sale_date`, a condition's
  `lists.modifydate` of every kind, a clinical note's
  `form_clinical_notes.date` or a filed document's `documents.date`, a note
  report's `form_clinical_notes.last_updated` or a laboratory report's
  `procedure_report.date_report`, every kind of organization's
  `last_updated`, a facility's or user's `last_updated` and a patient home's
  `patient_data.date`, and for a goal or care plan each line's
  `form_care_plan.date`, so that one holds only its lines that meet it),
  compared as OpenEMR's SQL compares it: a record with no such time is not
  found, and a parameter given twice holds both
  times (`FH7.21`). Its modifiers are `501`.
- **FH7.314** **As OpenEMR does:** a `Questionnaire` search with
  `_lastUpdated`, whatever its value or modifier, finds nothing, as
  OpenEMR's questionnaire forms know no such parameter; a
  `QuestionnaireResponse` search ignores it.
- **FH7.315** A `ValueSet` search takes `_lastUpdated`, read as `FH7.312`, as
  `FhirValueSetService` compares it: a list meets it when its own
  `last_updated` or its options' latest `last_updated` does. Searched by
  change with no `_id`, `appointment-type` is answered when one of the
  calendar's categories meets it on `pc_last_updated`; **as OpenEMR does**,
  one that names `appointment-type` in `_id` has it whatever the change.
  Modifiers are `501`.
- **FH7.316** A `Group` search takes `_lastUpdated`, read as `FH7.312`, as
  `GroupService::searchPatientProviderGroups` compares it: a group is found
  when a patient in it last changed then (`patient_data.last_updated`), and
  is answered whole, with every member.
- **FH7.317** An `Observation` search takes `_lastUpdated`, read as `FH7.312`,
  each kind on the column OpenEMR's service for it names: vital signs on the
  form's `last_updated`, laboratory results on the report's date, smoking on
  the history entry's `date`, observation form entries on theirs, stated
  preferences on `effective_datetime`, occupations on `employer_data.date`,
  pregnancy screenings on `updated_at` and sexual orientation on
  `patient_data.date`. **As OpenEMR does**, advance directives are answered
  whatever it says. **Differs from OpenEMR:** an average blood pressure
  changed with its latest reading (its `meta.lastUpdated`); OpenEMR's
  changed when it stored the average (`FH7.157`).
- **FH7.318** `_sort` orders a `Patient` search as `FhirPatientService` and
  `PatientService` do: the last one given, a list of parameters, each
  descending when it begins with `-`, ordering by those of its columns that
  `PatientService` allows (`identifier` the patient number, `name` the
  first, middle and last names and title, `birthdate`, `gender`, `address`
  the street, postal code, city and state, `address-city`,
  `address-postalcode`, `address-state`, `email`, `family`, `given`,
  `phone` the numbers, `telecom` the email then the numbers, `_lastUpdated`).
  Sort the `patient_data` text columns of `FH7.18` and `FH7.319` under
  `openemr_ci` (`SC2.23`), omitting `ss`, `street_line_2` and `email_direct`.
  Nulls come first going up. Sort before taking the page. A parameter
  with none is passed over. Patients alike in all of them are in uuid order.
  **As OpenEMR does**, every other search ignores `_sort`. **Differs from
  OpenEMR:** a sort by `_id` is passed over, where OpenEMR answers an error.
  A modifier of `_sort` is `501` on the patient search.
- **FH7.348** A search parameter that names another resource (`patient`,
  `subject`, `encounter`, `practitioner`, `generalPractitioner`, `focus`, `owner`,
  `requester` and `part-of`) takes a resource type as its modifier, as FHIR
  defines it: `patient:Patient=<uuid>` is `patient=Patient/<uuid>`, whatever
  the "Not yet" notes on modifiers say. A value that names its type keeps it.
  **Differs from OpenEMR:** `FHIRSearchFieldFactory` drops any modifier of
  such a parameter, so another type, as `patient:Group`, finds what
  `patient` finds, and `:missing` is not told from it; here the first finds
  nothing and the second is left to each search's own rule.

## Medication

From `FhirMedicationService`, `DrugService::search` and OpenEMR's answers.

- **FH7.169** A medication is a `drugs` row, not a patient's record. `GET
  /fhir/Medication/:uuid` answers one as `FH7.30` to any caller the route
  allows, a patient's token included; `GET /fhir/Medication` takes `_id`, by
  drug number, paged by `_count` and `_offset`, and a patient's token is
  `401`.
- **FH7.170** The resource: `id`; `meta` with when the entry changed; `status`
  `active` or `inactive`; `code`: the drug's code (RxNorm when it names no type)
  and always its name as `text`; the form's name as `form.text`; and as `batch`
  the lot and expiry when exactly one lot is in stock. Match `drug_form`
  and `drugs.form` against the list and option ids under `openemr_ci`
  (`SC2.23`), as for the dispense in `FH7.173`.
- **FH7.171** **Differs from OpenEMR:**
  - the name is always sent: OpenEMR sends nothing to identify a drug that has
    no code;
  - no code is taken from a patient's prescription, which OpenEMR then shows to
    anyone reading the drug;
  - the form is sent (OpenEMR builds it and leaves it off), as the list's word,
    with no code guessed from its number;
  - a drug with several lots names none, where OpenEMR picks one and may list
    the drug once for each;
  - the search is in drug number order: OpenEMR's `DrugService::search` has
    no order, so its pages hold whichever drugs the database gives first.
  `_lastUpdated` as `FH7.313`. **Not yet:** other parameters. Creating and
  updating: `FH7.258`–`FH7.261`.

## MedicationDispense

From `FhirMedicationDispenseLocalDispensaryService`, `DrugSalesService::search`
and OpenEMR's answers.

- **FH7.172** A dispense is a `drug_sales` row of `trans_type` 1 (a sale; not a
  purchase, return, transfer or adjustment). `GET
  /fhir/MedicationDispense/:uuid` answers one as `FH7.30`; `GET
  /fhir/MedicationDispense` takes `patient` and `_id`, newest first, paged. A
  patient's token is held to that patient.
- **FH7.173** The resource: `id`; `meta` with the billing time, else the sale
  day; `status` `completed`; the drug's codes, NDC number and name (else
  data-absent); `subject`; `context` and `authorizingPrescription` when the visit
  and prescription are the same patient's; the dispensing practitioner and the
  primary business entity as `performer`s; `type` when the kind of fill was
  recorded; `quantity` in the drug's form when not zero; `whenHandedOver`, the
  day; the note; and `dosageInstruction` from the prescription as `FH7.56`.
  Use `openemr_ci` (`SC2.23`) to match the dispenser's username and
  both the list and option ids for drug form, route, unit and interval
  (`DrugSalesService::search`). Apply the same comparisons to the
  `act_pharmacy_supply_type` option for the recorded fill (`FH7.174`).
- **FH7.174** **Differs from OpenEMR:**
  - a prescription or visit of **another patient** is not linked, nor its
    dosage shown;
  - the sale's note is sent (OpenEMR sends an empty one);
  - `type` is what was recorded: OpenEMR calls every dispense a first fill;
  - `whenHandedOver` is the day, without an invented midnight;
  - a code with no type is RxNorm; the written instructions and timing are as
    for `MedicationRequest`; and no empty `route` is sent.
  `_lastUpdated` as `FH7.313`. **Not yet:** other parameters.

## PractitionerRole

From `FhirPractitionerRoleService`, `PractitionerRoleService::search` and
OpenEMR's answers.

- **FH7.175** A role is a `facility_user_ids` row of `provider_id`: a user at a
  facility, with the role and specialty codes beside it. `GET
  /fhir/PractitionerRole/:uuid` answers one as `FH7.30`; `GET
  /fhir/PractitionerRole` takes `_id`, `practitioner` and `specialty`, paged by
  `_count` and `_offset`. As a directory entry it is the same for every caller
  the route allows. Compare `field_id`, the list and option ids for role
  and specialty, and the `specialty` token under `openemr_ci` (`SC2.23`).
  Ignore an empty role code. As in `PractitionerRoleService::search`, read
  the stored codes with the titles from the lists.
- **FH7.176** The resource: `id`; `meta`; `active` `false` for a user no longer
  active; the practitioner and organization with their names; the role and
  specialty as provider taxonomy codes; the facility's `Location`; and the
  user's work telephone, fax, e-mail and web address.
- **FH7.177** **Differs from OpenEMR:**
  - `location` is the facility's, where the role is performed;
  - the e-mail is sent whether or not the user has a fax number;
  - a user who is no longer active is said to be;
  - `meta.lastUpdated` is when the role or its codes changed, never the time of
    asking.
  `_lastUpdated` as `FH7.313`, on when the role's code changed. Creating and
  updating: `FH7.250`–`FH7.253`.

## Person

From `FhirPersonService`, `UserService::search`, the routes and OpenEMR's
answers.

- **FH7.178** A person is any `users` row. `GET /fhir/Person/:uuid` answers one
  as `FH7.30`; `GET /fhir/Person` searches as `FH7.73` does, with `FH7.77`. Staff
  need `admin/users`, except to read **their own** entry; a patient's token is
  `401`.
- **FH7.179** The resource: `id`; `meta`; `active`; the official name, or
  data-absent; a narrative of it; the address, without a `period`; and the home,
  work and mobile telephone and e-mail.
- **FH7.180** **Differs from OpenEMR:** no address is sent where there is none
  (OpenEMR sends `null`), nor an invented start a year ago, nor an empty
  e-mail; and the narrative is escaped (`FH7.16`).

## Group

From `FhirPatientProviderGroupService`,
`GroupService::searchPatientProviderGroups` and OpenEMR's answers.

- **FH7.181** A group is the patients of one user who has an NPI, under the uuid
  `uuid_mapping` gives that user, made where there is none. Compare
  `resource` with `Group` under `openemr_ci` (`SC2.23`) both when creating
  missing mappings and when reading the group, as in `UuidMapping` and
  `GroupService::searchPatientProviderGroups`. `GET
  /fhir/Group/:uuid` answers one as `FH7.30`; `GET /fhir/Group` takes `_id` and
  `patient` (the groups holding them), paged. Staff need `admin/users`; a
  patient's token is `403`.
- **FH7.182** The resource: `id`; `meta` with when the group or a member last
  changed; `type` `person`; `actual` `true`; the practitioner's name and
  "Patients" as `name`; and each patient as a `member`.
- **FH7.183** **Differs from OpenEMR:** `type` and `actual`, which FHIR requires,
  are sent. `_lastUpdated` as `FH7.316`; `$export` as `FH7.332`.

## Task

From `FhirTaskService`, `TaskService::search` and OpenEMR's answers. A client
acting for an address book entry has only the tasks it owns (`FH7.344`).

- **FH7.184** A task is a `task` row. `GET /fhir/Task/:uuid` answers one as
  `FH7.30`; `GET /fhir/Task` takes `_id`, `patient` and `subject`, `status`, `code`
  (a code, with or without its system), `focus`, `owner`, `requester` and
  `part-of` (a uuid, or `Type/uuid`), in task order, paged. Staff need
  `patients/med`; a patient's token finds only the tasks `for` that patient.
- **FH7.185** The resource: `id`; `meta` with the task's version and when it
  changed; `status`; `intent`; `statusReason` and `businessStatus` as text;
  `priority`; `code` when it has a system; `description`; `for`, `focus`,
  `requester`, `owner` and `partOf`; `authoredOn`; `lastModified`; and the
  `input` and `output` in order, each by the kind of value it holds.
- **FH7.186** **Differs from OpenEMR:** a code is not given itself as its
  display. `_lastUpdated` as `FH7.313`; `authored-on` as `FH7.325`. Creating
  and updating: `FH7.301`–`FH7.306`.
- **FH7.325** A task's `authored-on` (its `authored_on`) and a response's
  `authored` (its `create_time`) are read and compared as `_lastUpdated` is
  (`FH7.312`, `FH7.313`), as `FhirTaskService` and
  `FhirQuestionnaireResponseService` define them: the prefixes, a period of a
  year down to a fraction of a second, a zone moved to the server's time,
  values joined by commas any of them, and a value that is no date `400`. A
  record with no such time is not found. Modifiers: `501`.

## Media

From `FhirMediaService`, `DocumentService::search` and OpenEMR's answers.

- **FH7.187** A medium is a filed document (`FH7.136`) of a patient whose media
  type is an image or video: `application/dicom`, `image/jpeg`, `image/png`,
  `image/gif`, `image/bmp`, `image/tiff`, `video/mp4` or `video/quicktime`. `GET
  /fhir/Media/:uuid` answers one as `FH7.30`; `GET /fhir/Media` takes `_id`,
  `patient`, `content-type` (one of the types) and `title` (a case-insensitive
  start), by document id, paged. Staff need `patients/demo` and the access
  `FH7.138` asks for the file; a patient's token finds only that patient's.
- **FH7.188** The resource: `id`; `meta` with when the file was revised;
  `status` `completed`; `subject`; and `content` with the media type, the title
  and the URL of its `Binary`.
- **FH7.189** **Differs from OpenEMR:** a deleted or expired document is not
  answered (OpenEMR calls it `entered-in-error`, as `FH7.139`); the URL is whole,
  where OpenEMR's has no host; and staff are not shown a medium of a category
  or visit they may not have.

## Questionnaire

From `FhirQuestionnaireService`, `FhirQuestionnaireFormService`,
`QuestionnaireItemNormalizer` and OpenEMR's answers.

- **FH7.190** A questionnaire is a row of `questionnaire_repository`. `GET
  /fhir/Questionnaire/:uuid` answers one as `FH7.30`, except that an unknown id
  is `404` with `{"error":"Not Found"}`; `GET /fhir/Questionnaire` takes `_id`,
  `title` (a case-insensitive start) and `questionnaire-code`, by id, paged. It
  is a definition, no patient's: it needs only the scope, whoever asks.
- **FH7.191** The resource is the stored FHIR JSON with its `id`, `meta` (the
  version and when it was modified) and `url` (the source URL, when there is
  one) set. In each item a list that is JSON text is the list, empty text is
  nothing, and other text is dropped, as are items that are not objects.
- **FH7.192** **Differs from OpenEMR:** `versionId` is text, as FHIR has it
  (OpenEMR sends a number); `lastUpdated` is when the row was modified, not the
  time of asking; a row whose stored JSON cannot be read still has its `status`
  and `title` from the row (OpenEMR sends neither, which FHIR requires); and an
  unknown or malformed id is answered as JSON (OpenEMR's body says
  `text/html`). `_lastUpdated` as `FH7.314`. **Not yet:** other parameters,
  and creating and updating.

## QuestionnaireResponse

From `FhirQuestionnaireResponseService`, `FhirQuestionnaireResponseFormService`,
`QuestionnaireResponseService::search` and OpenEMR's answers.

- **FH7.193** A response is a `questionnaire_response` row. `GET
  /fhir/QuestionnaireResponse/:uuid` answers one as `FH7.30`, except that an
  unknown id is `404` with `{"error":"Not Found"}`; `GET
  /fhir/QuestionnaireResponse` takes `_id`, `patient` and `questionnaire` (a
  repository uuid, or `Questionnaire/uuid`), newest first, paged. Staff need
  `patients/med`, and a visit's sensitivity hides the responses made in it
  (`FH7.33`); a patient's token finds only that patient's.
- **FH7.194** The resource is the stored FHIR JSON with its `id`, `meta`, `status`
  (`completed`, `amended`, `entered-in-error` and `stopped` as stored, any other
  `in-progress`), `subject`, `authored`, the `questionnaire` URL with its name as
  display, and the `encounter` set. The `source` is the practitioner who entered
  it; else a caregiver the stored JSON names; else, where no user entered it,
  the patient. The visit is the response's own, else the one its assessment
  form is filed under, and in either case the patient's. For the fallback
  compare `response_id` and the directory `questionnaire_assessments`
  under `openemr_ci` (`SC2.23`) as in `QuestionnaireResponseService::search`.
  Use only an undeleted form whose patient matches both the assessment
  and the response, to avoid attributing a visit across patients.
- **FH7.195** **Differs from OpenEMR:** `versionId` is text, and `lastUpdated` is
  when the row was last updated, not the time of asking; the `questionnaire` URL
  names the questionnaire by the id its own `Questionnaire` is read by (OpenEMR's
  names its text id); the practitioner who entered the response is its source
  (OpenEMR leaves it out); the visit is sent (OpenEMR's is lost); and an unknown
  or malformed id is answered as JSON. `_lastUpdated` as `FH7.314`;
  `authored` as `FH7.325`. **Not yet:** creating and updating, including a
  patient app's held writes.

## ValueSet

From `FhirValueSetService`, `ListService`, `AppointmentService` and OpenEMR's
answers.

- **FH7.196** A value set is a list: one named in `lists` that has options, with
  the list's id as its id; and `appointment-type`, the calendar's categories.
  As in `ListService::searchLists` and `getOptionsByListName`, compare
  `lists`, list ids, and the requested list id under `openemr_ci`
  (`SC2.23`), including when finding the last option change (`FH7.315`).
  Return the stored list id. The calendar id must match exactly as in
  `TokenSearchField::hasCodeValue`.
  `GET /fhir/ValueSet/:id` answers one (`404` when none); `GET /fhir/ValueSet`
  takes `_id`, paged by `_count` and `_offset`: `appointment-type` first, then the
  lists by sequence. Differs from OpenEMR in specifying a bytewise list id
  tie-breaker for equal sequences so that changing the PostgreSQL locale
  cannot change page boundaries. Staff need `admin/super`. A patient's token
  is `403`.
- **FH7.197** The resource: `id`; `status` `active`; the list's title; and as
  `compose` the code of each option in order, with its title as display when it
  has one. Of the calendar, the categories that are active and of type 0.
- **FH7.198** **Differs from OpenEMR:** an option that is not active is left out
  (OpenEMR lists it), so a list with no active option is not answered; an
  empty title is not sent as an empty display; `status`, which FHIR requires,
  and the title are sent. `_lastUpdated` as `FH7.315`.

## OperationDefinition

From `FhirOperationDefinitionRestController` and OpenEMR's answers.

- **FH7.199** `GET /fhir/OperationDefinition` answers a `Bundle` of the
  operations this installation defines, and `GET /fhir/OperationDefinition/:name`
  one (`404` with `[]` when it defines none of that name), both without a
  token (`FH7.7`). A path with more below it is `404` "Route not found".
  While bulk data is on (`FH7.332`), `$bulkdata-status` is defined, read by that
  name or its `id`. **Differs from OpenEMR**, which defines it whether or not
  it is on, and without the `id`, `code`, `system`, `type` and `instance` that
  FHIR requires; while it is off here, the list is empty.

## Bulk data export

From `FhirOperationExportRestController`, `FhirExportJobService`, `ExportJob`,
`FhirBulkExportDomainResourceTrait`, `FhirLocationService::export`,
`FhirProvenanceService::export`, `FhirDocumentRestController` and
`Document::createDocument`, read at 8.6.0. OpenEMR's answers were not recorded.

- **FH7.332** `GET /fhir/$export`, `/fhir/Patient/$export` and
  `/fhir/Group/:id/$export` export resources to files, and
  `/fhir/$bulkdata-status` answers for the job. All need `FH7.1`'s ACL and the
  scope of the operation. Unless `rest_system_scopes_api` is `1` each is `501`
  with no body. A token in a patient's context is `401`.
- **FH7.333** A request to export MUST send `Accept: application/fhir+json` and
  `Prefer: respond-async`, each exactly, else `400` with an
  `OperationOutcome` naming the header.
- **FH7.334** `_outputFormat` is `application/fhir+ndjson`,
  `application/ndjson` or `ndjson`, else `400`; `_since` is a FHIR date or
  instant, else `400`; `_type` lists the resources wanted. **Differs from
  OpenEMR**, which reads only `type` and so answers the specification's
  `_type` with every resource; `type` is taken here too, and a resource named
  twice is exported once.
- **FH7.335** A resource is exported to a token holding `system/<R>.read` for
  it, not limited to a category. One asked for without that refuses the
  request (`401`); with none asked for, all that the token may read of the 28
  whose service exports: `AllergyIntolerance`, `Appointment`, `CarePlan`,
  `CareTeam`, `Condition`, `Coverage`, `Device`, `DiagnosticReport`,
  `DocumentReference`, `Encounter`, `Goal`, `Group`, `Immunization`, `Location`,
  `Media`, `MedicationDispense`, `MedicationRequest`, `Observation`,
  `Organization`, `Patient`, `Person`, `Practitioner`, `Procedure`,
  `Provenance`, `RelatedPerson`, `ServiceRequest`, `Specimen` and `ValueSet`;
  `401` when that is none. Any other resource is an error of the job.
- **FH7.336** Each resource is searched as the token's user would search it,
  and written a resource a line. A group's export holds only its members
  (`FH7.181`): the patients themselves, what a `patient` search finds, and of
  locations the facilities and those patients' homes; what is of no patient
  is whole. A group with no patients, or that does not exist, MUST export
  nothing of any patient. With `_since`, only what changed at or after it
  (`FH7.312`–`FH7.317`), specimens apart. **Differs from OpenEMR**, which
  without `_since` still asks for changes since 1970, and so leaves out every
  record with no time of change.
- **FH7.337** `Provenance` is that of the other resources exported (`FH7.308`),
  appointments apart; asked for alone it exports nothing, as in OpenEMR.
- **FH7.338** The export runs within the request, which is answered `202` with
  no body and the job's status address in `Content-Location`. After two
  minutes no other resource is begun, and each left is an error. A file is a
  document of no patient in the category "FHIR Export Document", encrypted as
  any document is, and expires an hour after the job began. **Differs from
  OpenEMR:** a resource of which nothing was found has no file (the Bulk Data
  specification); an error is always a file, where OpenEMR puts some in the
  list itself; and the next export takes expired files off the disk, where
  OpenEMR leaves them.
- **FH7.339** `GET /fhir/$bulkdata-status?job=` answers the client and user who
  asked: `202` while the job runs, then `200` with `transactionTime`,
  `request`, `requiresAccessToken` `true`, `output` and `error`. No `job` is
  `400`, and an unknown one or another's `404`, each with an
  `OperationOutcome`. The stored `request` is cut to its column's 128
  characters. **Differs from OpenEMR:** `transactionTime` is an instant, not
  PHP's date object, and `request` is the whole address.
- **FH7.340** `DELETE /fhir/$bulkdata-status?job=` deletes the job and its
  documents: `202`, and `404` from then on. **Differs from OpenEMR**, which
  leaves the files on the disk.
- **FH7.341** `GET /fhir/Binary/:uuid` answers an export's file until it is
  deleted or expires (then `404`) to staff or a system token with the access
  of its category, `admin`/`super`; `401` without. A patient's token finds
  none. **Differs from OpenEMR**, whose addresses hold the document's number,
  which can be guessed; here it is the uuid.

## Goal

From `FhirGoalService`, `CarePlanService::search` and OpenEMR's answers.

- **FH7.97** A goal is the `goal` lines of one care plan form (`form_care_plan`)
  of an encounter, not deleted. Here and in `FH7.101`, compare the form
  directory against `care_plan`, the line type against the requested
  type and its option id, the list id against `Plan_of_Care_Type` and
  the author's username under `openemr_ci` (`SC2.23`), as in
  `CarePlanService::search`. **Differs from OpenEMR** in requiring the
  form, line and encounter to agree on patient and encounter number, so
  a line cannot appear under an unrelated visit. Its id is the
  encounter's uuid, `-SK-` (`_`
  for a form of 2022-04-09 or before) and the form's number. `GET
  /fhir/Goal/:uuid` answers one; `GET /fhir/Goal` takes `_id` (ids joined by
  commas are any of them) and `patient`,
  newest encounter first, paged by `_count` and `_offset`. `FH7.32` applies.
  Staff need `admin/super` (`FH7.1`), which holds every sensitivity, so a goal
  of a sensitive encounter is seen by whoever sees goals at all.
- **FH7.98** The resource: `id`; `meta` with the US Core profile; `subject`;
  `lifecycleStatus` and, for active, completed, held or cancelled goals,
  `achievementStatus`; `category` `sdoh` when a line speaks of social needs,
  else `physiological`; the entering user with an NPI as `expressedBy`; the
  lines as the description's text, with their codes once each; and for each
  line a target with its due date (the end date, else the line's), text and
  coded measure.
- **FH7.99** **Differs from OpenEMR:** a `revoked` goal is `cancelled` and a
  `draft` one `proposed`, where OpenEMR calls both `active`; a goal with no
  entering user has no `expressedBy`, where OpenEMR names a blank-named user
  and repeats every line once for each such user; a measure without a
  description has none, where OpenEMR puts an extension where the text goes;
  and `_count` and `_offset` page.
- **FH7.100** `_lastUpdated` as `FH7.313`; `target-date` and `description` as
  `FH7.326`; `lifecycle-status` as `FH7.352`. **Not yet:** modifiers:
  `501`.
- **FH7.352** A search also takes `lifecycle-status`, FHIR tokens as
  `FH7.349` reads them, matched with the `lifecycleStatus` the goal is sent
  with (`FH7.98`, `FH7.99`). **Differs from OpenEMR**, which compares the
  stored `plan_status`, so that `active` does not find every goal it sends
  as `active`.
- **FH7.326** As `FhirGoalService` defines them, each compared on a goal's
  lines before they make the goal, so that one holds only its lines that
  meet them: `target-date` is a line's end date (`date_end`, not the date its
  target is sent with), a date with the prefixes and periods of `FH7.19`, a
  time of day passed over and a value that is no date `400`, a line with no
  end not found; `description` is a line's stored code, `SNOMED-CT:229065009`,
  or a system and code that OpenEMR's code types turn into one, each whole
  without regard to case, values joined by commas any of them.

## CarePlan

From `FhirCarePlanService`, `CarePlanService::search` and OpenEMR's answers.

- **FH7.101** A care plan is the `plan_of_care` lines of one care plan form, its
  id as a goal's (`FH7.97`). `GET /fhir/CarePlan/:uuid` answers one; `GET
  /fhir/CarePlan` takes `_id` (as a goal's), `patient` and `category` (only `assess-plan` finds
  any), paged by `_count` and `_offset`. `FH7.32` and `FH7.33` apply.
- **FH7.102** The resource: `id`; `meta` with the US Core profile; a narrative
  and description of the lines' text (each line's description, even an empty
  one, else its code text); `status` (`active` when none is stored,
  `unknown` when blank); `intent` `plan`; category `assess-plan`; `subject`;
  `period` from the first line's date to the end date; the entering user as
  `author`; the goals of the same encounter; each reason once; and an activity
  for each line, with its code and kind, its status from the plan type's mood,
  its date, proposed date and description.
- **FH7.103** **Differs from OpenEMR:** the unfinished activities of a revoked
  plan are `cancelled`, and of one entered in error `entered-in-error`, where
  OpenEMR says `completed`, that they were done; a code with no type has no
  system (OpenEMR says SNOMED CT); a plan with no entering user names no author
  and repeats no line (`FH7.99`); and `_count` and `_offset` page.
- **FH7.104** `_lastUpdated` as `FH7.313`. **Not yet:** `status`, modifiers: `501`.

## CareTeam

From `FhirCareTeamService`, `CareTeamService::search` and OpenEMR's answers.

- **FH7.105** A care team is a `care_teams` row. `GET /fhir/CareTeam/:uuid`
  answers one as `FH7.30`; `GET /fhir/CareTeam` takes `_id`, `patient` and
  `status`, by team id, paged by `_count` and `_offset`. In a patient's context,
  only that patient's (`FH7.32`).
- **FH7.106** The resource: `id`; `meta` with the US Core profile; `status` (an
  unknown one `active`); the name; `subject`; and participants: each member who
  is a user, with a role from the user's physician type, else from the team
  role by OpenEMR's table, else a general one, the facility as `onBehalfOf`
  and the date they joined; each member who is a related person; and each
  member's facility. For reads and the response in `FH7.247`, compare
  the list and option ids of `care_team_roles`, `physician_type` and
  `Care_Team_Status` under `openemr_ci` (`SC2.23`). Use it also for
  member status and the table names in `FH7.109`.
- **FH7.107** **Differs from OpenEMR:** a member marked `inactive` or
  `entered-in-error` is not a participant (OpenEMR lists them as members still);
  a role's `text` is the team role's name when the code says something else,
  where OpenEMR sends only the person's specialty; and `_count` and `_offset`
  page. Require a current relationship (`FH7.109`–`FH7.111`) with the
  team's patient before including a related person. The active flag on
  any relationship in `CareTeamService::search` can otherwise include
  someone whose relationship has ended or concerns a different patient.
- **FH7.108** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`.

## RelatedPerson

From `FhirRelatedPersonService`, `ContactRelationService::searchPatientRelationships`,
`UtilsService` and OpenEMR's answers.

- **FH7.109** A related person is a `person` that a patient's `contact` names in
  `contact_relation`. `GET /fhir/RelatedPerson/:uuid` answers one as `FH7.30`;
  `GET /fhir/RelatedPerson` takes `_id` and `patient`, by person id, paged by
  `_count` and `_offset`. In a patient's context, only those related to that
  patient (`FH7.32`). A person related to several patients is one resource:
  the relationship is the current one, else the oldest, among the patients
  asked for. Compare contact and target table names (`patient_data`,
  `person`), telecom and address status, and the relationship list and
  option ids under `openemr_ci` (`SC2.23`). Use the matched list code.
- **FH7.110** The resource: `id`; `meta` with the US Core profile and when the
  relationship changed; `active`; `patient`; `relationship`, coded from the
  list `related_person_relationship`; the name; `telecom`; and `address`.
- **FH7.111** **Differs from OpenEMR**, which says each of these otherwise:
  - a relationship whose end date has passed is not `active`;
  - the coding system is HL7's `v3-RoleCode`, not `role-code`, and a
    relationship the list does not hold is sent as its stored words, or left
    out when there are none, not as an invented code `U`;
  - a telephone or address marked inactive, and a telephone whose period has
    ended, are left out; an ended address stays, as `old`;
  - an address without a start has no period start, where OpenEMR invents one a
    year ago; and the country is sent;
  - the name has the title and middle name;
  - `meta.lastUpdated` is the relationship's, not the time of the request;
  - a person with no `contact` row of their own is still answered.
- **FH7.112** Nothing else of the person is sent: not the birth date, sex, social
  security number or notes, as OpenEMR.
- **FH7.113** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`. Creating and updating: `FH7.266`–`FH7.270`.

## Device

From `FhirDeviceService`, `DeviceService::search` and OpenEMR's answers.

- **FH7.114** A device is a `lists` row of type `medical_device` (compared
  under `openemr_ci`, `SC2.23`, as `DeviceService::search` does).
  `GET /fhir/Device/:uuid` answers one as `FH7.30`; `GET /fhir/Device` takes
  `_id` and `patient`, by `lists` id, paged by `_count` and `_offset`. In a
  patient's context, only that patient's (`FH7.32`). Staff need `admin/super`
  (`FH7.1`), which holds every sensitivity.
- **FH7.115** The resource: `id`; `meta` with when the row changed; `patient`;
  `type`, from the diagnosis codes with their descriptions, else marked absent;
  and from the UDI and its stored elements: `udiCarrier`, `manufactureDate`,
  `expirationDate`, `lotNumber`, `serialNumber` and `distinctIdentifier`.
- **FH7.116** **Differs from OpenEMR**, so that a reader can tell what the device
  is and whether it is still there:
  - `status` is `entered-in-error` when so verified, `inactive` when the row's
    end date has passed or it is marked inactive, else `active`;
  - `deviceName` is the row's title, as a `user-friendly-name`, and
    `manufacturer` the stored company name;
  - a typed UDI is sent as the carrier even without a stored device identifier;
  - a stored date that is no date is left out (a year, or a year and month,
    is sent as it is, as OpenEMR does), and a time without a zone is given as
    its date.
- **FH7.117** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`. Creating and updating: `FH7.262`–`FH7.265`.

## Specimen

From `FhirSpecimenService` and OpenEMR's answers.

- **FH7.118** A specimen is a `procedure_specimen` row of an order, and not
  marked deleted. `GET /fhir/Specimen/:uuid` answers one as `FH7.30`;
  `GET /fhir/Specimen` takes `_id` and `patient`, the latest collected first,
  undated last, paged by `_count` and `_offset`. In a patient's context, only
  that patient's (`FH7.32`). Staff need `admin/super` (`FH7.1`).
- **FH7.119** The resource: `id`; `meta` with the US Core profile and when the
  row changed; `identifier`; `accessionIdentifier`, typed `ACSN`; `status`
  `available`; `type`; `subject`; `collection` with when (a time, else a
  period), `method`, `bodySite` and `quantity`; `condition`; and the comments
  as a `note`.
- **FH7.120** **Differs from OpenEMR:**
  - a specimen of a deleted order is not answered, as its results are not
    (`FH7.65`);
  - the collected volume is `collection.quantity`, not a container's
    `capacity`;
  - words without a code are `text`, not a coding that claims SNOMED CT; a code
    is called SNOMED CT only when it is a number;
  - the specimen's own identifier has no `system`, where OpenEMR names the table
    of identifier types.
- **FH7.121** `_lastUpdated` as `FH7.313`; the other parameters as
  `FH7.330`. **Not yet:** modifiers: `501`.
- **FH7.330** As `FhirSpecimenService` defines them: `identifier`, `accession`
  and `type` match a specimen whose identifier, accession number or type code
  is one of the values whole, each typed by its system as `FH7.327` types a
  laboratory code (a value with a system OpenEMR does not know is its code
  alone), compared as MySQL compares text; an empty one finds nothing.
  `collected` is a date and time on the collection time, as `FH7.325` reads
  one. **As OpenEMR does**, `status` is passed over, so that a deleted specimen
  is never found, whatever status is asked for.

## ServiceRequest

From `FhirServiceRequestService`, `FhirServiceRequestProcedureOrderService`,
`ProcedureService::search` and OpenEMR's answers.

- **FH7.122** A service request is a procedure order that is not deleted, or a
  referral (`FH7.126`), orders first.
  `GET /fhir/ServiceRequest/:uuid` answers one as `FH7.30`; `GET
  /fhir/ServiceRequest` takes `_id` and `patient`, by order id, paged by
  `_count` and `_offset`. In a patient's context, only that patient's
  (`FH7.32`); a sensitive encounter applies as `FH7.32` says.
- **FH7.123** The resource: `id`; `meta` with the US Core profile and the date
  ordered; `status` from the order's (`complete` `completed`, `canceled`
  `revoked`, `on-hold`, `draft`, else `active`); `intent`, else `order`;
  `category` from the order type, else diagnostic; `priority`; `code`, the
  first test, coded when its code names a known type, else its name, else
  data-absent; `subject`, `encounter`; `occurrence` from the scheduled times,
  else the collection; `authoredOn`; the ordering provider with an NPI as
  `requester`; the laboratory as `performer`; `performerType`; each diagnosis
  of the order and its tests as `reasonCode`; `note`; and
  `patientInstruction`.
- **FH7.124** **Differs from OpenEMR:**
  - every test of the order is sent: those after the first as `orderDetail`,
    where OpenEMR sends the first alone;
  - a reason is sent once;
  - an order without a date has no `authoredOn` or `lastUpdated`, where OpenEMR
    gives the time of the request;
  - an order whose patient is not on record is not answered (OpenEMR answers it
    with no subject);
  - `performerType` is sent only when recorded, not guessed from the order type;
  - a priority that is not known is left out, not called `routine`;
  - the laboratory is the performer whenever it has a name (OpenEMR needs its
    director to have an NPI);
  - the order's specimens are referred to;
  - a sensitive encounter hides the order.
- **FH7.125** `_lastUpdated` as `FH7.313`. **Not yet:** modifiers: `501`;
  `locationReference`, `supportingInfo` and `insurance`. Creating and
  updating an order: `FH7.280`–`FH7.285`.
- **FH7.350** A search also takes `category`, `code`, `status` and
  `intent`, FHIR tokens as `FH7.349` reads them, matched with the request as
  it is sent, a `status` or `intent` having the system
  `http://hl7.org/fhir/request-status` or `…/request-intent`; and `authored`,
  read as `FH7.312`, on when an order was ordered or a referral made, one with
  no such date not found. `code` finds an order by any of its tests, also by a
  test's code as stored, as OpenEMR does, when it is of no known system. A
  page is taken of what is found. **Differs from OpenEMR:** its order service
  compares `status` with `procedure_order.order_status`, so `completed` and
  `active` find no order whose status is `complete` or `pending`, though it
  sends them so; a `code` with its system finds nothing there.
- **FH7.126** A referral is a `transactions` row of the form `LBTref`, with its
  fields in `lbt_data` (`ReferralService::search`,
  `FhirServiceRequestReferralService`). Compare `transactions.title`,
  `lbt_data.field_id`, `users.abook_type`, and `task.focus_type`, `task.code`
  and `task.status` under `openemr_ci` (`SC2.23`), keeping `task.status_reason`
  byte-exact (`CAST(... AS BINARY)` in `ReferralService::countsForRecipientSql`).
  The resource: `id`; `meta` with the US
  Core profile and the later of the referral's and its task's changes;
  `status`: `completed` with a reply date or a completed task, `revoked` or
  `entered-in-error` as the task says, else `active`; the task is the
  recipient's own `fulfill` task, one set aside by OpenEMR itself not counting;
  `intent` `order`; `category` patient referral (SNOMED CT `3457005`); `code`,
  the requested service's codes, else the same; `subject`; `authoredOn`, the
  referral date; `requester` and `performer`, a practitioner or (the performer)
  an address book organization when they are one, else a name; each diagnosis
  as `reasonCode`, words as text; and the reason as a `note`.
- **FH7.127** **Differs from OpenEMR:** a referral whose task was `rejected` or
  `failed` is `revoked`, where OpenEMR calls it `active`; a requested service
  with no known code keeps its words as the code's `text`; a referral date that
  is no date is left out; and a referral with no date of change has no
  `lastUpdated`.

## Route table

| # | Method | Path | Staff access | Patient's token |
|---|--------|------|--------------|-----------------|
| 1 | `GET` | `/fhir/AllergyIntolerance` | `patients/med` | its patient |
| 2 | `GET` | `/fhir/AllergyIntolerance/:uuid` | `patients/med` | its patient |
| 3 | `POST` | `/fhir/AllergyIntolerance` | `patients/med/write,addonly` and `patients/med` | refused |
| 4 | `PUT` | `/fhir/AllergyIntolerance/:uuid` | `patients/med/write` and `patients/med` | refused |
| 5 | `POST` | `/fhir/Appointment` | `patients/appt/write,addonly` and `patients/appt` | refused |
| 6 | `GET` | `/fhir/Appointment` | `patients/appt` | its patient |
| 7 | `GET` | `/fhir/Appointment/:uuid` | `patients/appt` | its patient |
| 8 | `GET` | `/fhir/CarePlan` | `patients/med` | its patient |
| 9 | `GET` | `/fhir/CarePlan/:uuid` | `patients/med` | its patient |
| 10 | `POST` | `/fhir/CarePlan` | `patients/med/write,addonly` and `patients/med` | refused |
| 11 | `PUT` | `/fhir/CarePlan/:uuid` | `patients/med/write` and `patients/med` | refused |
| 12 | `GET` | `/fhir/CareTeam` | `patients/med` | its patient |
| 13 | `GET` | `/fhir/CareTeam/:uuid` | `patients/med` | its patient |
| 14 | `POST` | `/fhir/CareTeam` | `patients/demo/write,addonly` and `patients/demo` | refused |
| 15 | `PUT` | `/fhir/CareTeam/:uuid` | `patients/demo/write` and `patients/demo` | refused |
| 16 | `GET` | `/fhir/Condition` | `patients/med` | its patient |
| 17 | `GET` | `/fhir/Condition/:uuid` | `patients/med` | its patient |
| 18 | `POST` | `/fhir/Condition` | `patients/med/write,addonly` and `patients/med` | refused |
| 19 | `PUT` | `/fhir/Condition/:uuid` | `patients/med/write` and `patients/med` | refused |
| 20 | `GET` | `/fhir/Coverage` | `admin/super` | its patient |
| 21 | `GET` | `/fhir/Coverage/:uuid` | `admin/super` | its patient |
| 22 | `POST` | `/fhir/Coverage` | `admin/super` | refused |
| 23 | `PUT` | `/fhir/Coverage/:uuid` | `admin/super` | refused |
| 24 | `GET` | `/fhir/Device` | `admin/super` | its patient |
| 25 | `GET` | `/fhir/Device/:uuid` | `admin/super` | its patient |
| 26 | `POST` | `/fhir/Device` | `admin/super` | refused |
| 27 | `PUT` | `/fhir/Device/:uuid` | `admin/super` | refused |
| 28 | `GET` | `/fhir/DiagnosticReport` | `patients/med` | its patient |
| 29 | `GET` | `/fhir/DiagnosticReport/:uuid` | `patients/med` | its patient |
| 30 | `GET` | `/fhir/DocumentReference` | `admin/super` | its patient |
| 31 | `POST` | `/fhir/DocumentReference/$docref` | `admin/super` | its patient |
| 32 | `GET` | `/fhir/DocumentReference/:uuid` | `admin/super` | its patient |
| 33 | `GET` | `/fhir/Binary/:id` | `admin/users` | its patient |
| 34 | `GET` | `/fhir/Encounter` | `encounters/auth_a` | its patient |
| 35 | `GET` | `/fhir/Encounter/:uuid` | `admin/super` | its patient |
| 36 | `POST` | `/fhir/Encounter` | `encounters/auth_a/write,addonly` and `encounters/auth_a` | refused |
| 37 | `PUT` | `/fhir/Encounter/:uuid` | `encounters/auth_a/write` and `encounters/auth_a` | refused |
| 38 | `GET` | `/fhir/Goal` | `admin/super` | its patient |
| 39 | `GET` | `/fhir/Goal/:uuid` | `admin/super` | its patient |
| 40 | `POST` | `/fhir/Goal` | `admin/super` | refused |
| 41 | `PUT` | `/fhir/Goal/:uuid` | `admin/super` | refused |
| 42 | `GET` | `/fhir/Group` | `admin/users` | refused |
| 43 | `GET` | `/fhir/Group/:uuid` | `admin/users` | refused |
| 44 | `GET` | `/fhir/Group/:id/$export` | `admin/users` | ACL applies |
| 45 | `POST` | `/fhir/Group` | answers `405` (`FH7.4`) | — |
| 46 | `PUT` | `/fhir/Group/:uuid` | answers `405` (`FH7.4`) | — |
| 47 | `GET` | `/fhir/Immunization` | `patients/med` | its patient |
| 48 | `GET` | `/fhir/Immunization/:uuid` | `patients/med` | its patient |
| 49 | `POST` | `/fhir/Immunization` | `patients/med/write,addonly` and `patients/med` | refused |
| 50 | `PUT` | `/fhir/Immunization/:uuid` | `patients/med/write` and `patients/med` | refused |
| 51 | `GET` | `/fhir/Location` | none | its patient |
| 52 | `GET` | `/fhir/Location/:uuid` | none | its patient |
| 53 | `POST` | `/fhir/Location` | answers `405` (`FH7.4`) | — |
| 54 | `PUT` | `/fhir/Location/:uuid` | answers `405` (`FH7.4`) | — |
| 55 | `GET` | `/fhir/Media` | `patients/demo` | its patient |
| 56 | `GET` | `/fhir/Media/:uuid` | `patients/demo` | its patient |
| 57 | `GET` | `/fhir/Medication` | `patients/med` | ACL applies |
| 58 | `GET` | `/fhir/Medication/:uuid` | `patients/med` | any |
| 59 | `POST` | `/fhir/Medication` | `admin/drugs/write,addonly` and `admin/drugs` | refused |
| 60 | `PUT` | `/fhir/Medication/:uuid` | `admin/drugs/write` and `admin/drugs` | refused |
| 61 | `GET` | `/fhir/MedicationDispense` | `patients/med` | its patient |
| 62 | `GET` | `/fhir/MedicationDispense/:uuid` | `patients/med` | its patient |
| 63 | `GET` | `/fhir/MedicationRequest` | `patients/med` | its patient |
| 64 | `GET` | `/fhir/MedicationRequest/:uuid` | `patients/med` | its patient |
| 65 | `POST` | `/fhir/MedicationRequest` | `patients/rx/write,addonly` and `patients/rx` | refused |
| 66 | `PUT` | `/fhir/MedicationRequest/:uuid` | `patients/rx/write` and `patients/rx` | refused |
| 67 | `GET` | `/fhir/Observation` | `patients/med` | its patient |
| 68 | `GET` | `/fhir/Observation/:uuid` | `patients/med` | its patient |
| 69 | `POST` | `/fhir/Observation` | `encounters/notes/write,addonly` and `encounters/notes` | refused |
| 70 | `PUT` | `/fhir/Observation/:uuid` | `encounters/notes/write` and `encounters/notes` | refused |
| 71 | `GET` | `/fhir/Organization` | `admin/users` | any |
| 72 | `GET` | `/fhir/Organization/:uuid` | `admin/users` | its patient |
| 73 | `GET` | `/fhir/Specimen` | `admin/super` | its patient |
| 74 | `GET` | `/fhir/Specimen/:uuid` | `admin/super` | its patient |
| 75 | `POST` | `/fhir/Organization` | `admin/super` | refused |
| 76 | `PUT` | `/fhir/Organization/:uuid` | `admin/super` | refused |
| 77 | `POST` | `/fhir/Patient` | `patients/demo/write,addonly` | refused |
| 78 | `PUT` | `/fhir/Patient/:uuid` | `patients/demo/write` | refused |
| 79 | `GET` | `/fhir/Patient` | `patients/demo` | its patient |
| 80 | `GET` | `/fhir/Patient/$export` | `admin/users` | ACL applies |
| 81 | `GET` | `/fhir/Patient/:uuid` | `patients/demo` | its own record |
| 82 | `GET` | `/fhir/Person` | `admin/users` | refused |
| 83 | `GET` | `/fhir/Person/:uuid` | `admin/users` | refused |
| 84 | `POST` | `/fhir/Person` | `admin/users/write,addonly` and `admin/users` | refused |
| 85 | `PUT` | `/fhir/Person/:uuid` | `admin/users/write` and `admin/users` | refused |
| 86 | `GET` | `/fhir/Practitioner` | `admin/users` | directory view |
| 87 | `GET` | `/fhir/Practitioner/:uuid` | `admin/users` | directory view |
| 88 | `POST` | `/fhir/Practitioner` | `admin/users/write,addonly` | refused |
| 89 | `PUT` | `/fhir/Practitioner/:uuid` | `admin/users/write` | refused |
| 90 | `GET` | `/fhir/PractitionerRole` | `admin/users` | any |
| 91 | `GET` | `/fhir/PractitionerRole/:uuid` | `admin/users` | any |
| 92 | `POST` | `/fhir/PractitionerRole` | `admin/users/write,addonly` and `admin/users` | refused |
| 93 | `PUT` | `/fhir/PractitionerRole/:uuid` | `admin/users/write` and `admin/users` | refused |
| 94 | `GET` | `/fhir/Procedure` | `patients/med` | its patient |
| 95 | `GET` | `/fhir/RelatedPerson` | `patients/demo` | its patient |
| 96 | `GET` | `/fhir/RelatedPerson/:uuid` | `patients/demo` | its patient |
| 97 | `POST` | `/fhir/RelatedPerson` | `patients/demo/write,addonly` and `patients/demo` | refused |
| 98 | `PUT` | `/fhir/RelatedPerson/:uuid` | `patients/demo/write` and `patients/demo` | refused |
| 99 | `GET` | `/fhir/ServiceRequest` | `patients/med` | its patient |
| 100 | `GET` | `/fhir/ServiceRequest/:uuid` | `patients/med` | its patient |
| 101 | `POST` | `/fhir/ServiceRequest` | `patients/med/write,addonly` and `patients/med` | refused |
| 102 | `PUT` | `/fhir/ServiceRequest/:uuid` | `patients/med/write` and `patients/med` | refused |
| 103 | `GET` | `/fhir/Task` | `patients/med` (controller) | its patient |
| 104 | `GET` | `/fhir/Task/:uuid` | `patients/med` (controller) | its patient |
| 105 | `POST` | `/fhir/Task` | `patients/med/write,addonly` and `patients/med` (controller) | refused |
| 106 | `PUT` | `/fhir/Task/:uuid` | `patients/med/write` and `patients/med` (controller) | refused |
| 107 | `GET` | `/fhir/Procedure/:uuid` | `patients/med` | its patient |
| 108 | `GET` | `/fhir/Provenance/:uuid` | `admin/super` | its patient |
| 109 | `POST` | `/fhir/DiagnosticReport` | answers `405` (`FH7.4`) | — |
| 110 | `PUT` | `/fhir/DiagnosticReport/:uuid` | answers `405` (`FH7.4`) | — |
| 111 | `POST` | `/fhir/DocumentReference` | answers `405` (`FH7.4`) | — |
| 112 | `PUT` | `/fhir/DocumentReference/:uuid` | answers `405` (`FH7.4`) | — |
| 113 | `POST` | `/fhir/MedicationDispense` | answers `405` (`FH7.4`) | — |
| 114 | `PUT` | `/fhir/MedicationDispense/:uuid` | answers `405` (`FH7.4`) | — |
| 115 | `POST` | `/fhir/Procedure` | answers `405` (`FH7.4`) | — |
| 116 | `PUT` | `/fhir/Procedure/:uuid` | answers `405` (`FH7.4`) | — |
| 117 | `POST` | `/fhir/Provenance` | answers `405` (`FH7.4`) | — |
| 118 | `PUT` | `/fhir/Provenance/:uuid` | answers `405` (`FH7.4`) | — |
| 119 | `GET` | `/fhir/Provenance` | `admin/super` | its patient |
| 120 | `GET` | `/fhir/Questionnaire` | none | no restriction |
| 121 | `GET` | `/fhir/Questionnaire/:uuid` | none | no restriction |
| 122 | `POST` | `/fhir/Questionnaire` | `admin/super` | refused |
| 123 | `PUT` | `/fhir/Questionnaire/:uuid` | `admin/super` | refused |
| 124 | `GET` | `/fhir/QuestionnaireResponse` | `patients/med` | its patient |
| 125 | `GET` | `/fhir/QuestionnaireResponse/:uuid` | `patients/med` | its patient |
| 126 | `POST` | `/fhir/QuestionnaireResponse` | `patients/med/write,addonly` and `patients/med` | own writes (`FH7.5`) |
| 127 | `PUT` | `/fhir/QuestionnaireResponse/:uuid` | `patients/med/write` and `patients/med` | own writes (`FH7.5`) |
| 128 | `GET` | `/fhir/ValueSet` | `admin/super` | refused |
| 129 | `GET` | `/fhir/ValueSet/:uuid` | `admin/super` | refused |
| 130 | `GET` | `/fhir/metadata` | none | no restriction |
| 131 | `GET` | `/fhir/.well-known/smart-configuration` | none | no restriction |
| 132 | `GET` | `/fhir/OperationDefinition` | none | no restriction |
| 133 | `GET` | `/fhir/OperationDefinition/:operation` | none | no restriction |
| 134 | `GET` | `/fhir/$export` | `admin/users` | ACL applies |
| 135 | `GET` | `/fhir/$bulkdata-status` | `admin/users` | ACL applies |
| 136 | `DELETE` | `/fhir/$bulkdata-status` | `admin/users/write` | refused |

## Not yet specified

Full US Core 3.1.0 profile conformance, `$docref` and patient app write
review. Each resource section lists outstanding searches
and writes. The Task version check is specified in `FH7.305`.

## Evidence

| Requirement | Evidence |
|---|---|
| FH7.1, FH7.2 (the table) | `openemr-schema` `tests/fhir_routes.rs` |
| FH7.346, FH7.347 | `openemr-server` `fhir_compartment::tests`; live `a_token_bound_to_a_patient_writes_for_no_other`, `a_bound_token_leaves_anothers_device`, `a_bound_token_leaves_anothers_care_team`; OpenEMR's two refusals of `FH7.347` probed by hand 2026-12-31, not recorded as golden cases |
| FH7.351 | `openemr-server` `fhir_context::tests::a_context_names_a_patient_or_none`; live `a_token_bound_to_a_patient_writes_for_no_other`, `a_bound_token_stays_bound_when_its_user_loses_patients` |
| FH7.344, FH7.345 | `openemr-server` `an_address_book_client_has_five_routes`; live `an_address_book_client_has_its_own_tasks_and_referrals`; OpenEMR's answers to the same requests probed by hand 2026-12-31, not recorded as golden cases |
| FH7.342, FH7.343 | `openemr-server` `referral_task::tests`; live `a_referrals_task_is_answered_and_its_referrer_told`; OpenEMR's refusals of `focus` and `owner` and its completed notice probed by hand 2026-12-31, not recorded as golden cases |
| FH7.332–FH7.341 | `openemr-server` live `tests/oauth/export.rs`; `fhir_export::tests`, `fhir_capability::tests`; system and group exports of the golden fixtures compared with OpenEMR's by hand 2027-01-01, not recorded as golden cases |
| FH7.331 | golden cases `api-fhir-coverage-search-payor*` and `api-fhir-coverage-search-type*`; `fhir_coverage::tests` |
| FH7.330 | golden cases `api-fhir-specimen-search-*`; `fhir_specimen::tests` |
| FH7.350 | golden cases `api-fhir-service-request-search-*`; `openemr-server` live `fhir_service_requests_are_found_by_status_code_and_date`; OpenEMR's `status` and `code` with a system probed by hand 2026-12-31, not recorded |
| FH7.349 | `openemr-server` live `fhir_conditions_are_found_by_code_status_onset_and_encounter`; golden case `api-fhir-condition-search-typed-encounter` (the one form OpenEMR answers); `fhir_token::tests`; OpenEMR's other answers probed by hand 2026-12-31, not recorded |
| FH7.348 | golden cases `api-fhir-*-search-typed-*`; `fhir_search::tests` |
| FH7.329 | golden cases `api-fhir-observation-search-code-*`; `fhir_observation::tests` |
| FH7.328 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-note-document-search-type-*`; `fhir_document::tests` |
| FH7.327 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-report-search-code-*`; `fhir_report::tests` |
| FH7.326 | golden cases `api-fhir-goal-search-target-*` and `api-fhir-goal-search-description-*` |
| FH7.352 | `openemr-server` live `tests/oauth/reads.rs` `fhir_goals_are_limited`; `fhir_goal::tests` |
| FH7.325 | golden cases `api-fhir-task-search-authored-*` and `api-fhir-questionnaire-response-search-authored-*`; `fhir_search::tests` |
| FH7.324 | golden cases `api-fhir-location-search-address-*`; `fhir_location::tests` |
| FH7.323 | golden cases `api-fhir-organization-search-email*`, `-phone*`, `-telecom*` and `-address-*`; `fhir_organization::tests` |
| FH7.322 | golden cases `api-fhir-practitioner-post-telecom`, `api-fhir-practitioner-search-email*`, `-phone-*`, `-telecom-*`, `-address-*` and `api-fhir-person-search-email`, `-phone`, `-telecom`, `-address*`; `fhir_practitioner::tests` |
| FH7.321 | `openemr-db` live `address_conditions_share_one_active_row`, golden cases `api-fhir-search-missing-*`; `fhir_search::tests` |
| FH7.320 | golden cases `api-fhir-search-active-*` and `api-fhir-search-general-practitioner`; `fhir_capability::tests` |
| FH7.319 | `openemr-db` live `address_conditions_share_one_active_row`, golden cases `api-fhir-search-email*`, `api-fhir-search-phone*`, `api-fhir-search-telecom-*` and `api-fhir-search-address-*`; `fhir_capability::tests` |
| FH7.318 | `openemr-db` live `address_conditions_share_one_active_row`, golden cases `api-fhir-sort-*`; `fhir_revinclude::tests` |
| FH7.317 | golden cases `api-fhir-last-updated-observation-*` |
| FH7.316 | golden cases `api-fhir-last-updated-group-*` |
| FH7.315 | golden cases `api-fhir-last-updated-value-set-*`; `fhir_value_set::tests` |
| FH7.314 | golden cases `api-fhir-last-updated-questionnaire-*` |
| FH7.313 | golden cases `api-fhir-last-updated-*`; `fhir_search::tests`; live test `fhir_care_plan_lines_are_found_by_their_date` |
| FH7.312 | golden cases `api-fhir-patient-last-updated-*`; `fhir_search::tests`; live test `fhir_patients_are_found_by_when_they_changed` |
| FH7.311 | golden cases `api-fhir-offset-*` and `api-fhir-ids-*` |
| FH7.307–FH7.310 | golden cases `api-fhir-revinclude-*` and `api-fhir-provenance-task`; `fhir_revinclude::tests`; live test `fhir_searches_include_provenance_only_with_its_scope` |
| FH7.301–FH7.306 | golden cases `api-fhir-task-post-*` and `api-fhir-task-put-*`; `fhir_task_write::tests`; live test `fhir_tasks_are_written` |
| FH7.297–FH7.300 | golden cases `api-fhir-medication-request-post-*` and `api-fhir-medication-request-put-*`; `fhir_medication_request_write::tests`; live test `fhir_medication_requests_are_written` |
| FH7.291–FH7.296 | golden cases `api-fhir-observation-post-*`, `api-fhir-observation-put-*` and `api-fhir-observation-vital-*`; `fhir_observation_write::tests`, `fhir_vitals_write::tests`; live test `fhir_vital_signs_are_written` |
| FH7.287–FH7.290 | golden cases `api-fhir-encounter-post-*` and `api-fhir-encounter-put-*`; `fhir_encounter_write::tests`; live test `fhir_encounters_are_written` |
| FH7.286 | golden cases `api-fhir-*-not-supported`; `fhir_unsupported::tests` |
| FH7.280–FH7.285 | golden cases `api-fhir-service-request-post-*` and `api-fhir-service-request-put-*`; `fhir_service_request_write::tests`; live test `fhir_service_requests_are_written` |
| FH7.275–FH7.279 | golden cases `api-fhir-coverage-post-*` and `api-fhir-coverage-put-*`; `fhir_coverage_write::tests`; live test `fhir_coverages_are_written` |
| FH7.271–FH7.274 | golden cases `api-fhir-appointment-post-*`; `fhir_appointment_write::tests`; live test `fhir_appointments_are_written` |
| FH7.266–FH7.270 | golden cases `api-fhir-related-person-post-*` and `api-fhir-related-person-put-*`; `fhir_related_person_write::tests`; live test `fhir_related_persons_are_written` |
| FH7.262–FH7.265 | golden cases `api-fhir-device-post-*` and `api-fhir-device-put-*`; `fhir_device_write::tests`; live test `fhir_devices_are_written` |
| FH7.258–FH7.261 | golden cases `api-fhir-medication-post-*` and `api-fhir-medication-put-*`; `fhir_medication_write::tests`; live test `fhir_medications_are_written` |
| FH7.254–FH7.257 | golden cases `api-fhir-person-post-*` and `api-fhir-person-put-*`; `fhir_person_write::tests`; live test `fhir_persons_are_written` |
| FH7.250–FH7.253 | golden cases `api-fhir-role-post-*` and `api-fhir-role-put-*`; `fhir_role_write::tests`; live test `fhir_practitioner_roles_are_written` |
| FH7.245–FH7.249 | golden cases `api-fhir-care-team-post-*` and `api-fhir-care-team-put-*`; `fhir_care_team_write::tests`; live test `fhir_care_teams_are_written` |
| FH7.240–FH7.244 | golden cases `api-fhir-care-plan-post-*` and `api-fhir-care-plan-put-*`; `fhir_care_plan_write::tests`, `care_plan_forms::tests`; live test `fhir_care_plans_are_written` |
| FH7.235–FH7.239 | golden cases `api-fhir-goal-post-*` and `api-fhir-goal-put-*`; `fhir_goal_write::tests`; live test `fhir_goals_are_written` |
| FH7.229–FH7.234 | golden cases `api-fhir-immunization-post-*` and `api-fhir-immunization-put-*`; `fhir_immunization_write::tests`; live test `fhir_immunizations_are_written` |
| FH7.225–FH7.228 | golden cases `api-fhir-allergy-post-*`; `fhir_allergy_write::tests`, `fhir_generic_write::tests`; live test `fhir_allergies_are_written` |
| FH7.218–FH7.224 | golden cases `api-fhir-condition-post-*`, `api-fhir-condition-put-*` and `api-fhir-condition-mixed-type-put` with `check_issue_write`; `fhir_condition_write::tests`; live test `fhir_conditions_are_written` |
| FH7.213–FH7.217 | golden cases `api-fhir-organization-post*` and `api-fhir-organization-put*`; `fhir_organization_write::tests` |
| FH7.208–FH7.212 | golden cases `api-fhir-practitioner-post-*` and `api-fhir-practitioner-put-*`; `fhir_practitioner_write::tests`; live `tests/oauth.rs` `fhir_practitioners_are_written` |
| FH7.200–FH7.207 | golden cases `api-fhir-patient-post-*` and `api-fhir-patient-put-*`; `fhir_patient_write::tests`, `fhir_write::tests`; live `tests/oauth.rs` `fhir_patients_are_written` |
| FH7.30–FH7.35 | golden cases `api-fhir-encounter-*` (recorded from OpenEMR); `openemr-server` live `tests/oauth.rs` `fhir_encounters_are_limited`; `fhir_encounter::tests` |
| FH7.36–FH7.43 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-fhir-condition-*`; `openemr-server` live `tests/oauth.rs` `fhir_conditions_are_limited`; `fhir_condition::tests` |
| FH7.44–FH7.49 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-fhir-allergy-*`; `openemr-server` live `tests/oauth.rs` `fhir_allergies_and_immunizations_are_limited`; `fhir_allergy::tests` |
| FH7.50–FH7.54 | golden cases `api-fhir-immunization-*`; `openemr-server` live `tests/oauth.rs` `fhir_allergies_and_immunizations_are_limited`; `fhir_immunization::tests` |
| FH7.55–FH7.58 | golden cases `api-fhir-medication-request-*`; `openemr-server` live `tests/oauth.rs` `fhir_allergies_and_immunizations_are_limited` (medications too); `fhir_medication_request::tests` |
| FH7.59–FH7.64 | `openemr-db` live `tests/clinical_lookups/observations.rs`, `openemr-db` live `tests/clinical_lookups/forms.rs`, golden cases `api-fhir-vital-*`; `openemr-server` live `tests/oauth.rs` `fhir_vital_signs_are_limited`; `fhir_observation::tests` |
| FH7.65–FH7.68 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-lab-*`; `openemr-server` live `tests/oauth.rs` `fhir_vital_signs_are_limited` (results too); `fhir_observation::lab::tests` |
| FH7.69–FH7.72 | `openemr-db` live `tests/clinical_lookups/observations.rs`, `openemr-db` live `tests/clinical_lookups/social.rs`, golden cases `api-fhir-smoking-*`; `openemr-server` live `tests/oauth.rs` `fhir_vital_signs_are_limited` (smoking too); `fhir_observation::smoking::tests` |
| FH7.73–FH7.77 | golden cases `api-fhir-practitioner-*`; `openemr-server` live `tests/oauth.rs` `fhir_practitioners_show_patients_a_directory`; `fhir_practitioner::tests` |
| FH7.78–FH7.81 | golden cases `api-fhir-organization-*`; `fhir_organization::tests` |
| FH7.82–FH7.86 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-fhir-location-*`; `openemr-server` live `tests/oauth.rs` `fhir_locations_keep_homes_private`; `fhir_location::tests` |
| FH7.87–FH7.92 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-procedure-*`; `openemr-server` live `tests/oauth.rs` `fhir_procedures_are_limited`; `fhir_procedure::tests` |
| FH7.93–FH7.96 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-report-*`; `openemr-server` live `tests/oauth.rs` `fhir_procedures_are_limited` (reports too); `fhir_report::tests` |
| FH7.128–FH7.131 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-note-report-*`; `openemr-server` live `tests/oauth.rs` `fhir_note_reports_are_limited`; `fhir_report::note::tests` |
| FH7.132–FH7.135 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-note-document-*`; `openemr-server` live `tests/oauth.rs` `fhir_note_documents_are_limited`; `fhir_document::tests` |
| FH7.136–FH7.139 | golden cases `api-fhir-filed-*`; `openemr-server` live `tests/oauth.rs` `fhir_filed_documents_are_limited` |
| FH7.140–FH7.141 | golden cases `api-fhir-directive-*`; `openemr-server` live `tests/oauth.rs` `fhir_filed_documents_are_limited`; `fhir_document::tests` |
| FH7.142–FH7.144 | `openemr-db` live `tests/clinical_lookups/reports.rs`, golden cases `api-fhir-form-observation-*`; `openemr-server` live `tests/oauth.rs` `fhir_observation_entries_are_limited`; `fhir_observation::form::tests` |
| FH7.145–FH7.147 | golden cases `api-fhir-preference-*`; `openemr-server` live `tests/oauth.rs` `fhir_observation_entries_are_limited`; `fhir_observation::preference::tests` |
| FH7.148–FH7.150 | `openemr-db` live `tests/clinical_lookups/observations.rs`, `openemr-db` live `tests/clinical_lookups/social.rs`, golden cases `api-fhir-social-occupation*` (sexual orientation matched OpenEMR by hand 2026-12-09, not recorded: the patient column it needs is in the older patient list recordings); `openemr-server` live `tests/oauth.rs` `fhir_observation_entries_are_limited`; `fhir_observation::social::tests` |
| FH7.151–FH7.152 | `openemr-db` live `tests/clinical_lookups/observations.rs` and `tests/clinical_lookups/social.rs`, golden cases `api-fhir-screening-*`; `openemr-server` live `tests/oauth.rs` `fhir_observation_entries_are_limited` |
| FH7.153–FH7.154 | golden cases `api-fhir-adi-observation-*`; `openemr-server` live `tests/oauth.rs` `fhir_filed_documents_are_limited`; `fhir_observation::directive::tests` |
| FH7.155–FH7.157 | `openemr-db` live `tests/clinical_lookups/observations.rs`, `openemr-db` live `tests/clinical_lookups/forms.rs`, `openemr-server` live `tests/oauth.rs` `fhir_average_pressures_are_of_real_readings`; `fhir_observation::average::tests` |
| FH7.158–FH7.161 | golden cases `api-fhir-coverage-*`; `openemr-server` live `tests/oauth.rs` `fhir_coverage_is_ones_own`; `fhir_coverage::tests` |
| FH7.162–FH7.165 | golden cases `api-fhir-appointment-*`; `openemr-server` live `tests/oauth.rs` `fhir_appointments_are_ones_own`; `fhir_appointment::tests` |
| FH7.166–FH7.168 | golden cases `api-fhir-provenance-*`; `openemr-server` live `tests/oauth.rs` `fhir_provenance_shows_no_more_than_its_target`; `fhir_provenance::tests` |
| FH7.169–FH7.171 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-fhir-medication-drug-*`; `openemr-server` live `tests/oauth.rs` `fhir_medications_hold_nothing_of_patients`; `fhir_medication::tests` |
| FH7.172–FH7.174 | `openemr-db` live `tests/clinical_lookups.rs`, golden cases `api-fhir-dispense-*`; `openemr-server` live `tests/oauth.rs` `fhir_dispenses_stay_with_their_patient`; `fhir_dispense::tests` |
| FH7.175–FH7.177 | `openemr-db` live `tests/clinical_lookups/directory.rs`, golden cases `api-fhir-role-*`; `fhir_role::tests` |
| FH7.178–FH7.180 | golden cases `api-fhir-person-*`; `openemr-server` live `tests/oauth.rs` `fhir_person_without_the_directory_right` |
| FH7.181–FH7.183 | `openemr-db` live `tests/clinical_lookups/mappings.rs`, golden cases `api-fhir-group-*`; `openemr-server` live `tests/oauth.rs` `fhir_groups_are_not_for_patients`; `fhir_group::tests` |
| FH7.184–FH7.186 | golden cases `api-fhir-task-*`; `openemr-server` live `tests/oauth.rs` `fhir_tasks_stay_with_their_patient`; `fhir_task::tests` |
| FH7.187–FH7.189 | golden cases `api-fhir-media-*`; `openemr-server` live `tests/oauth.rs` `fhir_media_stays_with_its_patient`; `fhir_media::tests` |
| FH7.190–FH7.192 | golden cases `api-fhir-questionnaire-*`; `fhir_questionnaire::tests` |
| FH7.193–FH7.195 | `openemr-db` live `tests/clinical_lookups/forms.rs`, golden cases `api-fhir-qresponse-*`; `openemr-server` live `tests/oauth.rs` `fhir_responses_stay_with_their_patient`; `fhir_questionnaire_response::tests` |
| FH7.196–FH7.198 | `openemr-db` live `tests/clinical_lookups/mappings.rs`, golden cases `api-fhir-valueset-*`; `openemr-server` live `tests/oauth.rs` `fhir_value_sets_are_for_administrators`; `fhir_value_set::tests` |
| FH7.199 | golden cases `api-fhir-operation-*` |
| FH7.97–FH7.100 | `openemr-db` live `tests/clinical_lookups/forms.rs`, golden cases `api-fhir-goal-*`; `openemr-server` live `tests/oauth.rs` `fhir_goals_are_limited`; `fhir_goal::tests` |
| FH7.101–FH7.104 | `openemr-db` live `tests/clinical_lookups/forms.rs`, golden cases `api-fhir-care-plan-*`; `openemr-server` live `tests/oauth.rs` `fhir_goals_are_limited` (care plans too); `fhir_care_plan::tests` |
| FH7.105–FH7.108 | `openemr-db` live `tests/clinical_lookups/directory.rs`, golden cases `api-fhir-care-team-*`; `openemr-server` live `tests/oauth.rs` `fhir_care_teams_list_who_is_on_them`; `fhir_care_team::tests` |
| FH7.109–FH7.113 | `openemr-db` live `tests/clinical_lookups/directory.rs`, golden cases `api-fhir-related-person-*`; `openemr-server` live `tests/oauth.rs` `fhir_related_persons_are_ones_own`; `fhir_related_person::tests` |
| FH7.114–FH7.117 | golden cases `api-fhir-device-*`; `openemr-server` live `tests/oauth.rs` `fhir_devices_say_what_and_whether`; `fhir_device::tests` |
| FH7.118–FH7.121 | golden cases `api-fhir-specimen-*`; `openemr-server` live `tests/oauth.rs` `fhir_specimens_are_ones_own`; `fhir_specimen::tests` |
| FH7.122–FH7.127 | golden cases `api-fhir-service-request-*`; `openemr-server` live `tests/oauth.rs` `fhir_service_requests_are_limited` and `fhir_referrals_say_what_became_of_them`; `fhir_service_request::tests`, `fhir_service_request::referral::tests` |
| FH7.26–FH7.29 | `openemr-server` live `tests/oauth.rs` `a_patient_token_reaches_only_its_patient`; OpenEMR's own answers probed by hand 2026-12-07, not recorded as golden cases |
| FH7.23–FH7.25 | `openemr-server` live `tests/oauth.rs` `fhir_describes_what_is_built`, `fhir_every_search_parameter_claimed_is_answered`; `fhir_capability::tests` |
| FH7.17–FH7.22 | golden cases `api-fhir-search-*` (recorded from OpenEMR, which patients and in what order); `fhir_search::tests`; `openemr-db` live `tests/patient_search.rs` (pages) |
| FH7.12–FH7.16 | golden cases `api-fhir-patient-*` (recorded from OpenEMR); `fhir_patient::tests` |
| FH7.4, FH7.7–FH7.10 | golden cases `api-fhir-*` (recorded from OpenEMR); `openemr-server` live `tests/oauth.rs` `fhir_requests_pass_the_same_gate`; `fhir::tests` |
| FH7.3, FH7.5 | `openemr-server` live `every_fhir_route_keeps_to_the_tokens_patient`: each of the 136 routes, read from this table, asked with every read scope a patient can grant, among another patient's records. Not compared with a running OpenEMR |
| FH7.6, FH7.11 | `openemr-server` live `fhir_requests_pass_the_same_gate`: another site; the setting off, public paths too; a route not built, after the token and the ACL, each audited; a client limited to an address book entry |
