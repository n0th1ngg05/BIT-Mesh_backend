#!/usr/bin/env bash
# Run a command with a local PostgreSQL available for the central-server tests.
#   tools/with-postgres.sh python -m pytest tests
# Starts a throwaway server (data in $BITMESH_PG_DATA, default ~/bitmesh-pg, port $BITMESH_PG_PORT, default 5433),
# creates the database `bitmesh_test` if needed, exports BITMESH_TEST_DB_URL, runs the command and stops the server.
# Needs `initdb`, `pg_ctl`, `psql` on PATH (PostgreSQL 15 or newer; 19 was used).
set -euo pipefail
PGDATA="${BITMESH_PG_DATA:-$HOME/bitmesh-pg}"
PORT="${BITMESH_PG_PORT:-5433}"
SOCK="${BITMESH_PG_SOCK:-/tmp/bitmesh-pgsock}"
mkdir -p "$SOCK"
if [ ! -d "$PGDATA" ]; then
  initdb -D "$PGDATA" -U bitmesh --auth=trust -E UTF8 >/dev/null
fi
started=0
if ! pg_ctl -D "$PGDATA" status >/dev/null 2>&1; then
  pg_ctl -D "$PGDATA" -o "-p $PORT -k $SOCK -c listen_addresses=127.0.0.1" -l "$PGDATA/server.log" -w start >/dev/null
  started=1
fi
cleanup() { if [ "$started" = 1 ]; then pg_ctl -D "$PGDATA" -m fast stop >/dev/null || true; fi; }
trap cleanup EXIT
if ! psql -h 127.0.0.1 -p "$PORT" -U bitmesh -d postgres -tAc "select 1 from pg_database where datname='bitmesh_test'" | grep -q 1; then
  psql -h 127.0.0.1 -p "$PORT" -U bitmesh -d postgres -qc "create database bitmesh_test"
fi
export BITMESH_TEST_DB_URL="postgresql+psycopg://bitmesh@127.0.0.1:$PORT/bitmesh_test"
"$@"
