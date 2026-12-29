#!/bin/sh
# Minimal non-root MariaDB entrypoint supporting secret files (CP14.12, CP14.15).
set -eu

datadir=/var/lib/mysql
socket=/run/mariadb/mariadb.sock

read_secret() {
  name=$1
  file_name="${name}_FILE"
  direct=$(printenv "$name" 2>/dev/null || true)
  file_path=$(printenv "$file_name" 2>/dev/null || true)
  if [ -n "$direct" ] && [ -n "$file_path" ]; then
    echo "mariadb-entrypoint: $name and $file_name are both set; set only one" >&2
    exit 2
  fi
  if [ -n "$file_path" ]; then
    if [ ! -r "$file_path" ]; then
      echo "mariadb-entrypoint: $file_name is not readable" >&2
      exit 2
    fi
    tr -d '\r\n' < "$file_path"
    return 0
  fi
  printf '%s' "$direct"
}

if [ ! -d "$datadir/mysql" ]; then
  root_pw=$(read_secret MYSQL_ROOT_PASSWORD)
  if [ -z "$root_pw" ]; then
    echo "mariadb-entrypoint: set MYSQL_ROOT_PASSWORD or MYSQL_ROOT_PASSWORD_FILE" >&2
    exit 2
  fi
  # UID 27 authenticates as mysql on the bootstrap socket. MariaDB's
  # root@localhost socket account belongs to the system root user.
  mariadb-install-db --user=mysql --auth-root-socket-user=mysql \
    --datadir="$datadir" --skip-test-db >/dev/null
  mariadbd --user=mysql --datadir="$datadir" --socket="$socket" --skip-networking &
  pid=$!
  tries=0
  until mariadb-admin --socket="$socket" -umysql ping >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -gt 60 ]; then
      echo "mariadb-entrypoint: temporary server failed to start" >&2
      exit 1
    fi
    sleep 1
  done
  root_pw=$(printf '%s' "$root_pw" | sed "s/'/''/g")
  if ! mariadb --socket="$socket" -umysql 2>/dev/null <<SQL
SET SESSION sql_mode = 'NO_BACKSLASH_ESCAPES';
ALTER USER 'root'@'localhost' IDENTIFIED BY '${root_pw}';
CREATE USER IF NOT EXISTS 'root'@'%' IDENTIFIED BY '${root_pw}';
GRANT ALL PRIVILEGES ON *.* TO 'root'@'%' WITH GRANT OPTION;
FLUSH PRIVILEGES;
SQL
  then
    echo "mariadb-entrypoint: failed to initialize database accounts" >&2
    exit 1
  fi
  mariadb-admin --socket="$socket" -umysql shutdown
  wait "$pid"
fi

mariadbd_bin=$(command -v mariadbd || echo /usr/libexec/mariadbd)
# Use the distribution's default socket for the golden fixture clients.
exec "$mariadbd_bin" --user=mysql --datadir="$datadir" --bind-address=0.0.0.0 "$@"
