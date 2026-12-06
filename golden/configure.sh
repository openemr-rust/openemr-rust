#!/bin/sh
# Turn on the APIs in the golden OpenEMR, with the settings the Rust side
# of each case uses (openemr-server/tests/oauth.rs, `golden_cases`).
set -eu
compose="docker compose -p openemr-golden -f $(dirname "$0")/compose.yaml"
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr <<'SQL'
UPDATE globals SET gl_value = '1' WHERE gl_name IN ('rest_api', 'rest_fhir_api');
UPDATE globals SET gl_value = 'https://emr.example' WHERE gl_name = 'site_addr_oath';
SQL
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr < "$(dirname "$0")/fixtures.sql"
echo "configured"
