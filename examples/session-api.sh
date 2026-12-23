#!/bin/sh
# Calls OpenEMR Rust's APIs as its browser app does (AP6.124–AP6.129): sign
# in for a session cookie and form token, read through the standard API and
# FHIR, then sign out. A change would send the token as `x-csrf-token`.
#
#   OPENEMR_USER=admin OPENEMR_PASSWORD='…' examples/session-api.sh
#
# The password is read from the environment only, never the command line.
# The site's `rest_api` and `rest_fhir_api` globals must be 1 (README).
# Needs curl and jq. Prints counts, not patient data (W0.30).
set -eu

url="${OPENEMR_URL:-http://localhost:1241}"
: "${OPENEMR_USER:?set OPENEMR_USER}"
: "${OPENEMR_PASSWORD:?set OPENEMR_PASSWORD}"

jar=$(mktemp)
token=''
# Sign out however the script ends: a change, so it carries the form token.
signout() {
  if [ -n "$token" ]; then
    curl -sS -b "$jar" -o /dev/null -w 'Signed out (%{http_code})\n' -X POST \
      -H 'content-type: application/json' -H "x-csrf-token: $token" --data '{}' "$url/auth/logout" || true
  fi
  rm -f "$jar"
}
trap signout EXIT

# Sign in (AC4): the answer names the user and carries the session's form token.
signed=$(jq -n --arg u "$OPENEMR_USER" --arg p "$OPENEMR_PASSWORD" '{username: $u, password: $p}' |
  curl -fsS -c "$jar" -H 'content-type: application/json' --data-binary @- "$url/auth/login")
token=$(printf '%s' "$signed" | jq -r '.csrf_token // empty')
if [ -z "$token" ]; then
  echo "This user is asked for a second factor; this example does not answer one." >&2
  exit 1
fi
echo "Signed in as $(printf '%s' "$signed" | jq -r .username)"

# The standard API (AP6): the version needs no ACL, the patient list needs patients/demo.
version=$(curl -fsS -b "$jar" "$url/apis/default/api/version")
echo "Version $(printf '%s' "$version" | jq -r '"\(.v_major).\(.v_minor).\(.v_patch)\(.v_tag)"')"
patients=$(curl -fsS -b "$jar" "$url/apis/default/api/patient")
echo "Patients (standard API): $(printf '%s' "$patients" | jq '.data | length')"

# FHIR (FH7) takes the same session for its reads.
bundle=$(curl -fsS -b "$jar" -H 'accept: application/fhir+json' "$url/apis/default/fhir/Patient")
echo "Patients (FHIR, first page): $(printf '%s' "$bundle" | jq '.entry // [] | length')"

