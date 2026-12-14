#!/bin/sh
# Runs every example in examples/ against a real server, so that one that no
# longer works fails CI (the `examples` job). Starts target/debug/openemr-server
# (build it first) on the database in OPENEMR_TEST_DATABASE_URL, migrating it,
# turns the APIs on, and makes an administrator of its own for the run.
#
#   cargo build -p openemr-server
#   OPENEMR_TEST_DATABASE_URL=postgres://… scripts/try-examples.sh
#
# It changes the database: run it against a test database only (W0.13). The
# `rest_api` and `rest_fhir_api` globals are left at 1, and the synthetic
# patient, encounter and vitals of examples/standard-api-write.sh and the
# client of examples/oauth-public-client.sh stay; the user is removed. Needs
# psql, curl, jq and openssl.
set -eu

db="${OPENEMR_TEST_DATABASE_URL:?set OPENEMR_TEST_DATABASE_URL}"
port="${OPENEMR_EXAMPLES_PORT:-18802}"
here=$(cd "$(dirname "$0")/.." && pwd)
site=$(mktemp -d)
log="$site/server.log"
user=examples_admin
# PHP password_hash('Start-pass-7!', PASSWORD_BCRYPT), as openemr-web/e2e uses.
hash='$2y$12$WVUAo1h8wgqAPNYrWpsV7.m0WWu7Fd6IvqFI9ccf0duZwi78EV9jS'

sql() { psql "$db" -v ON_ERROR_STOP=1 -q -c "$1"; }

remove_user="
DELETE FROM users_secure WHERE id = 9702;
DELETE FROM users WHERE id = 9702;
DELETE FROM groups WHERE \"user\" = '$user';
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9702;
DELETE FROM gacl_aro WHERE id = 9702;"

server=''
finish() {
  status=$?
  if [ -n "$server" ]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  sql "$remove_user" || true
  if [ "$status" -ne 0 ] && [ -f "$log" ]; then
    echo "--- the server's last lines" >&2
    tail -n 40 "$log" >&2
  fi
  rm -rf "$site"
}
trap finish EXIT

RUST_LOG="${RUST_LOG:-info}" DB_URL="$db" DB_AUTO_MIGRATE=true PORT="$port" OPENEMR_SITE_DIR="$site" \
  "$here/target/debug/openemr-server" >"$log" 2>&1 &
server=$!
tries=0
until curl -fs -o /dev/null "http://localhost:$port/_health/ready"; do
  tries=$((tries + 1))
  if ! kill -0 "$server" 2>/dev/null || [ "$tries" -gt 120 ]; then
    echo "The server did not become ready." >&2
    exit 1
  fi
  sleep 1
done

# The globals the examples need (README), and an administrator (group 11).
sql "
DELETE FROM globals WHERE gl_name IN ('rest_api', 'rest_fhir_api');
INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1'), ('rest_fhir_api', 0, '1');
$remove_user
INSERT INTO users (id, username, active, authorized) VALUES (9702, '$user', 1, 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', '$user');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9702, 'users', '$user', 'Examples');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9702);
INSERT INTO users_secure (id, username, password, last_update_password)
  VALUES (9702, '$user', '$hash', LOCALTIMESTAMP(0));"

export OPENEMR_URL="http://localhost:$port" OPENEMR_USER="$user" OPENEMR_PASSWORD='Start-pass-7!'
for example in session-api standard-api-write fhir-patient oauth-public-client; do
  echo "=== examples/$example.sh"
  sh "$here/examples/$example.sh"
done
echo "=== every example ran"
