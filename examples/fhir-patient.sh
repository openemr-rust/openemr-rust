#!/bin/sh
# Reads one patient's record through OpenEMR Rust's FHIR R4 API (FH7), as
# a client with the browser app's session does (AP6.124–AP6.129): the
# capability statement and SMART configuration, which need no sign-in, then
# a patient search and that patient's clinical resources. Prints counts and
# status codes, never patient data (W0.30).
#
#   OPENEMR_USER=admin OPENEMR_PASSWORD='…' examples/fhir-patient.sh [family name]
#
# The password is read from the environment only, never the command line.
# The site's `rest_fhir_api` global must be 1 (README). Needs curl and jq.
set -eu

url="${OPENEMR_URL:-http://localhost:1241}"
fhir="$url/apis/default/fhir"
: "${OPENEMR_USER:?set OPENEMR_USER}"
: "${OPENEMR_PASSWORD:?set OPENEMR_PASSWORD}"

# No sign-in needed (FH7.7).
metadata=$(curl -fsS -H 'accept: application/fhir+json' "$fhir/metadata")
echo "FHIR $(printf '%s' "$metadata" | jq -r .fhirVersion), $(printf '%s' "$metadata" | jq '.rest[0].resource | length') resource types"
smart=$(curl -fsS "$fhir/.well-known/smart-configuration")
echo "SMART capabilities: $(printf '%s' "$smart" | jq '.capabilities | length')"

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

# Patients changed since 2000, the youngest first, five to a page (FH7.312,
# FH7.318, FH7.20).
sorted=$(curl -fsS -b "$jar" -H 'accept: application/fhir+json' \
  "$fhir/Patient?_lastUpdated=ge2000&_sort=-birthdate&_count=5")
echo "Patients by birth date (first page): $(printf '%s' "$sorted" | jq '.entry // [] | length')"

# A search, by family name when one is given (FH7.28 for the search rules).
search="$fhir/Patient"
if [ $# -gt 0 ]; then
  search="$search?family=$(jq -rn --arg f "$1" '$f | @uri')"
fi
bundle=$(curl -fsS -b "$jar" -H 'accept: application/fhir+json' "$search")
echo "Patients found (first page): $(printf '%s' "$bundle" | jq '.entry // [] | length')"
patient=$(printf '%s' "$bundle" | jq -r '.entry[0].resource.id // empty')
if [ -z "$patient" ]; then
  if [ "${OPENEMR_REQUIRE_EXAMPLES:-}" = 1 ]; then
    echo "Expected the synthetic example patient" >&2
    exit 1
  fi
  exit 0
fi

# The first patient's record, resource by resource. A route not built yet
# answers 501 (FH7.11); one the user may not read, 401 or 403.
for query in Condition AllergyIntolerance MedicationRequest Immunization Encounter \
  'Observation?category=vital-signs' 'Observation?category=laboratory'; do
  case "$query" in
    *\?*) address="$fhir/$query&patient=$patient" ;;
    *) address="$fhir/$query?patient=$patient" ;;
  esac
  body=$(mktemp)
  status=$(curl -sS -b "$jar" -H 'accept: application/fhir+json' -o "$body" -w '%{http_code}' "$address")
  if [ "$status" = 200 ]; then
    count=$(jq -er 'select(.resourceType == "Bundle") | .entry // [] | length' "$body")
    echo "$query: $count"
  else
    echo "$query: status $status"
    if [ "${OPENEMR_REQUIRE_EXAMPLES:-}" = 1 ]; then rm -f "$body"; exit 1; fi
  fi
  rm -f "$body"
done

# The encounters again, each followed by its provenance when the session may
# read provenance (FH7.307, FH7.308).
included=$(curl -fsS -b "$jar" -H 'accept: application/fhir+json' \
  "$fhir/Encounter?patient=$patient&_revinclude=Provenance:target")
echo "Encounters with provenance: $(printf '%s' "$included" | jq '[.entry // [] | .[] | select(.resource.resourceType == "Provenance")] | length') provenances"
