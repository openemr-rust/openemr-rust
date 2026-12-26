#!/bin/sh
# Print the uuid of the row of the table named by $1 whose id is $2 (the
# first row, lowest id, when there is no $2) in the golden OpenEMR, as text.
# The recorder substitutes it for {uuid:<table>} or {uuid:<table>:<id>} in a
# case's path (openemr-server/tests/oauth.rs, `golden_path`).
set -eu
case "$1" in
  facility|users|patient_data) ;;
  *) echo "unsupported table: $1" >&2; exit 2 ;;
esac
id=${2:-}
case "$id" in
  ''|*[!0-9]*) where="" ;;
  *) where="WHERE id = $id" ;;
esac
compose="${CONTAINER_COMPOSE:-podman compose} -p openemr-golden -f $(dirname "$0")/compose.yaml"
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr -N -e \
  "SELECT LOWER(CONCAT_WS('-', SUBSTR(HEX(uuid),1,8), SUBSTR(HEX(uuid),9,4), SUBSTR(HEX(uuid),13,4), SUBSTR(HEX(uuid),17,4), SUBSTR(HEX(uuid),21))) FROM $1 $where ORDER BY id LIMIT 1"
