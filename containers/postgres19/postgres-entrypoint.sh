#!/bin/sh
# Minimal non-root PostgreSQL 19 entrypoint supporting secret files and TLS
# (spec/containerization-with-podman/index.md, CP14.12, CP14.15, OS1.7).
set -eu

data=${PGDATA:-/var/lib/pgsql/data/pgdata}
user=${POSTGRES_USER:-postgres}
db=${POSTGRES_DB:-$user}

read_secret() {
  name=$1
  file_name="${name}_FILE"
  direct=$(printenv "$name" 2>/dev/null || true)
  file_path=$(printenv "$file_name" 2>/dev/null || true)
  if [ -n "$direct" ] && [ -n "$file_path" ]; then
    echo "postgres-entrypoint: $name and $file_name are both set; set only one" >&2
    exit 2
  fi
  if [ -n "$file_path" ]; then
    if [ ! -r "$file_path" ]; then
      echo "postgres-entrypoint: $file_name is not readable" >&2
      exit 2
    fi
    tr -d '\r\n' < "$file_path"
    return 0
  fi
  printf '%s' "$direct"
}

if [ ! -s "$data/PG_VERSION" ]; then
  password=$(read_secret POSTGRES_PASSWORD)
  if [ -z "$password" ]; then
    echo "postgres-entrypoint: set POSTGRES_PASSWORD or POSTGRES_PASSWORD_FILE" >&2
    exit 2
  fi
  mkdir -p "$data"
  chmod 0700 "$data"
  pwfile=$(mktemp /tmp/pgpw.XXXXXX)
  pgpass=$(mktemp /tmp/pgpass.XXXXXX)
  trap 'rm -f "$pwfile" "$pgpass"' EXIT
  chmod 0600 "$pwfile" "$pgpass"
  printf '%s\n' "$password" > "$pwfile"
  printf '*:*:*:%s:%s\n' "$user" "$password" > "$pgpass"
  initdb -D "$data" --username="$user" --pwfile="$pwfile" \
    --encoding=UTF8 --locale=C --auth-local=scram-sha-256 --auth-host=scram-sha-256 >/dev/null
  rm -f "$pwfile"
  {
    printf '\nlisten_addresses = '\''*'\''\n'
    printf 'unix_socket_directories = '\''/run/postgresql'\''\n'
  } >> "$data/postgresql.conf"
  printf 'host all all all scram-sha-256\n' >> "$data/pg_hba.conf"

  if [ "$db" != "postgres" ]; then
    pg_ctl -D "$data" -o "-c listen_addresses='' -c unix_socket_directories=/run/postgresql" -w start >/dev/null
    PGPASSFILE="$pgpass" psql -v ON_ERROR_STOP=1 -h /run/postgresql -U "$user" -d postgres -c "CREATE DATABASE \"$db\"" >/dev/null
    pg_ctl -D "$data" -m fast -w stop >/dev/null
  fi
  rm -f "$pgpass"
  trap - EXIT
fi

if [ -n "${POSTGRES_TLS_CERT:-}" ] && [ -n "${POSTGRES_TLS_KEY:-}" ]; then
  mkdir -p /tmp/pg-tls
  chmod 0700 /tmp/pg-tls
  cp "$POSTGRES_TLS_KEY" /tmp/pg-tls/server.key
  cp "$POSTGRES_TLS_CERT" /tmp/pg-tls/server.crt
  chmod 0600 /tmp/pg-tls/server.key
  chmod 0644 /tmp/pg-tls/server.crt
  set -- -c ssl=on \
    -c ssl_cert_file=/tmp/pg-tls/server.crt \
    -c ssl_key_file=/tmp/pg-tls/server.key \
    "$@"
  if [ -n "${POSTGRES_SSL_GROUPS:-}" ]; then
    set -- -c "ssl_groups=${POSTGRES_SSL_GROUPS}" "$@"
  fi
fi

exec /usr/bin/postgres -D "$data" "$@"
