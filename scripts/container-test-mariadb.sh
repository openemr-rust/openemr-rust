#!/bin/sh
# CP14.12, CP14.15. Exercise the PHP oracle's MariaDB without publishing a port.
set -eu
secret="openemr-mariadb-test-$$"
container=""
cleanup() {
  if [ -n "$container" ]; then
    podman rm --force --volumes "$container" >/dev/null
  fi
  podman secret rm "$secret" >/dev/null
}

# Include a quote and a backslash to exercise the initialization SQL.
password=$(openssl rand -hex 24)
printf "%s" "test'\\$password" | podman secret create "$secret" - >/dev/null
trap cleanup EXIT
container=$(podman run -d --pull=never --network=none \
  --secret "$secret,target=root_password" \
  -e MYSQL_ROOT_PASSWORD_FILE=/run/secrets/root_password \
  localhost/openemr-mariadb:45 --character-set-server=utf8mb4)

tries=0
until podman exec "$container" mariadb-admin --protocol=tcp -h 127.0.0.1 ping --silent >/dev/null 2>&1; do
  tries=$((tries + 1))
  if [ "$tries" -ge 90 ] || [ "$(podman inspect --format '{{.State.Running}}' "$container")" != true ]; then
    echo "MariaDB failed to start on a fresh volume" >&2
    exit 1
  fi
  sleep 1
done

# The golden scripts connect without specifying a socket. Also check TCP.
podman exec "$container" sh -ec '
  test "$(id -u):$(id -g)" = 27:27
  MYSQL_PWD=$(cat "$MYSQL_ROOT_PASSWORD_FILE")
  export MYSQL_PWD
  test "$(mariadb -uroot -Nse "SELECT 1")" = 1
  test "$(mariadb -uroot --protocol=tcp -h 127.0.0.1 -Nse "SELECT 1")" = 1
'
echo "MariaDB initialized as mysql and accepted socket and TCP queries"
