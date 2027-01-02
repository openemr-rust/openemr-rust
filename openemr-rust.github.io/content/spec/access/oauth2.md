# OAuth 2 authorization server

Normative. Part of `AC4` ([`index.md`](index.md)). How the server issues
and checks the tokens the standard API (`AP6`), FHIR (`FH7`), and the
portal API use, as OpenEMR 8.6.0 does in
`src/RestControllers/AuthorizationController.php`, the
`OAuth2AuthorizationListener`, `OAuth2DiscoveryController`, and the grants
in `src/Common/Auth/OpenIDConnect/Grant` (league/oauth2-server underneath).
Written in passes: the endpoints, the grants and their lifetimes, PKCE,
and the discovery document; then dynamic client registration; then the
authorization request; then the login; then consent and the code; then the token endpoint and
client authentication; then the password and refresh grants; then the tokens; then
introspection; then logout and the server's keys; then the scope grammar; then the server's scopes; then the consent
cards; then the SMART paths; then reading a registration; then the error bodies. **Differs from OpenEMR**
marks each deliberate difference.

## Endpoints

- **AC4.74** The server answers under `/oauth2/<site>/` (`OS1`) at exactly
  these paths, each matched whole:
  `authorize`, `token`, `registration`, `client/<path>`, `introspect`,
  `logout`, `jwk`, `provider/login`, `login`, `scope-authorize-confirm`,
  `device/code`,
  `.well-known/openid-configuration`, and the SMART paths
  `smart/patient-select`, `smart/patient-select-confirm`,
  `smart/ehr-launch-autosubmit`, and `smart/smart-style`; and, for the
  front end's pages (`W0.42`), `login/state` (`AC4.183`), `consent/state`
  (`AC4.185`) and `smart/patient-select/state` (`AC4.186`). Any other path
  under `/oauth2/` is 404, a `W0.18` problem document (not an OAuth 2
  error, so `AC4.180` does not apply). **Differs from OpenEMR:** the
  listener matches each name as a substring of the path, in the order
  `token`, discovery, `authorize`, `device/code`, `jwk`, `login`, the SMART
  paths, `scope-authorize-confirm`, `registration`, `client`, `logout`,
  `introspect`, so that `/oauth2/default/registration/token` is the token
  endpoint; here it is 404. (OpenEMR's login page is at `provider/login` and its form posts to
  `login`, both reaching the login handler because they contain `/login`; `device/code` is OpenEMR's
  name for the consent submission, not RFC 8628's device flow.)
- **AC4.75** When the global settings `rest_api`, `rest_fhir_api` and
  `rest_portal_api` are all off, every `/oauth2/` path is 404
  (OpenEMR: "API is disabled").
- **AC4.181** `<site>` is `default`, the only site until multi-site is
  specified (`OS1.9` onward); any other site is 404 as in `AC4.74`. The
  server's base URL `<base>` is `<site address>/oauth2/<site>`, where
  `<site address>` is the global `site_addr_oath`, empty by default, as
  OpenEMR's `getAuthBaseFullURL` builds it (the service runs at the web
  root, so OpenEMR's `webroot` is empty). **Note:** with `site_addr_oath`
  empty every URL the server gives is a path; the request's `Host` is
  never used, so a client cannot choose the issuer.
- **AC4.182** System scopes are on when the global
  `rest_system_scopes_api` is exactly `1` (`ServerConfig::areSystemScopesEnabled`).

## Grants and lifetimes

- **AC4.76** The token endpoint accepts the grants `authorization_code`,
  `refresh_token` and `client_credentials`, and `password` only while the
  global `oauth_password_grant` is set (not empty and not 0). Any other
  `grant_type`, or `password` while it is off, is refused with
  `unsupported_grant_type`.
- **AC4.77** Lifetimes, from `getAuthorizationServer`: an authorization
  code lives 60 seconds; an access token from `authorization_code`,
  `refresh_token` or `password` lives one hour; an access token from
  `client_credentials` lives 300 seconds, and that grant issues no refresh
  token; a refresh token lives three months (`P3M`), the ONC minimum.
  **Note:** OpenEMR's constant `GRANT_TYPE_ACCESS_CODE_TTL` (five minutes)
  is not the authorization code's lifetime; the grant is built with
  `PT1M`. The 300 seconds of `client_credentials` come from that constant.
- **AC4.78** PKCE (RFC 7636): an authorization request with a
  `code_challenge` MUST name `code_challenge_method` `S256`. A missing
  method means `plain`, which is refused, as is any other, with
  `invalid_request` and the message "Code challenge method must be one of
  `S256`" (SMART App Launch forbids `plain`).

## Discovery

- **AC4.79** `GET .well-known/openid-configuration` returns, as JSON with
  status 200, the document of `OAuth2DiscoveryController` with `<base>` the
  server's base URL (`AC4.181`): `issuer` `<base>`;
  `authorization_endpoint`, `token_endpoint`, `jwks_uri`,
  `registration_endpoint`, `end_session_endpoint` and
  `introspection_endpoint` at `<base>/authorize`, `/token`, `/jwk`,
  `/registration`, `/logout` and `/introspect`; `scopes_supported` the
  scopes of `AC4.157`; `subject_types_supported` `public`;
  `claims_supported` `profile`, `email`, `phone`,
  `family_name`, `given_name`, `fhirUser`, `locale`,
  `api:oemr`, `api:fhir`, `api:port`, `aud`, `iat`, `iss`, `exp`, `sub`;
  `id_token_signing_alg_values_supported` `RS256`;
  `token_endpoint_auth_signing_alg_values_supported` `RS256`, `RS384`;
  `claims_locales_supported` and `ui_locales_supported` `en-US`.
- **AC4.80** The discovery document describes the server as it behaves
  (RFC 8414). **Differs from OpenEMR**, which advertises what it does not
  do: `code_challenge_methods_supported` is `["S256"]` (OpenEMR also lists
  `plain`, which `AC4.78` refuses); `response_types_supported` is
  `["code"]` (OpenEMR lists six implicit and hybrid types; no implicit
  grant is enabled); `grant_types_supported` lists `authorization_code`,
  `password` while `AC4.76` allows it, `refresh_token`, and
  `client_credentials` (OpenEMR omits the last, which it serves);
  `token_endpoint_auth_methods_supported` is `client_secret_basic`,
  `client_secret_post` and `private_key_jwt`, the ways of `AC4.115` (OpenEMR
  lists the second alone); `response_modes_supported` is `["query"]` (OpenEMR
  also lists `fragment` and `form_post`, which it does not read);
  `claims_supported` leaves out `email_verified` and `phone_verified`, which
  are not sent (`AC4.135`);
  `userinfo_endpoint` is absent until a userinfo endpoint is served (no
  OpenEMR route answers it); and `require_request_uri_registration` is the
  boolean `false` (OpenEMR writes the array `["false"]`).

## Client registration

From `AuthorizationController::clientRegistration`, `ClientRepository`,
`ClientGrantTypePolicy`, and `ScopeRepository::hasScopesThatRequireManualApproval`
(RFC 7591). Every refusal below is an RFC 6749 error object with status
400 and the error code and message given.

- **AC4.81** `POST registration` takes a JSON object. A `Content-Type` not
  starting `application/json` is refused (`invalid_client_metadata`,
  "Unexpected content type"). As OpenEMR (golden `registration-empty*`),
  an empty body, `{}` and a JSON array go on as an object with no
  members, so they reach `AC4.83`'s scope check. Any other JSON value is
  `invalid_client_metadata` "Invalid JSON", and malformed JSON "No JSON
  body"; OpenEMR's kernel answers both with its own error object (pending
  `W-06`).
- **AC4.82** A client is confidential when `application_type` is exactly
  `"private"` (OpenEMR's value, not RFC 7591's `web`/`native`): it gets a
  `client_secret` and the role `user`. Any other client is public: no
  secret, role `patient`, and PKCE (`AC4.78`).
- **AC4.83** Scopes, with each scope's context (`patient`, `user`,
  `system`) read from its SMART form, either spelling of the delimiter:
  a confidential client asking any `system` scope MUST send `jwks` or
  `jwks_uri` ("jwks is invalid"); a public client asking any `user` or
  `system` scope is refused ("system and user scopes are only allowed for
  confidential clients"); then every space-separated scope MUST be one the
  server knows, else `invalid_scope`. An absent or empty `scope` is
  `invalid_scope` with hint "Specify a scope in the request or set a
  default scope" (league's empty-scope hint); confirmed by the golden
  harness, so OpenEMR's default scope list in `insertNewClient` is
  unreachable.
- **AC4.84** Of the metadata, `contacts`, `application_type`,
  `client_name`, `logo_uri`, `redirect_uris`, `post_logout_redirect_uris`,
  `token_endpoint_auth_method`, `policy_uri`, `tos_uri`, `jwks_uri`, `jwks`,
  `sector_identifier_uri`, `subject_type`, `default_max_age`,
  `require_auth_time`, `default_acr_values`, `initiate_login_uri`,
  `request_uris`, `response_types`, `scope`, `dsi_type` and
  `dsi_source_attributes` are read; others are ignored. Three are limited:
  `token_endpoint_auth_method` to `client_secret_basic`,
  `client_secret_post`, `private_key_jwt`; `subject_type` to `pairwise`,
  `public`; `dsi_type` to `none`, `evidence`, `predictive`. Another value
  is refused ("Unsupported <key> value : <value>").
  A list (`contacts`, `redirect_uris`, `request_uris`,
  `post_logout_redirect_uris`, `response_types`, `default_acr_values`)
  MUST be an array of strings, numbers or booleans ("<key> must be an
  array"), `scope` a string ("scope must be a string"), and any other
  value but `jwks` and `dsi_source_attributes` a string, number, boolean or
  null ("<key> must be a scalar"), each `invalid_client_metadata`.
  **Differs from OpenEMR**, where Symfony's request bag throws on these
  and the answer is not an OAuth 2 error.
- **AC4.85** `jwks`, an object or a JSON string of one, MUST hold a `keys`
  array of objects each with a non-empty string `kty` ("jwks must be a JSON
  object containing a keys array", "jwks contains an invalid JSON Web
  Key"), and at least one key ("jwks must contain at least one key";
  **differs from OpenEMR** 8.6.0, which stored an empty set; its later
  commit `fd28fb35` refuses it). A key set of more than 50 keys checks no
  assertion (later OpenEMR's `9f01ce47`). `jwks_uri` MUST be a string and
  an `https` URL that does not resolve to a loopback, private, link-local, or cloud metadata address
  (OpenEMR's `SsrfSafeUrlValidator`); a rejected one is written to the
  audit log (event `oauth-jwks-uri-rejected`, the reason in the comment,
  `AU5`) and refused with only "jwks_uri is not an acceptable URL".
  Refused too, as reserved: shared (`100.64.0.0/10`),
  protocol-assignment, documentation and benchmarking addresses, and
  NAT64's local-use prefix (`64:ff9b:1::/48`); an address under NAT64's
  well-known prefix (`64:ff9b::/96`) is judged by the IPv4 address in it.
  **Differs from OpenEMR** 8.6.0, which took these; OpenEMR's later
  `SsrfSafeUrlValidator` (commit `29eb7799`) refuses them.
- **AC4.86** `grant_types`: when absent, `authorization_code`, plus
  `client_credentials` for a confidential client with `jwks` or `jwks_uri`
  and a `system` scope. When sent, it MUST be a non-empty array of
  supported grants (`AC4.76`), duplicates dropped; `["refresh_token"]`
  alone is refused ("refresh_token requires a grant that issues refresh
  tokens"); `client_credentials` only for that backend-services client
  ("client_credentials requires a confidential client with jwks or
  jwks_uri and system scopes"); `password` is dropped, being granted only
  by an administrator, and when nothing but `refresh_token` is left the
  result is `["authorization_code"]`. At the token endpoint a client may
  use its grants, and `refresh_token` when it has `authorization_code` or
  `password`; a stored `grant_types` naming no supported grant counts as
  `authorization_code`.
- **AC4.87** `redirect_uris` MUST be a non-empty array (else
  `invalid_redirect_uri`, "redirect_uris is invalid" or "redirect_uris must
  be a non-empty array"); each entry a non-empty string ("redirect_uri must
  be a non-empty string") that is an absolute URL with a scheme
  ("redirect_uri must be an absolute URL with a scheme"); an `http` or
  `https` entry MUST have a host ("web redirect_uri must have a non-empty
  host") and no user information or backslash ("web redirect_uri must not
  contain user information or a backslash"; **differs from OpenEMR**, which
  takes both, though parsers disagree on which host such a URI names); any
  other scheme MUST contain a `.`, a reverse-domain private-use
  scheme (RFC 8252 §7.1; "redirect_uri scheme must be http, https, or a
  reverse-domain private-use scheme (RFC 8252 §7.1)").
- **AC4.188** `client_name` MUST be given, not blank, and at most 80
  characters, the length of its column ("client_name must be a non-empty
  string", "client_name must be at most 80 characters"), each
  `invalid_client_metadata`, after every other check. **Differs from
  OpenEMR**, which fails with `server_error` when the row is not stored.
- **AC4.88** `post_logout_redirect_uris`, when sent, is checked as
  `AC4.87` checks `redirect_uris`, with `invalid_client_metadata`.
  **Differs from OpenEMR**, whose check (`has(...) && !has(...)`) can never
  fail, so any value is stored; the logout redirect allowlist reads it.
- **AC4.89** A new client is disabled, to be enabled by an administrator,
  when it is public and asks `launch`, when the global
  `oauth_app_manual_approval` is `1`, or when it is confidential and asks
  any `user` or `system` scope; otherwise it is enabled at once (ONC: a
  patient's app of choice, `patient` scopes only, is not held back).
- **AC4.90** Generated values, each from the operating system's random
  source (`AC4.61`) as unpadded base64url: `client_id` and
  `registration_access_token` of 32 bytes, `client_secret` of 64, and the
  registration path of 16. The secret is stored encrypted as a CryptoGen
  database value (`AC4.56`); the client is written in one transaction,
  and a failure is `server_error` ("Try again. Unable to create account").
- **AC4.91** Success is 201 with `Cache-Control: no-store` and
  `Pragma: no-cache`, and a JSON object: `client_id`, `client_secret` (`""`
  for a public client), `registration_access_token`,
  `registration_client_uri` (`<base>/client/<path>`), `client_id_issued_at`
  (Unix seconds), `client_secret_expires_at` `0`, then `client_role`,
  `grant_types`, and each metadata value read (`AC4.84`), the lists as
  arrays, `jwks` as an object, `require_auth_time` as a boolean, and
  `dsi_type` as its name. **Note:** OpenEMR echoes values it does not
  store (among them `token_endpoint_auth_method`, `subject_type`,
  `logo_uri`, `request_uris`); which of them the server keeps is part of
  the `oauth_clients` table, unchanged (`SC2`), so the same.

## The authorization request

From `AuthorizationController::oauthAuthorizationFlow` and
`CustomAuthCodeGrant::validateAuthorizationRequest`, over
league/oauth2-server 8's `AuthCodeGrant`.

- **AC4.92** `authorize` takes its parameters from the query string, or
  from a form body on `POST` (SMART App Launch requires both), the body
  read as if it were the query.
- **AC4.93** `response_type` missing or empty is `invalid_request`;
  present but not `code`, or sent without a `client_id`, is
  `unsupported_response_type` ("The authorization grant type is not
  supported by the authorization server.", hint "Check that all required
  parameters have been provided"): league answers only a request with
  both, and OpenEMR remaps its `unsupported_grant_type` (RFC 6749
  §4.1.2.1). The checks then run in this order: `AC4.94`, the challenge
  method of `AC4.97`, `AC4.95`, `AC4.96`, the scopes and challenge of
  `AC4.97`, and last the grant check of `AC4.95`.
- **AC4.94** `aud`, when sent without `launch`, MUST be one of the
  server's FHIR base URL, `<site address>/apis/<site>/api`, and
  `<site address>/apis/<site>/portal`; with `launch` it MUST be sent and
  be one of them; otherwise `invalid_request` ("Aud parameter did not match
  authorized server"). `launch`, when sent, MUST be a launch token this
  server issued (`AC4.168`), else `invalid_request` ("launch parameter was
  incorrectly formatted or did not originate from this server"); the token
  itself is never logged, only its length and SHA-256.
- **AC4.95** The client: (`client_id` is required by `AC4.93`); an
  unknown client is `invalid_client`; a client not registered for
  `authorization_code` (`AC4.86`) is `unauthorized_client`, sent to the
  validated redirect URI. A disabled client (`AC4.89`) is `invalid_client`.
  **Differs from OpenEMR**, which lets a disabled client through
  `authorize` and the user's login and refuses it only when it exchanges
  the code.
- **AC4.96** `redirect_uri`, when sent, MUST equal one of the client's
  registered URIs, except that an `http` URI on `127.0.0.1` or `[::1]`
  matches whatever its port (RFC 8252 §7.3): its whole authority is that
  address and at most a `:` and a port of 0 to 65535, anything else being
  compared as it is written; when not sent, the client
  MUST have exactly one, which is used. Otherwise `invalid_client`. A
  `redirect_uri` sent as an array is `invalid_request`.
- **AC4.97** A `code_challenge` sent (even empty) with a
  `code_challenge_method` other than `S256`, or none, is
  `invalid_request` ("Code challenge method must be one of `S256`").
  `scope` is split on spaces, empty items dropped, and each checked
  against the scopes the server knows: the first unknown one is
  `invalid_scope`, sent to the redirect URI (`AC4.180`), its hint
  HTML-escaped as league writes it. A `code_challenge` MUST be 43 to 128
  characters from `A-Z a-z 0-9 - . _ ~` (RFC 7636 §4.2, "Code challenge
  must follow the specifications of RFC-7636."), and a public client
  (`AC4.82`) MUST send one ("Code challenge must be provided for public
  clients"); both `invalid_request`. Read from league/oauth2-server
  8.5.5 (`cc87783`, the version OpenEMR 8.6.0 locks).
- **AC4.98** A valid request is held server side (`state`, `scope`,
  `client_id`, the client's role, `launch`, the redirect URI, and `nonce`
  when sent, for the ID token) and answered with 307 to
  `<base>/provider/login`, which takes the request's method, `GET` or
  `POST`. When `launch` is sent and the client may skip
  the authorization screens for an EHR launch, a user already signed in to
  the EHR goes straight to the launch (`AC4.170`).
- **AC4.99** A refusal before the redirect URI is validated is an RFC 6749
  error object (status 400, or 401 for `invalid_client`); the request held
  so far is discarded. An unexpected failure is 500 with a fixed message.
  **Differs from OpenEMR**, which writes the exception's own message into
  the 500 body.
- **AC4.187** A request to `authorize` starts anew: the user bound to an
  earlier request in the same session, that request's patient, and a
  sign-in waiting for its second factor are forgotten before anything is
  checked, so each request has its own sign-in. **Differs from OpenEMR**,
  whose session keeps the earlier user.

## Login

From `AuthorizationController::userLogin` and `verifyLogin`. Each message
shown passes through `xl()` (`TR13`).

- **AC4.100** `GET provider/login` and `GET login`, for the request held by
  `AC4.98`, answer `303` to the front end's sign-in page,
  `/oauth/sign-in`; with none held, a `500` problem document. The page
  names the client, posts a form to `<base>/login`, and sends `username`, `password`, `email` (asked when the global
  `enforce_signin_email` is on), `user_role` (`api` for staff; `portal-api`
  for a patient, offered while `rest_portal_api` or `rest_fhir_api` is on),
  `persist_login`, and a CSRF token bound to the session. A post with
  neither username nor password answers as `GET` does. Amended 2026-12-07:
  the server rendered the page itself before (`W0.42`).
- **AC4.183** `GET login/state` tells the sign-in page what to show, as
  JSON, `Cache-Control: no-store`: `client_name`; `step`, `password` or
  `code` (`AC4.103`); in the `code` step, `totp`, whether to ask for a code,
  and `u2f`, the security key request or `null`; `csrf_token`; `ask_email` and `patients`, whether to
  ask for an email and to offer a patient sign-in (`AC4.100`); and
  `message`, the English constant of the last refusal or `null`. A message
  is given once. With no request held it is a `404` problem document.
- **AC4.184** **Shows** and **asks** in `AC4.101`–`AC4.105` mean: a `POST
  login` that does not go on to `AC4.106` answers `303` to
  `/oauth/sign-in`, which then reads `AC4.183`'s `step` and `message`. The
  page translates the message (`TR13`) and gives the client's name as text,
  never as markup.
- **AC4.101** A `user_role` other than `api` or `portal-api` shows the form
  again with "Sorry, verify the information you have entered is correct";
  a CSRF token that does not match shows it with "Sorry. Invalid CSRF!" and
  is recorded as a CSRF violation. Either way the submitted credentials are
  discarded and not checked.
- **AC4.102** Staff (`api`): the username and password are checked by
  the sign-in rules (`AC4.30`–`AC4.36`) as an `api` event, with their
  counters, blocks and audit rows (the email is not checked for staff:
  `AuthUtils::confirmPassword` reads it only for patients); a post with
  no `user_role` is refused like a wrong password; any failure shows the form again with
  "Sorry, verify the information you have entered is correct".
- **AC4.103** A staff user with a second factor (`AC4.60`) is asked for its
  code before anything else happens. A TOTP code is checked as `AC4.58`
  and `AC4.59`; a wrong or malformed code is an audit failure
  (`logAuthFailure`, MFA event, "OAuth2 MFA (<type>) code incorrect", the
  type `TOTP`, `U2F` or `unknown`), counts against the user's MFA limits
  (a malformed code included), and shows "Sorry, Invalid code!"; success
  resets the MFA counters for the user and the client address. U2F follows
  `AC4.67`. A failure while checking shows "Sorry, an error occurred while
  processing your request. Please try again later."
  **Differs from OpenEMR:** the code form does not carry the username and
  password again for a second check; the login whose password passed is
  held in the session for at most 300 seconds (`AC4.58`'s challenge
  time), and on a correct code the account must still be active with the
  same password hash, else the login form shows the message of `AC4.102`.
  A user with security keys is also, or only, offered them (`AC4.67`'s
  request, in `AC4.183`'s `u2f`): the page posts `mfa_type` `U2F` with
  `mfa_token` the JSON of the key's answer (`key_handle`,
  `client_data_json`, `authenticator_data`, `signature`), checked as
  `AC4.67` checks it; a refusal, a malformed answer included, is the wrong
  code of this requirement, of type `U2F`. Amended 2026-12-07: keys were not
  offered here before.
- **AC4.104** The request is bound to the user only once the password and
  any second factor have both passed; an intermediate step (the code form,
  a wrong code, an error) leaves no identity on it. The password is then
  discarded, and `persist_login` remembered for the consent step. The
  session gets a new id as the user is bound, so an id known before the
  sign-in is of no use.
- **AC4.190** The bound user MUST still be active, under the same name and
  with the password hash they signed in with (as `AC4.63`), when the consent
  is shown, when it is answered, and when a patient is chosen; otherwise the
  request ends. A password change also revokes the user's codes not yet
  redeemed. **Differs from OpenEMR**, where a password change ends neither.
- **AC4.105** Patients (`portal-api`) sign in with portal credentials,
  which are specified with the patient portal (`PT12`). Until then a
  `portal-api` login is refused with the message of `AC4.102`. **Differs
  from OpenEMR** for now, which checks the portal credentials and binds the
  request to the patient's UUID, with no second factor.
- **AC4.106** After login: `303` to the SMART patient selection when the
  request needs a patient context (`AC4.171`), otherwise to
  `<base>/scope-authorize-confirm`. **Differs from OpenEMR**, which answers
  `307`: that makes the browser send the form, with the password, again
  (RFC 9700 §4.12), and those pages take a `GET`. Amended 2026-12-07: with
  `307` a browser got `405` and no sign-in could finish.

## Consent and the code

From `AuthorizationController::scopeAuthorizeConfirm`, `authorizeUser`,
`denyAuthorizationRequest`, and `saveTrustedUser`.

- **AC4.107** `GET scope-authorize-confirm`, for the held request
  (`AC4.98`) and its signed-in user (`AC4.104`), answers `303` to the front
  end's consent page, `/oauth/authorize`; with no held client, or one no
  longer registered, a `400` problem document. Amended 2026-12-07: the
  server rendered the page itself before (`W0.42`). The page offers the requested scopes the client is registered for, others
  dropped unshown: resource permission scopes as cards with a choice per
  permission, `openid` and the OpenID Connect identity scopes not as
  choices but carried as given, a scope whose constraint the page cannot
  show dropped and never granted, and each other scope as a choice with its
  description (or the scope itself). `offline_access` is shown as a notice
  that access lasts until the date three months from today (`AC4.77`).
  The form posts to `<base>/device/code` with the CSRF token of `AC4.100`
  and either `proceed` or `deny`. The page MUST NOT restrict where that
  form may lead (a `form-action` policy would), since its answer goes on to
  the application.
- **AC4.185** `GET consent/state` tells that page what to show, as JSON,
  `Cache-Control: no-store`: `client_name`; `username`; `csrf_token`;
  `cards` (`AC4.164`), each its `key`, `name`, `context`, `description`
  (English constants, `AC4.161`), requested `actions` (`value`, `label`)
  and `categories` (`value`, `label`, `selected`); `carried`, the scopes
  sent as given; `scopes`, the other choices, each its `value` and `label`
  (its description, `AC4.161`); and `offline_until`, the date,
  or `null`. With nothing to consent to (`AC4.107`'s `400`) it is a `404`
  problem document. The page translates the constants (`TR13`).
- **AC4.108** A consent submission with no held request is 204 with no
  body. When the client has since been deleted or disabled, it is a 400
  problem document and the held request ends.
- **AC4.109** A CSRF token that does not match is recorded as a CSRF
  violation and answered with a 400 problem document, ending the held request,
  with no redirect. `deny` wins over `proceed`: it ends the request and
  redirects to the request's redirect URI (else the client's first) with
  the request's `state` first (as OpenEMR builds it), then league's
  `accessDenied`: `error=access_denied`, `error_description` "The
  resource owner or authorization server denied the request.", `hint`
  "The user denied the request", and `message` (`AC4.180`), issuing no
  code. A submission with
  neither is a 400 problem document.
- **AC4.110** On `proceed` the granted scopes are those the user left
  chosen, each kept only when a requested scope (after `AC4.107`'s
  filtering) grants it: a user may narrow the request, as by unticking a
  permission, never widen it. A refresh token is issued with the code's
  tokens only when `offline_access` is granted.
- **AC4.111** The code: 302 to the redirect URI with `code` and `state`.
  The code is opaque to the client and binds the client, the redirect URI,
  the granted scopes, the user, the PKCE challenge, and its expiry
  (`AC4.77`); it is redeemed once. It is 32 random bytes, unpadded
  base64url. **Differs from OpenEMR**, whose code is league's encrypted
  payload: what it binds is kept server side (`AC4.112`).
- **AC4.112** Before the redirect the server records the trusted user
  (`oauth_trusted_user`, unchanged under `SC2`): client, user UUID (made
  and registered when the user has none), requested scopes,
  `persist_login` (from the login), the code, the held request's state,
  and grant `authorization_code`, replacing the row for the same client
  and user; two recorded at once take turns, so there is one row. **Differs from OpenEMR:** `code` holds the code's SHA-256
  (hex), never the code, and `session_cache` holds what the code binds
  (`AC4.111`) as JSON rather than PHP's session; the token
  endpoint reads it (the grants pass). A failure to record it is a failure
  of the request (`AC4.113`), and no code is sent.
- **AC4.113** Throughout `/oauth2/`, an unexpected failure ends the held
  request and is answered 500 with a fixed message, never the exception's
  own text (`AC4.99`; OpenEMR writes it in `authorizeUser` too).

## The token endpoint and client authentication

From `AuthorizationController::oauthAuthorizeToken`, the four custom
grants' `validateClient`, `ClientRepository::validateConfidentialClientSecret`
and `JWTClientAuthenticationService`.

- **AC4.114** `token` takes a form body. `OPTIONS` is 200 with no body.
  `grant_type` missing or empty is `invalid_request` ("The grant_type
  parameter is required"); one not enabled (`AC4.76`) is
  `unsupported_grant_type`. Each refusal is an RFC 6749 §5.2 error object;
  an unexpected failure is 500 with `{"error":"server_error",
  "error_description":"An unexpected server error occurred processing the
  request."}`, as OpenEMR.
- **AC4.115** A client authenticates in one of two ways. With
  `client_assertion_type` `urn:ietf:params:oauth:client-assertion-type:jwt-bearer`
  and a non-empty `client_assertion`, by the assertion (`AC4.117`), the
  client named by its `sub`; otherwise by `client_id` and `client_secret`,
  from the body or HTTP Basic. A non-empty `client_id` sent with an
  assertion MUST be its `sub`, else `invalid_client` (RFC 7521 section
  4.2; **differs from OpenEMR** 8.6.0, which ignored it; OpenEMR's later
  commit `138abcc9` refuses it). An unknown or disabled client is
  `invalid_client` (401). Then the client MUST be registered for the grant
  it asks for (`AC4.86`), else `unauthorized_client`.
  **Differs from OpenEMR**, where league checks enabled and grant only
  for a confidential client: here a public client is held to both.
- **AC4.116** By secret: a public client (`AC4.82`) passes without one; a
  confidential client MUST send one, compared in constant time with its
  stored secret decrypted (`AC4.56`); a missing,
  wrong, or undecryptable secret is `invalid_client`. A secret is never
  logged.
- **AC4.117** By assertion (RFC 7523, `private_key_jwt`): the client MUST
  have `jwks` or a `jwks_uri` (`AC4.84`); a stored `jwks_uri` is checked
  again before each fetch as at registration, a refusal being audited as
  `oauth-jwks-uri-rejected` ("jwks_uri rejected at read path for
  client_id=<id>: <reason>"), and is fetched over HTTPS to the addresses
  that check resolved, at most 262,144 bytes. The assertion MUST be a
  signed JWT with header `alg` `RS384`, the only algorithm accepted
  (`W0.29`), verified with the RSA key whose `kid` matches its header, or,
  for a header without one, the only key that could have signed it. A key
  signs only when it has 2048 to 8192 bits, an exponent of at most 32
  bytes, and no other `alg`, `use` or `key_ops`; a `kid` that is empty or
  not a string names none (**differs from OpenEMR** 8.6.0, which used the
  first RSA key whatever the header said; its later commits `22026fc7` and
  `9f01ce47` choose as this does); and `iss` and `sub` MUST equal the
  client id, `aud` MUST include the token URL (`<base>/token`), `nbf` and
  `iat` MUST hold within one minute's clock drift, the assertion is expired
  from its `exp` (**differs from OpenEMR** 8.6.0, which gave `exp` the
  minute too; its later commit `8a2fcee8` does not), `exp` MUST
  be at most 24 hours ahead, `iat` at most five minutes old, and `jti`
  MUST be present and unused (`AC4.118`). A wrong `sub` or `iss`, a far
  `exp`, an old `iat`, or no `jti` is `invalid_request` ("Invalid subject
  claim", "Invalid issuer claim", "Token expiration exceeds maximum allowed
  time", "Token issued too far in the past", "Missing jti claim"); a failed
  signature, audience, time or replay check is `invalid_client` (status 400,
  "Client authentication failed"); a malformed JWT or unusable key set is
  `invalid_client`. Malformed is as lcobucci/jwt 5.7's `Parser` reads it
  (`src/Token/Parser.php`): not three parts, a header or claims that are
  not a JSON object or have an empty name, a header with `enc`, or an
  `iat`, `nbf` or `exp` that is neither a number nor a string PHP's
  `is_numeric` takes (so `"NaN"` and `"inf"` are malformed). Only a confidential client's assertion is checked, as
  league checks only a confidential client's credentials. The claims are
  checked first, then the key set is read, then the key and signature are
  checked, so an assertion refused for its claims causes no fetch (amended
  2026-12-22: the key set was read first, and a refusal for the claims now
  comes before one for the key). Redirects are not followed, and a fetch has
  ten seconds. No database connection is held during a fetch; at most 16
  fetches run at once and two for one client, a third being
  `invalid_client`. A fetched key set is used again for five minutes when it
  has the RSA key the header's `kid` names, so a key a client withdraws can
  work that much longer. **Differs from OpenEMR:** it fetches every time,
  before the claims; a
  missing `exp` is `invalid_client` (400), where OpenEMR fails with
  `server_error` when it records the `jti`; and the header's `kid`
  chooses the key, where OpenEMR's signer never sees the header and always
  takes the first RSA key.
- **AC4.118** An accepted assertion's `jti` is recorded with the client and
  its `exp` (`jwt_grant_history`); a later assertion from the same client
  with a recorded `jti` that `AC4.117` could still accept is refused (the
  record counts until a minute past its `exp`), also when the two come
  at once. A failure to record is `server_error`. **Differs from OpenEMR**, which
  looks the `jti` up across every client, so one client's `jti` can block
  another's, and compares the stored time with a Unix number in SQL (to
  confirm with the golden harness).
- **AC4.119** The `client_credentials` grant accepts only an assertion: a
  request without one (a secret is ignored) is `invalid_request`, hint
  "assertion type is not supported" (corrected: it was `invalid_client`;
  `CustomClientCredentialsGrant::getClientCredentials`). An unknown,
  public or disabled client is `invalid_client`, then the assertion is
  checked (`AC4.116`–`AC4.118`). A `redirect_uri` sent to it MUST be one
  of the client's (`AC4.96`). The token lives 300 seconds (`AC4.77`).
- **AC4.120** Exchanging a code (`authorization_code`): `code` is
  required (`invalid_request`). The code MUST be one this server issued
  (`AC4.111`), unexpired, unrevoked, and unredeemed, issued to this client,
  and, when it was issued for a `redirect_uri` the request sent, presented
  with the same one; otherwise `invalid_grant` or `invalid_request`. A
  code bound to a challenge MUST come with a `code_verifier` of 43 to 128
  characters (`AC4.97`) whose S256 transform equals it, else
  `invalid_request` or `invalid_grant`. The trusted-user record for the
  code (`AC4.112`) MUST exist and hold the request's state, else
  `invalid_request` ("Bad request"). **To confirm with the golden
  harness:** the code checks and their messages are league/oauth2-server
  8's.
- **AC4.121** A redeemed code is revoked (its digest recorded in
  `oauth_auth_code_revocations` when the code is checked, as league's
  `isAuthCodeRevoked` does, so a check failing after it spends the code), so a second exchange is refused
  (`AC4.120`). Each token response is JSON with `Cache-Control: no-store`
  and `Pragma: no-cache` (RFC 6749 §5.1). A refresh token is 32 random
  bytes, unpadded base64url, then `.` and its access token's id (public,
  as in the JWT, to find the scopes and context at the next refresh),
  stored only as its SHA-256 (hex). **Differs
  from OpenEMR**, whose refresh token is league's encrypted payload, its
  identifier stored.

## The password and refresh grants

From `CustomPasswordGrant`, `UserRepository::getAccountByPassword`,
`saveTrustedUserForPasswordGrant`, `CustomRefreshTokenGrant` and
`RefreshTokenRepository`, over league/oauth2-server 8's `PasswordGrant`
and `RefreshTokenGrant`.

- **AC4.122** The password grant (`AC4.76`) authenticates the client by
  secret (`AC4.116`; it accepts no assertion), then requires `username`,
  `password` and `user_role`, each `invalid_request` naming the missing
  one, and `email` when `user_role` is `patient`. `oauth_password_grant`
  says which roles may use it: 1 staff (`users`), 2 patients, 3 both.
- **AC4.123** Staff: the password is checked by the sign-in rules
  (`AC4.30`–`AC4.36`, mode `api`). A wrong password, a role the setting
  does not allow, or any other role is `invalid_grant` ("Failed
  Authentication"). The user is identified by their `users.uuid` (made when
  missing, as `uuid_registry` does).
- **AC4.124** A staff user with a second factor MUST also send `mfa_token`,
  a TOTP code (`AC4.58`, `AC4.59`); the grant has no other factor. These
  are OpenEMR's errors, outside RFC 6749, kept for its clients:
  - a user whose factors do not include TOTP: `mfa_not_supported` (403,
    "MFA required but not supported for this user via password grant.");
  - no code: `mfa_token_required` (401, "MFA token required."); a malformed
    code is the same answer and counts against the MFA limits;
  - a wrong code: `mfa_token_invalid` (401, the TOTP check's message), and
    counts against them;
  - a code from a user with no second factor: `mfa_not_supported` (403,
    "MFA not supported.").
  Success resets the MFA counters for the user and the client address.
- **AC4.125** Patients: refused with `invalid_grant` ("Failed
  Authentication") until portal credentials are specified (`PT12`), as
  `AC4.105`. **Differs from OpenEMR** for now.
- **AC4.126** A password grant answers with a refresh token only when
  `offline_access` is granted, as OpenEMR's `OEIdTokenResponse` answers
  (corrected: league issues one whatever the scopes, but the response
  leaves it out), and records the trusted user (`AC4.112`) with grant
  `password`, persist login 0, the requested scope, and the ID token in
  place of the code. **Differs from OpenEMR** where no ID token is issued
  (no `openid` scope): OpenEMR records an empty code; here the record
  holds the access token's identifier.
- **AC4.127** The refresh grant authenticates the client by secret or by
  assertion (`AC4.115`). The refresh token MUST be one this server issued,
  to this client, unexpired and unrevoked (`invalid_request` or
  `invalid_grant`). A `scope` sent with it MUST be within the scopes the
  token was issued with (`invalid_scope`); without one, those scopes are
  kept, less those the client's registration no longer grants (`AC4.159`;
  **differs from OpenEMR**, which keeps them). The new access token keeps the
  old one's context (the patient and encounter of a SMART launch).
- **AC4.128** Refresh tokens rotate: each use revokes the refresh token
  and its access token, and issues a new refresh token, valid three months
  from then (`AC4.77`). A refresh token is stored (`api_refresh_token`)
  with its user, client and expiry; revocation sets `revoked`. **To confirm
  with the golden harness:** the messages of `AC4.127` are
  league/oauth2-server 8's.
  As OpenEMR (`OEIdTokenResponse`), the new refresh token is sent only
  when `offline_access` is among the new scopes, and a refreshed ID token
  has no `nonce`. The old refresh token is revoked only if it still was
  not, so of two uses at once only one succeeds; the revocation and the new
  tokens are one transaction, so a failure leaves the old token usable. The
  client is checked
  first: an assertion whatever the client, a secret only from a
  confidential one; then the refresh token ("Cannot decrypt the refresh
  token", "Token is not linked to client", "Token has expired", "Token
  has been revoked": `invalid_grant`, "The refresh token is invalid.");
  then each scope, which MUST be known and among the old ones
  (`invalid_scope`).

## The tokens

From `OEIdTokenResponse`, `AccessTokenEntity`, `AccessTokenRepository`,
`ClaimExtractor`, `ClaimRepository`, `UserEntity::getClaims`,
`SMARTSessionTokenContextBuilder` and `CustomClientCredentialsGrant`.

- **AC4.129** An access token is a JWT signed `RS256` with the server's
  private key (the JWK pass), with `iss` `<base>`, `aud` the client id,
  `jti` a fresh token id, `iat` and `nbf` the time of issue, `exp`
  (`AC4.77`), `sub` the user's UUID, and `scopes` the granted scope
  names as a JSON array. `iat`, `nbf` and `exp` are whole seconds.
  **Differs from OpenEMR**, whose `iat` and `nbf` carry microseconds.
- **AC4.130** A `client_credentials` token's user is OpenEMR's system user
  (username `oe-system`); without one the grant is `server_error` ("Server
  was not properly setup"). The grant records the trusted user (`AC4.112`)
  with no code, persist login 0, and grant `client_credentials`.
- **AC4.131** Each access token is stored (`api_token`, unchanged under
  `SC2`): user UUID, the token id (`jti`, never the token itself), expiry,
  client, the granted scopes as JSON, and the launch context as JSON
  (`AC4.133`). An id already stored is generated again.
- **AC4.132** The token response is 200 JSON (`application/json;
  charset=UTF-8`, `Cache-Control: no-store`, `Pragma: no-cache`) with
  `token_type` `Bearer`, `expires_in` in seconds, `access_token`,
  `scope` (the granted scopes without the `api:` ones, space-separated),
  `refresh_token` when one is issued (`AC4.110`, `AC4.126`, `AC4.128`),
  `id_token` when `openid` is granted, and the launch context's fields.
- **AC4.133** Launch context: with `launch/patient` granted, `patient` (the
  selected patient's UUID), `need_patient_banner` true, and
  `smart_style_url`; with `launch` granted, from the launch token,
  `patient` (and `need_patient_banner` false), `encounter`, `intent`,
  `fhirContext` (an appointment as `Appointment/<uuid>`, then the token's
  references), `appContext`, and `smart_style_url`, which is
  `<base>` plus the SMART style path (`AC4.174`). A launch for another
  patient than the signed-in patient, or a portal launch used by staff, is
  `invalid_launch_context`. A refreshed token keeps `patient`, and for
  `launch` also `encounter`, `intent`, `fhirContext` and `appContext`.
- **AC4.134** An ID token (OpenID Connect) is a JWT signed `RS256` with the
  same key, with `iss` `<base>`, `aud` the client id, `sub` the user's
  UUID, `iat`, `exp` the access token's, `nonce` when the authorization
  request sent one (`AC4.98`), and the claims its scopes grant: `profile`
  gives `name`, `family_name`, `given_name`, `middle_name`,
  `preferred_username`, `locale` (`US`) and the other profile claims
  (empty); `email` gives `email`; `phone` gives `phone_number`; and each of
  `fhirUser`, `family_name`, `given_name`, `locale`, `api:oemr`,
  `api:fhir` and `api:port` granted as a scope gives the claim of that
  name (`fhirUser` the user's FHIR resource URL, the `api:` claims true).
  A user with no account gives empty claims and `preferred_username`
  `unknown`.
- **AC4.135** **Differs from OpenEMR:** `email_verified` and
  `phone_number_verified` are not sent. OpenEMR sends both as true for
  every user though it verifies neither, and a client that links accounts
  by a verified address would trust it (OpenID Connect Core §5.1).

## Introspection

From `TokenIntrospectionRestController` and `JsonWebKeyParser` (RFC 7662).

- **AC4.136** `POST introspect` takes a form body with `token`,
  `token_type_hint` (`access_token` or `refresh_token`), and client
  authentication. Every answer is 200 JSON with `Cache-Control: no-store`
  and `Pragma: no-cache`. **Differs from OpenEMR**, whose headers are
  discarded (PSR-7 `withHeader` results not kept), so it sends neither.
- **AC4.137** The caller authenticates as at the token endpoint
  (`AC4.115`–`AC4.118`): by assertion, where a `client_id` also sent
  MUST equal the assertion's; or by `client_id` and, for a confidential
  client or any client holding a secret, `client_secret`. A client that is
  unknown, disabled, or fails authentication, a missing `token`, a hint
  other than those two, or any other failure is answered
  `{"active":false}`, as OpenEMR, never an error; the cause is logged
  without the token.
- **AC4.138** Without a hint, a token of three dot-separated parts is read
  as an access token, any other as a refresh token.
- **AC4.139** An access token is active when its signature verifies
  (`RS256`, the server's public key), it has not expired, its `jti` is
  stored and not revoked (`api_token.revoked`), a trusted-user record exists for the
  caller and its `sub` (`AC4.112`), and its `aud` is the caller. The
  answer: `active` true, `scope` (its `scopes`, space-separated),
  `exp` (Unix seconds), `sub`, `jti`, `aud`, `iss`, `client_id`, the
  stored launch context's fields (`AC4.133`, never overriding those), and
  `fhirUser` for the stored user.
- **AC4.140** A refresh token is active when its digest is stored
  (`AC4.121`), it has not expired, is not revoked
  (`api_refresh_token.revoked`), has a trusted-user record for the caller
  and its user, and was issued to the caller. The answer: `active` true,
  `status` `active`, `scope` (its access token's scopes,
  space-separated), `exp`, `sub`, `client_id`. **Differs from
  OpenEMR**, which gives a refresh token's `scope` as a JSON array (RFC
  7662 §2.2 says a space-separated string) and its `jti`: this project's
  refresh tokens have no id of their own (`AC4.121`), and `jti` is
  optional in RFC 7662.
- **AC4.141** A token not active for any reason, or issued to another
  client, is answered `{"active":false}` alone. **Differs from OpenEMR**,
  which, for the caller's own token, adds `status` (`expired`,
  `revoked`, `failed_verification`, `invalid_signature`) and the token's
  claims, and for an access token that fails verification still adds the
  stored context of the `jti` it names; RFC 7662 §2.2 says nothing more
  should be disclosed about an inactive token. An active answer carries
  `status` `active`, as OpenEMR.

## Logout

From `AuthorizationController::userSessionLogout`,
`parseAndVerifyIdTokenHint` and `buildLogoutRedirectIfAllowlisted`
(OpenID Connect RP-Initiated Logout).

- **AC4.142** `GET logout` takes `id_token_hint` (required, else
  `invalid_request` "Id token missing from request"),
  `post_logout_redirect_uri`, and `state` from the query.
- **AC4.143** The hint MUST be a JWT signed `RS256` with the server's key
  (`AC4.134`) and issued by `<base>`; its expiry is not checked (RP-Initiated
  Logout §2 allows an expired one). Otherwise `invalid_request` ("Id token
  hint could not be parsed", "Id token hint has an unsupported shape", "Id
  token hint failed verification"); an unreadable server key is
  `invalid_request` with status 500 ("Id token hint cannot be verified").
- **AC4.144** The hint names the client (`aud`, or its first element) and
  the user (`sub`). With a trusted-user record for them (`AC4.112`), its
  stored `nonce` MUST equal the hint's (both absent counts as equal), else
  `invalid_request` ("Id token not issued from this server"); the record
  is then deleted, which makes the client's tokens for that user inactive
  (`AC4.139`, `AC4.140`). Without one, nothing is deleted.
- **AC4.145** Then, when `post_logout_redirect_uri` is exactly one of the
  client's registered logout URIs (`AC4.88`), the answer is 307 to it, with
  `state` appended as a query parameter when sent. Otherwise: after a
  deletion, 200 `text/plain; charset=UTF-8` "You have been signed out.
  Thank you."; without a record, 401 `text/plain; charset=UTF-8` "You are
  currently not signed in." (each through `xl()`, `TR13`). An
  unregistered redirect URI is ignored, never followed. **Pending `W-06`:**
  the 401 is answered as the `W0.18` problem document, which replaces a
  plain-text error, until it is decided whether `/oauth2/` answers are
  exempt.

## The server's keys

From `OAuth2KeyConfig` and `OAuth2PublicJsonWebKeyController`.

- **AC4.146** Each site has an RSA 2048-bit signing key pair, kept as
  OpenEMR keeps it, so that tokens OpenEMR issued before migration still
  verify: the private key in `<site>/documents/certificates/oaprivate.key`
  (PEM, encrypted with AES-256-CBC under a passphrase), the public key in
  `oapublic.key` beside it, and in `keys` the rows `oauth2passphrase` (60
  characters from `A-Z a-z 0-9`) and `oauth2key` (32 random bytes,
  base64), each encrypted for the database (`AC4.56`).
- **AC4.147** `oauth2key` is kept, so that a site has the keys OpenEMR
  expects, and MUST be readable (`AC4.148`), but nothing is encrypted with
  it. **Differs from OpenEMR**, where league/oauth2-server encrypts
  authorization codes and refresh tokens with it: here both are random and
  stored as digests (`AC4.112`, `AC4.121`). So a refresh token OpenEMR issued
  is refused after a migration (`invalid_grant`, "Cannot decrypt the refresh
  token"), and each connected application's user authorizes it again.
  (Corrected 2026-12-24: this said that such a token could still be
  redeemed.)
- **AC4.148** When any of the four is missing, all four are deleted and made
  again, audited (event `oauth2`, success, "Attempt create the first oauth2
  keys: Successful" for a new site, else "Missing oauth2 keys (<which>), so
  attempt remove and recreate all the oauth2 keys: Successful"), which
  invalidates every outstanding token. A key that does not decrypt, or a
  blank one, is a failure, audited ("oauth2 ConfigKeyPairs: oauth2
  encryption key decryption failed" and the like), and the OAuth 2 server
  does not start; a key that exists but does not decrypt is never
  replaced. The
  files are written mode 0640 (private) and 0660 (public), whatever the
  umask, in a directory made 0750. **Differs from OpenEMR**, which checks
  the four on every OAuth 2 request: they are checked on the first request
  that needs them and kept for the life of the process, so a key removed
  while it runs is made again at the next start; a failure is not kept, so
  the next request tries again.
- **AC4.149** `GET jwk` answers `{"keys":[{"kty":"RSA","n":…,"e":…,
  "use":"sig"}]}` for the public key, `n` and `e` base64url without
  padding, with no `kid` or `alg`, as OpenEMR (its tokens carry no `kid`).

## The scope grammar

From `ScopeEntity`, `ScopePermissionObject` and
`ResourceScopeEntityList` (SMART App Launch 2 scopes, with SMART 1's).

- **AC4.150** A scope parses as
  `^([a-zA-Z_]+)(?:[/:]([a-zA-Z0-9*_-]+)(?:\.([^?]+))?)?(?:\?(.*))?$`: a
  context, then optionally a resource and a part after `.`, then
  optionally a query. A scope that does not match is invalid ("Invalid
  scope format: <scope>"). The `:` separator is allowed only for the
  contexts `api` and `site` (`api:oemr`); any other context written with
  it is invalid ("Scope '<scope>' uses the colon delimiter for context
  '<context>'; use the slash form ('<context>/...') instead.").
- **AC4.151** The part after `.` is an operation when it contains `$`
  (`patient/DocumentReference.$docref`, `system/*.$export`), kept whole;
  otherwise it is a permission, with the query appended to it.
- **AC4.152** A permission is `read` (SMART 1: read and search), `write`
  (SMART 1: create, update and delete), or a SMART 2 string of the letters
  `c r u d s`, each at most once and in that order, not empty; anything
  else is invalid ("Invalid permission string: <permission>"). A SMART 2
  string holding `c`, `u` and `d` also counts as SMART 1 `write`, and one
  holding `r` and `s` as `read`.
- **AC4.153** A permission's query is its constraints, read as PHP's
  `parse_str` reads a query, so that a constraint OpenEMR stored means the
  same: `&`-separated, percent- and `+`-decoded, a repeated name keeping
  its last value, `name[]` building a list, and `.`, spaces and a `[`
  that is never closed in a name read as `_`. A second `?` ends the query. Two constraint sets are the same when they have the same
  names and, per name, the same values in any order; a non-string value
  makes them never the same.
- **AC4.154** A resource permission scope has context `patient`, `user` or
  `system`, a resource, and no operation. A scope's lookup key is
  `<context>/<resource>`, or the context alone, or, unparsed, the scope
  itself.
- **AC4.155** One scope contains another when they are identical, or have
  the same context, resource and operation and the first has every
  permission (create, read, update, delete, search, SMART 1 read, SMART 1
  write) the second has; constraints are not compared.
- **AC4.156** A set of scopes with one lookup key grants a scope:
  - not a resource permission scope: when one of them contains it
    (`AC4.155`);
  - a resource permission scope: never when it has constraints and asks to
    create, update or delete, nor when it asks for no permission; else when
    each permission it asks for is held by some resource permission scope
    of the set with the same context and resource that has no constraints,
    or the same constraints (`AC4.153`). Permissions from several scopes
    add up: `patient/Observation.rs` is granted by `patient/Observation.r`
    with `patient/Observation.s`.

## The server's scopes

From `ServerScopeListEntity`, `ScopeRepository`, `ScopeValidatorFactory`,
`ClientGrantTypePolicy::grantAllowsScope` and `PatientWritePolicy`.

- **AC4.157** The scopes the server knows are, without repeats, the union
  of the lists in OpenEMR 8.6.0's `ServerScopeListEntity`, which this
  requirement adopts as written there:
  - OpenID Connect: `openid profile name address given_name family_name
    nickname phone phone_verified email email_verified offline_access
    api:oemr api:fhir api:port`;
  - SMART: `openid fhirUser online_access offline_access launch
    launch/patient api:oemr api:fhir api:port`, and with system scopes on
    (`AC4.182`) `system/Patient.$export system/Group.$export
    system/*.$bulkdata-status system/*.$export`;
  - FHIR, SMART 1: `patient/<R>.read` and `user/<R>.read` for its 32 read
    resources, `user/<R>.write` for its 25 write resources, each also
    `system/` with system scopes on, and `<context>/DocumentReference.$docref`;
  - FHIR, SMART 2: `patient/<R>.rs` and `user/<R>.rs` for its 27 resources,
    `user/<R>.cud` for its 25 write resources, each also `system/` with
    system scopes on; `.rs` with its category constraints for `Condition`
    (3), `Observation` (5) and `DocumentReference` (1); and
    `patient/<R>.cu` for the patient write resources (`AC4.162`);
  - the standard API, SMART 1 (47 scopes) and SMART 2 (28 `user/`
    resources with their letters, `user/insurance.$swap-insurance`,
    `user/insurance.$reopen-charges`, `user/background_service.$run`,
    `patient/patient.s`, `patient/encounter.rs`,
    `patient/appointment.rs`).
  A test MUST compare the list built here with one read from that file.
  **Differs from OpenEMR:** modules cannot add scopes (OpenEMR's
  `RestApiScopeEvent`); this project has no PHP modules.
- **AC4.158** The known scopes, grouped by lookup key (`AC4.154`), decide
  whether a requested scope is known: a scope is known when its group
  grants it (`AC4.156`). So `patient/Observation.r` is known through
  `patient/Observation.rs`, and `patient/Observation.rs?category=…|laboratory`
  through either the unconstrained or the same constrained scope. A scope
  that does not parse, or is not known, is `invalid_scope` where a request
  names it (`AC4.97`).
- **AC4.159** Before tokens are issued, the requested scopes are narrowed,
  silently, to those that: the client's registered scopes, grouped the
  same way, grant; the grant allows (`client_credentials` drops every
  `user/` and `patient/` scope); and, for patient writes, `AC4.162`
  allows. When the request sent a `nonce`, a scope `nonce` is added, so
  that the ID token carries it (`AC4.134`).
- **AC4.160** Registration (`AC4.83`) and the consent page (`AC4.107`)
  use the same groups: a client may register only known scopes, and the
  page offers only scopes the registration grants.
- **AC4.161** Each scope's description on the consent page is OpenEMR's
  text through `xl()` (`TR13`): a fixed text for the SMART scopes, and for
  an operation its text by operation and resource (one OpenEMR has no text
  for, `user/insurance.$reopen-charges`, is shown as the scope itself); for
  a card (`AC4.164`), the resource's phrase, with ". Application is
  requesting access to all patient data for this resource you have access
  to" for `user/` and ". Application is requesting access to all data in
  entire system for this resource" for `system/`, and each action's label.
  The phrases are those of `ScopeRepository` and `ServerScopeListEntity`.
  (Amended 2026-12-24: the sentence `ScopeRepository` builds for a resource
  permission scope is left out, since the page shows those as cards.)
- **AC4.162** Patient write scopes (`patient/<R>.cu`, and any `patient/`
  scope that only creates or updates one of the patient-writable
  resources) follow OpenEMR's patient write policy, specified with FHIR
  (`FH7`). Until then none is known or granted. **Differs from OpenEMR**
  only while its patient write mode is on; it is off by default. (Which
  scopes hold a new client for approval is `AC4.89`.)

## The consent cards

From `ScopePermissionParser` and `ScopeConsentResolver`; they make the
choices of `AC4.107` and the narrowing of `AC4.110` exact.

- **AC4.163** A scope's constraint is supported on the consent page when
  it has no query, or its query is exactly one `category` parameter with a
  non-empty value and no `&` (read as `AC4.153`). Any other constrained
  scope is neither offered nor granted.
- **AC4.164** Cards: each requested resource permission scope, in context
  `patient`, `user` or `system`, written as SMART 1 `read` (actions
  `r s`) or `write` (`c u d`) or SMART 2 letters with an optional
  supported constraint, joins the card `<context>-<resource>`. Operations,
  the SMART scopes of `AC4.157`'s second list, and anything else make no
  card. A card holds the resource's description (`AC4.161`), the union of
  its scopes' actions, and its categories: each requested constraint's
  category; and, when the card also has an unconstrained scope and the
  resource is `Condition` or `Observation`, every category of OpenEMR's
  ONC list for it (`Condition`: encounter diagnosis, problem list item,
  health concern; `Observation`: clinical test, laboratory, social history,
  SDOH, survey, vital signs), all chosen by default. Cards are ordered by
  key; categories are labelled as OpenEMR labels them ("Laboratory", "Vital
  Signs", …), or by their value.
- **AC4.165** The form posts `scope[]` (each other scope the user left
  chosen, and the hidden scopes of `AC4.107`), and per card
  `grant[<card>][actions][]` (letters) and `grant[<card>][categories][]`.
- **AC4.166** The granted scopes, in request order without repeats, from
  each requested scope with a supported constraint (`AC4.163`) that
  parses:
  - posted in `scope[]`: granted as requested;
  - else on a card posted with at least one of its actions: its approved
    actions are those it asks for that were posted, written in `c r u d s`
    order; with all of them it keeps its own text, else it becomes
    `<context>/<resource>.<approved>`;
  - a constrained scope is granted (so narrowed) only when its category is
    one of the card's and was posted;
  - an unconstrained scope is granted (so narrowed) when the card has no
    categories or all were posted; otherwise it becomes one scope per
    posted category, `<context>/<resource>.<approved>?category=<category>`;
  - anything else: not granted.
- **AC4.167** Each scope so granted is then kept only when the requested
  scopes grant it (`AC4.156`), and the client's registration and the grant
  narrow them again (`AC4.159`). A form can therefore never add a scope,
  an action, or a category the request did not cover.

## The SMART paths

From `SMARTLaunchToken`, `SMARTAuthorizationController`,
`PatientContextSearchController`, `shouldSkipAuthorizationFlow` and
`processAuthorizeFlowForLaunch` (SMART App Launch 2).

- **AC4.168** A launch token (the `launch` parameter of an EHR launch) is
  base64 of the JSON object `{"p": patient UUID, "e": encounter UUID, "i":
  intent, "apt": appointment UUID, "fc": fhirContext items, "ctx": app
  context}`, empty members left out, encrypted as a standard CryptoGen
  value (`AC4.56`), so that tokens OpenEMR made still read. Reading one:
  base64 and decryption MUST succeed and the JSON MUST be an object; an
  intent not in `patient.demographics.dialog appointment.edit.dialog
  encounter.forms.dialog main.tab questionnaire.assessment.dialog
  patient.portal` is dropped; `fc` MUST be a list of items, `ctx` a string.
  The token carries no expiry and no client, as OpenEMR's.
- **AC4.169** A fhirContext item has only the keys `reference`,
  `canonical`, `identifier`, `type`, `role`, and at least one of the first
  three: `reference` `^[A-Z][A-Za-z0-9]*/[A-Za-z0-9.-]{1,64}$`, never a
  `Patient` or `Encounter` without a `role`; `canonical` a URL (before any
  `|`); `identifier` a non-empty object or list; `type`
  `^[A-Z][A-Za-z0-9]*$`; `role` an absolute URI. Repeated items are kept
  once. An invalid item makes the token invalid.
- **AC4.170** EHR launch without the screens: when the global
  `oauth_ehr_launch_authorization_flow_skip` is `1`, the client is marked
  to skip them (`oauth_clients.skip_ehr_launch_authorization_flow`, set by
  an administrator), the request has `launch`, and the browser holds a
  signed-in EHR session, `authorize` first answers a page (the front
  end's, `W0.42`) that resubmits
  the same request to `<base>/authorize?autosubmit=1&<the request's
  parameters>`; that request issues the code at once (`AC4.111`) for the
  EHR user, granting the requested scopes the registration grants
  (`AC4.156`), with the launch's patient, and records the trusted user
  (`AC4.112`, persist login 0).
- **AC4.171** Standalone patient selection: after a staff login
  (`AC4.106`) whose request has `launch/patient` and no patient yet,
  `GET smart/patient-select` answers `303` to the front end's page,
  `/oauth/patient`. Without a signed-in request it is 401. The page searches
  by first, middle and last name over the patients, listing for each its
  `uuid`, `fname`, `mname`, `lname`, `email`, `DOB` and `sex`, the first 100
  and a note that there are more. Each name sent matches the patients whose
  name contains it under `openemr_ci` (`SC2.23`, `SearchModifier::CONTAINS`
  under MySQL's collation). **Differs from OpenEMR**, whose page hides the search form
  when no patient matched, so a search that finds no one cannot be changed;
  here the form is always shown. Amended 2026-12-07: the server rendered
  the page itself before (`W0.42`).
- **AC4.172** The user MUST hold ACL `patients`/`demo` (`AC4.1`) to search
  or choose; without it the request ends with `access_denied` ("No access
  to patient data for this user") sent to the request's redirect URI (when
  registered) or the client's first. Another failure shows the page with
  "There was a server error in loading patients.  Contact your system
  administrator for assistance".
- **AC4.173** `POST smart/patient-select-confirm` takes `patient_id` (a
  patient UUID) and `csrf_token` (`AC4.100`'s token; a mismatch is 401),
  checks `AC4.172`, holds the patient for the request, and answers `303` to
  `<base>/scope-authorize-confirm` (`303` for the reason in `AC4.106`).
  **Differs from OpenEMR:** a UUID that names no patient is refused as
  `AC4.172`'s other failure (`303` back to `<base>/smart/patient-select`);
  OpenEMR holds it and issues a token for a patient that does not exist.
- **AC4.186** `GET smart/patient-select/state`, with `search[fname]`,
  `search[mname]` and `search[lname]`, answers the page's JSON,
  `Cache-Control: no-store`: `csrf_token`; `patients` (`AC4.171`); `more`;
  and `message`, the English constant of `AC4.172`'s failure, given once, or
  `null`. Without a signed-in request it is a `404` problem document, and
  without `AC4.172`'s access a `403` one. The message never comes from the
  request, so a link cannot choose what the page says. The page keeps the
  names searched for out of its own address, and neither the answer nor the
  query is kept in the logs (`AU5.22`, `AU5.23`).
- **AC4.174** `GET smart/smart-style` answers the SMART style object
  (`application/json`): OpenEMR's `templates/api/smart/smart-style_light.json.twig`
  values (colours, dimensions, fonts) with `logo_primary` the site's primary
  login logo URL, for every theme (OpenEMR has only that one file): the
  site's `images/logos/core/login/primary/logo.*` (the last by name, as
  `/sites/<site>/…?t=<modified>`), else OpenEMR's stock
  `/public/images/logos/core/login/primary/logo.png`, after
  `site_addr_oath`.
  **Differs from OpenEMR**, which wraps the rendered object in a JSON
  string (Symfony `JsonResponse` given a string), so a client reads a
  string, not the object.

## Reading a registration

From `AuthorizationController::clientRegisteredDetails` and
`addDSIInformation` (RFC 7592 §2.1, read only).

- **AC4.175** `client/<path>` answers only `GET`; any other method is 405
  with `Allow: GET`, `Cache-Control: no-store`, `Pragma: no-cache`, and
  `{"error":"invalid_request","error_description":"Only GET is supported on
  the client configuration endpoint"}`, before any token is checked.
- **AC4.176** The registration access token comes from a form field
  `access_token`, else `Authorization: Bearer <token>`. Each refusal is
  `invalid_request` with status 403: no token ("No Access Code"), no
  `/client/` in the path ("Invalid path"), no client whose
  `registration_uri_path` is `<path>` ("Invalid client"), a token not
  equal, compared in constant time, to the stored `registration_token`
  ("Invalid registration token"), or a disabled client ("Invalid client").
- **AC4.177** The answer is 200 JSON with `Cache-Control: no-store` and
  `Pragma: no-cache`: `client_id`, `client_secret` (decrypted, `AC4.56`;
  a failure is `server_error` 500 "Client secret decryption failed"),
  `contacts` and `redirect_uris` (the stored `|`-separated lists, `[]`
  when empty), `application_type` (the stored `client_role`),
  `client_name`, a new `registration_access_token` (`AC4.90`),
  `registration_client_uri` `<base>/client/<path>`, `dsi_type`
  (`AC4.178`), and `dsi_source_attributes` for a client with one.
- **AC4.178** Each read rotates the token: the new one replaces the stored
  one only where the stored one still equals the token presented, and when
  no row changes (a concurrent read used it first) the read is refused as
  "Invalid registration token". The answer is built before the rotation,
  so a failure leaves the old token valid.
- **AC4.179** A client's decision support intervention (ONC
  §170.315(b)(11)) is its `dsi_type`: 0 `none`, 1 `evidence`, 2
  `predictive`. For `evidence` or `predictive`, its source attributes are
  the `list_options` rows of `dsi_evidence_source_attributes` or
  `dsi_predictive_source_attributes` in `seq` order, each with the
  client's `dsi_source_attributes.source_value` (or empty), comparing `list_id`
  and `option_id` under `openemr_ci` (`SC2.23`), given as
  `{"name": option_id, "value": source_value}`. Editing them is
  administration (`UI8`).

## Error bodies

From league/oauth2-server 8's `OAuthServerException::generateHttpResponse`.

- **AC4.180** A refusal under `/oauth2/` is an RFC 6749 §5.2 error object,
  `application/json`, with `error` (the code named in each requirement),
  `error_description` (its message), `hint` when the requirement names
  one, and `message` repeating `error_description` (league 8 still sends
  it) (league's "Check the `<parameter>` parameter" for a missing
  parameter). When the refusal comes after the redirect URI was validated
  and the requirement says it is sent there (`AC4.95`, `AC4.109`,
  `AC4.172`), it is instead 302 to that URI with `error`,
  `error_description`, `hint` when present, `message`, and `state`
  when the request had one, as query parameters encoded as PHP's
  `http_build_query` does (a space is `+`). **Differs from OpenEMR**,
  whose redirect leaves out `state`, which RFC 6749 §4.1.2.1 requires. `invalid_client` (401) carries
  `WWW-Authenticate` when the request had an `Authorization` header:
  `Bearer realm="OAuth"` when it starts with `Bearer`, else
  `Basic realm="OAuth"`.
  The members and `hint` texts of the refusals the golden harness
  records (`openemr-server/tests/golden/oauth`) match OpenEMR 8.6.0; the
  rest are league/oauth2-server 8's, to confirm as cases are added. These are not `W0.18`
  problem documents: OAuth 2 and OpenID Connect clients read RFC 6749
  errors, so `W0.18` cannot hold here; recorded with `W-06` for the
  maintainer's decision.

## Not yet specified

The SMART part of `AC4` outside `/oauth2/` (the launch from the EHR's own
screens, which makes launch tokens), with the user interface (`UI8`).

## Evidence

The tests are in `openemr-server`: the live tests of `tests/oauth.rs` and
`tests/u2f.rs`, 26 golden cases recorded from OpenEMR
(`tests/golden/oauth/`), and the unit tests of `registration`, `authorize`,
`assertion` and `client_keys`; in `openemr-core`, `scope` and `consent`; and
in the browser, `openemr-web/e2e/oauth.spec.ts`. Which requirement each covers
is in the rows of [`index.md`](index.md), "Evidence", or in the test, which
names it. Not every requirement is named by one:
[`../parity-matrix.md`](../parity-matrix.md) counts them.
