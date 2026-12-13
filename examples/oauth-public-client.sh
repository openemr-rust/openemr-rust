#!/bin/sh
# An application's sign-in through OpenEMR Rust's OAuth 2 server, as a SMART
# app does it (spec/access/oauth2.md): read the discovery document, register
# a public client (AC4.81–AC4.91), and send the user to sign in with PKCE
# (AC4.78); then, given the code the server sends back, exchange it for
# tokens (AC4.114–AC4.116), read FHIR with the access token, and refresh it
# (AC4.127).
#
#   examples/oauth-public-client.sh                # step 1: prints a URL to open
#   OPENEMR_CLIENT_ID=… OPENEMR_CODE_VERIFIER=… \
#     examples/oauth-public-client.sh '<code>'      # step 2
#
# Step 1 registers a new client each time it runs (a row in oauth_clients).
# Step 2 prints counts and lifetimes, never a token or patient data (W0.30).
# The site's `rest_fhir_api` global must be 1 (README). Needs curl, jq and
# openssl.
set -eu

url="${OPENEMR_URL:-http://localhost:1241}"
base="$url/oauth2/default"
# Nothing listens here: after consent the browser is sent to it with the
# code in its address, to copy from there.
redirect="${OPENEMR_REDIRECT_URI:-http://localhost:8765/callback}"
# launch/patient: a staff user picks the patient the token is for (FH7.26).
scope='openid offline_access launch/patient patient/Patient.rs'

# An endpoint from the discovery document: a path while the global
# `site_addr_oath` is empty (AC4.181), so it is made absolute here.
absolute() {
  case "$1" in
    /*) printf '%s%s' "$url" "$1" ;;
    *) printf '%s' "$1" ;;
  esac
}

discovery=$(curl -fsS "$base/.well-known/openid-configuration")
token_url=$(absolute "$(printf '%s' "$discovery" | jq -r .token_endpoint)")

if [ $# -eq 0 ]; then
  echo "Grants: $(printf '%s' "$discovery" | jq -r '.grant_types_supported | join(", ")')"
  keys=$(curl -fsS "$(absolute "$(printf '%s' "$discovery" | jq -r .jwks_uri)")")
  echo "Signing keys: $(printf '%s' "$keys" | jq '.keys | length')"

  # A public client (no application_type "private"): no secret, PKCE instead.
  registered=$(jq -n --arg r "$redirect" --arg s "$scope" \
    '{client_name: "openemr-rust example", redirect_uris: [$r], scope: $s}' |
    curl -fsS -H 'content-type: application/json' --data-binary @- \
      "$(absolute "$(printf '%s' "$discovery" | jq -r .registration_endpoint)")")
  client_id=$(printf '%s' "$registered" | jq -r .client_id)
  echo "Registered client $client_id, grants $(printf '%s' "$registered" | jq -r '.grant_types | join(", ")')"

  # The registration can be read back once with its access token, which each
  # read replaces (AC4.176–AC4.178).
  again=$(curl -fsS -H "authorization: Bearer $(printf '%s' "$registered" | jq -r .registration_access_token)" \
    "$(absolute "$(printf '%s' "$registered" | jq -r .registration_client_uri)")")
  echo "Read back: $(printf '%s' "$again" | jq -r '.client_name')"

  # PKCE: a random verifier, and its SHA-256 as the challenge, base64url.
  verifier=$(openssl rand -base64 48 | tr '+/' '-_' | tr -d '=\n')
  challenge=$(printf '%s' "$verifier" | openssl dgst -sha256 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')
  state=$(openssl rand -hex 16)
  query=$(jq -rn --arg c "$client_id" --arg r "$redirect" --arg s "$scope" \
    --arg ch "$challenge" --arg st "$state" \
    '{response_type: "code", client_id: $c, redirect_uri: $r, scope: $s, state: $st,
      code_challenge: $ch, code_challenge_method: "S256"}
     | to_entries | map("\(.key)=\(.value | @uri)") | join("&")')
  cat <<EOF

Open this in a browser, sign in, choose a patient, and allow the application:

  $(absolute "$(printf '%s' "$discovery" | jq -r .authorization_endpoint)")?$query

The browser is then sent to $redirect?code=…&state=$state
(the page fails to load; the address is what matters). Check the state, then:

  OPENEMR_CLIENT_ID=$client_id OPENEMR_CODE_VERIFIER=$verifier \\
    $0 '<code>'

A code lives 60 seconds (AC4.77). If the server answers invalid_client, an
administrator must enable the client first (AC4.89).
EOF
  exit 0
fi

: "${OPENEMR_CLIENT_ID:?set OPENEMR_CLIENT_ID, as step 1 printed}"
: "${OPENEMR_CODE_VERIFIER:?set OPENEMR_CODE_VERIFIER, as step 1 printed}"

# The token endpoint takes a form body; a public client sends its id and no secret.
tokens=$(curl -fsS "$token_url" \
  --data-urlencode grant_type=authorization_code \
  --data-urlencode "client_id=$OPENEMR_CLIENT_ID" \
  --data-urlencode "code=$1" \
  --data-urlencode "redirect_uri=$redirect" \
  --data-urlencode "code_verifier=$OPENEMR_CODE_VERIFIER")
echo "Access token for $(printf '%s' "$tokens" | jq -r .expires_in) seconds, scope: $(printf '%s' "$tokens" | jq -r .scope)"

access=$(printf '%s' "$tokens" | jq -r .access_token)
bundle=$(curl -fsS -H "authorization: Bearer $access" -H 'accept: application/fhir+json' \
  "$url/apis/default/fhir/Patient")
echo "Patients (FHIR, first page): $(printf '%s' "$bundle" | jq '.entry // [] | length')"

# offline_access brings a refresh token; using it replaces it (AC4.127, AC4.128).
refreshed=$(curl -fsS "$token_url" \
  --data-urlencode grant_type=refresh_token \
  --data-urlencode "client_id=$OPENEMR_CLIENT_ID" \
  --data-urlencode "refresh_token=$(printf '%s' "$tokens" | jq -r .refresh_token)")
echo "Refreshed: a new access token for $(printf '%s' "$refreshed" | jq -r .expires_in) seconds"
