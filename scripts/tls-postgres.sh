#!/bin/sh
# A PostgreSQL 19 that speaks TLS, for the live TLS test (OS1.4,
# openemr-server/tests/tls.rs). It makes a throwaway CA, a second CA the
# server does not use, and a server certificate for the name "localhost"
# only, then starts the server on 127.0.0.1:${PORT}. It takes no key exchange
# but the hybrid post-quantum one, so a client without it cannot connect
# (OS1.7).
#
#   scripts/tls-postgres.sh [dir] [port]
#   export OPENEMR_TEST_TLS_DIR=dir OPENEMR_TEST_TLS_PORT=port
#
# The curve is named and the signature is SHA-256, both said explicitly:
# macOS's LibreSSL otherwise writes the curve's parameters and signs with
# SHA-1, and rustls refuses either.
#
# The keys and the password are for a disposable local container only.
set -eu

dir=${1:-target/tls-postgres}
port=${2:-55420}
name=openemr-rust-pg19-tls
engine=${CONTAINER_ENGINE:-$(command -v podman >/dev/null 2>&1 && echo podman || echo docker)}

mkdir -p "$dir"
cd "$dir"
dir=$(pwd)

ca() {
  openssl req -x509 -sha256 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve -nodes -days 30 \
    -subj "/CN=$2" -keyout "$1.key" -out "$1.crt" 2>/dev/null
}
ca ca "openemr-rust test CA"
ca other-ca "openemr-rust unrelated CA"

openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve -nodes \
  -subj "/CN=localhost" -keyout server.key -out server.csr 2>/dev/null
printf 'subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n' > server.ext
openssl x509 -req -sha256 -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
  -days 30 -extfile server.ext -out server.crt 2>/dev/null
chmod 0644 server.crt server.key

"$engine" rm -f "$name" >/dev/null 2>&1 || true
# PostgreSQL wants its key owned by its own user and private, so the
# entrypoint copies it in before starting the server.
"$engine" run -d --name "$name" -p "127.0.0.1:$port:5432" \
  -e POSTGRES_USER=openemr -e POSTGRES_PASSWORD=openemr -e POSTGRES_DB=openemr \
  -v "$dir:/certs:ro" --entrypoint sh docker.io/library/postgres:19 -c '
    install -d -o postgres -m 0700 /var/lib/postgresql/tls &&
    install -o postgres -m 0600 /certs/server.key /var/lib/postgresql/tls/server.key &&
    install -o postgres -m 0644 /certs/server.crt /var/lib/postgresql/tls/server.crt &&
    exec docker-entrypoint.sh postgres -c ssl=on \
      -c ssl_groups=X25519MLKEM768 \
      -c ssl_cert_file=/var/lib/postgresql/tls/server.crt \
      -c ssl_key_file=/var/lib/postgresql/tls/server.key' >/dev/null

for _ in $(seq 1 60); do
  if "$engine" exec "$name" pg_isready -U openemr -h 127.0.0.1 >/dev/null 2>&1; then
    echo "OPENEMR_TEST_TLS_DIR=$dir OPENEMR_TEST_TLS_PORT=$port"
    exit 0
  fi
  sleep 1
done
echo "the TLS server did not start" >&2
"$engine" logs "$name" >&2
exit 1
