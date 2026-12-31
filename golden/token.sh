#!/bin/sh
# Print an access token for the golden OpenEMR's administrator, by the
# password grant: register a client, enable it and grant it the password
# grant as an administrator would, then ask for the token. The password
# grant is on only while the token is asked for, so the recorded discovery
# document (oauth suite) stays as configure.sh leaves it. The recorder
# (openemr-server/tests/oauth.rs, `golden_record`) runs this for the cases
# marked `"auth": "staff"`.
set -eu
base=${OPENEMR_GOLDEN_URL:-http://127.0.0.1:58086}
compose="${CONTAINER_COMPOSE:-podman compose} -p openemr-golden -f $(dirname "$0")/compose.yaml"
case ${OPENEMR_GOLDEN_GROUP-} in
  issue-types)
    scope='openid api:oemr api:fhir user/medical_problem.read user/medical_problem.write user/allergy.read user/allergy.write user/Condition.crus'
    ;;
  service-requests)
    scope='openid api:fhir user/ServiceRequest.rs'
    ;;
  reference-types)
    scope='openid api:fhir user/Patient.rs user/Encounter.rs user/Condition.rs user/AllergyIntolerance.rs user/Task.rs'
    ;;
  "")
    scope='openid api:oemr user/list.read user/facility.read user/facility.write user/practitioner.read user/practitioner.write user/user.read user/patient.read user/patient.write user/encounter.read user/encounter.write user/soap_note.read user/soap_note.write user/vital.read user/vital.write user/medical_problem.read user/medical_problem.write user/allergy.read user/allergy.write user/medication.read user/medication.write user/surgery.read user/surgery.write user/dental_issue.read user/dental_issue.write user/appointment.read user/appointment.write user/immunization.read user/drug.read user/prescription.read user/prescription.write user/procedure.read user/insurance_company.read user/insurance_company.write user/insurance_type.read user/document.read user/document.write user/employer.read user/insurance.read user/insurance.write user/insurance.$swap-insurance user/insurance.$reopen-charges user/message.write user/transaction.read user/transaction.write user/background_service.read user/background_service.$run user/Group.cruds user/Observation.crus user/Patient.crus user/Encounter.crus user/Condition.crus user/AllergyIntolerance.crs user/Immunization.crus user/MedicationRequest.crus user/Practitioner.crus user/Organization.crus user/Location.crus user/Procedure.crus user/DiagnosticReport.crus user/Goal.crus user/CarePlan.crus user/CareTeam.crus user/RelatedPerson.crus user/Device.crus user/Specimen.rs user/ServiceRequest.crus user/DocumentReference.crus user/Binary.read user/Coverage.crus user/Appointment.crus user/Provenance.crus user/Medication.crus user/MedicationDispense.crus user/PractitionerRole.crus user/Person.crus user/Group.rs user/Task.crus user/Media.rs user/Questionnaire.rs user/QuestionnaireResponse.rs user/ValueSet.rs'
    ;;
  *) echo "unknown OPENEMR_GOLDEN_GROUP" >&2; exit 2 ;;
esac
reg=$(curl -sf -H 'Content-Type: application/json' \
  -d "{\"client_name\":\"golden\",\"application_type\":\"private\",\"redirect_uris\":[\"https://app.example/cb\"],\"scope\":\"$scope\"}" \
  "$base/oauth2/default/registration")
id=$(printf '%s' "$reg" | jq -r .client_id)
secret=$(printf '%s' "$reg" | jq -r .client_secret)
db() { $compose exec -T mariadb mariadb -uroot -pgolden-root openemr -e "$1"; }
db "UPDATE globals SET gl_value = '1' WHERE gl_name = 'oauth_password_grant'"
trap 'db "UPDATE globals SET gl_value = '"'"'0'"'"' WHERE gl_name = '"'"'oauth_password_grant'"'"'"' EXIT
db "UPDATE oauth_clients SET is_enabled = 1, grant_types = 'authorization_code|password' WHERE client_id = '$id'"
curl -sf --data-urlencode grant_type=password --data-urlencode "client_id=$id" \
  --data-urlencode "client_secret=$secret" --data-urlencode "scope=$scope" \
  --data-urlencode username=admin --data-urlencode password=golden-admin \
  --data-urlencode user_role=users "$base/oauth2/default/token" | jq -er '.access_token | strings | select(length > 0)'
