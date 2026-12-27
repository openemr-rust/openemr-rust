#!/bin/sh
# CP14.14, OS1.4, OS1.5, OS1.10. Test the actual deployment on empty volumes.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
tmp=$(mktemp -d "$PWD/target/compose.XXXXXXXX")
export OPENEMR_SECRETS_DIR="$tmp"
OPENEMR_HOST_PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
export OPENEMR_HOST_PORT
unset OPENEMR_AUTO_MIGRATE
project="openemr-test-$$"
compose() { podman compose -p "$project" -f containers/compose.yaml "$@"; }
cleanup() {
  compose down --volumes
  rm -rf "$tmp"
}
trap cleanup EXIT
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 \
  -subj '/CN=Compose test CA' -keyout "$tmp/ca.key" -out "$tmp/pg_ca"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -subj '/CN=postgres' -keyout "$tmp/pg_key" -out "$tmp/server.csr"
printf 'subjectAltName=DNS:postgres\nextendedKeyUsage=serverAuth\n' >"$tmp/server.ext"
openssl x509 -req -in "$tmp/server.csr" -CA "$tmp/pg_ca" -CAkey "$tmp/ca.key" \
  -CAcreateserial -days 2 -extfile "$tmp/server.ext" -out "$tmp/pg_cert"
openssl rand -hex 32 >"$tmp/pg_password"
printf 'postgres://openemr:%s@postgres:5432/openemr?sslmode=verify-full&sslrootcert=/run/secrets/pg_ca' \
  "$(cat "$tmp/pg_password")" >"$tmp/db_url"
for key in session_signing_key session_database_key; do
  openssl rand -base64 64 | tr -d '\n' >"$tmp/$key"
done
# The temporary directory is private. The mounted files must be readable
# by the unprivileged container UIDs.
chmod 0644 "$tmp"/pg_* "$tmp"/session_* "$tmp/db_url"
ready() {
  tries=0
  until curl -fsS "http://127.0.0.1:$OPENEMR_HOST_PORT/_health/ready" >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -ge 60 ]; then compose logs; return 1; fi
    sleep 1
  done
  tls=$(compose exec -T postgres sh -ec '
    export PGPASSWORD=$(cat /run/secrets/pg_password)
    psql -XAt -U openemr -d openemr -c "SELECT bool_and(ssl) FROM pg_stat_ssl JOIN pg_stat_activity USING (pid) WHERE datname=current_database() AND client_addr IS NOT NULL AND pid <> pg_backend_pid()"
  ')
  [ "$tls" = t ] || { echo "Expected a TLS session from the application" >&2; return 1; }
}
compose up -d --no-build --pull never || { compose logs; exit 1; }
ready
compose restart openemr
ready
echo "Compose verified on fresh volumes and after restart"
