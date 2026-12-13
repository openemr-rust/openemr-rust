#!/bin/sh
# Writes through OpenEMR Rust's standard API (AP6) with the browser app's
# session (AP6.124–AP6.129): every change carries the session's form token
# as `x-csrf-token`. It makes a synthetic patient, records and then deletes
# a medical problem, opens an encounter, and records vitals in it.
#
#   OPENEMR_USER=admin OPENEMR_PASSWORD='…' examples/standard-api-write.sh
#
# It changes the database: run it against a test site, never one with real
# patients (W0.13). The patient it makes is named "Example" "Synthetic" and
# is left in place, since the API has no route to delete a patient. The
# password is read from the environment only. The site's `rest_api` global
# must be 1 (README). Needs curl and jq. Prints identifiers and status codes,
# not patient data (W0.30).
set -eu

url="${OPENEMR_URL:-http://localhost:1241}"
api="$url/apis/default/api"
: "${OPENEMR_USER:?set OPENEMR_USER}"
: "${OPENEMR_PASSWORD:?set OPENEMR_PASSWORD}"

jar=$(mktemp)
token=''
signout() {
  if [ -n "$token" ]; then
    curl -sS -b "$jar" -o /dev/null -X POST -H 'content-type: application/json' \
      -H "x-csrf-token: $token" --data '{}' "$url/auth/logout" || true
  fi
  rm -f "$jar"
}
trap signout EXIT

signed=$(jq -n --arg u "$OPENEMR_USER" --arg p "$OPENEMR_PASSWORD" '{username: $u, password: $p}' |
  curl -fsS -c "$jar" -H 'content-type: application/json' --data-binary @- "$url/auth/login")
token=$(printf '%s' "$signed" | jq -r '.csrf_token // empty')
if [ -z "$token" ]; then
  echo "This user is asked for a second factor; this example does not answer one." >&2
  exit 1
fi

# A change: JSON in, the form token in a header. Prints the answer.
send() {
  curl -fsS -b "$jar" -X "$1" -H 'content-type: application/json' \
    -H "x-csrf-token: $token" --data-binary "$3" "$api$2"
}

# A patient (AP6.48 for the fields it needs).
patient=$(send POST /patient '{"fname": "Synthetic", "lname": "Example", "DOB": "1990-04-01", "sex": "Female"}')
puuid=$(printf '%s' "$patient" | jq -r .data.uuid)
pid=$(printf '%s' "$patient" | jq -r .data.pid)
echo "Patient $puuid (pid $pid)"

# A medical problem, then its deletion.
problem=$(send POST "/patient/$puuid/medical_problem" '{"title": "Synthetic asthma", "begdate": "2020-02-03"}')
muuid=$(printf '%s' "$problem" | jq -r .data.uuid)
echo "Medical problem $muuid"
curl -fsS -b "$jar" -o /dev/null -w "Deleted it (%{http_code})\n" -X DELETE \
  -H "x-csrf-token: $token" "$api/patient/$puuid/medical_problem/$muuid"

# An encounter, in the first visit category (AP6.131), then vitals in it.
category=$(curl -fsS -b "$jar" "$api/visit_category" | jq -r '.[0].pc_catid')
encounter=$(send POST "/patient/$puuid/encounter" \
  "$(jq -n --arg c "$category" '{pc_catid: $c, class_code: "AMB", reason: "Synthetic visit"}')")
eid=$(printf '%s' "$encounter" | jq -r .data.encounter)
echo "Encounter $eid"
vital=$(send POST "/patient/$pid/encounter/$eid/vital" '{"bps": "120", "bpd": "80", "weight": "150", "height": "65", "pulse": "70"}')
# These two answers are bare, not under "data", as OpenEMR's are (AP6.59,
# AP6.60).
echo "Vitals $(printf '%s' "$vital" | jq -r .vid)"
echo "Vitals in the encounter: $(curl -fsS -b "$jar" "$api/patient/$pid/encounter/$eid/vital" | jq length)"
