#!/usr/bin/env bash
# Regenerates `.sqlx`, the cache sqlx's query macros check every query against (see src/db.rs), from a SQLite database
# built by the migrations. With --check, regenerates it into a temporary folder and fails if it differs from `.sqlx`.
#
# Run it after adding or changing a query or a migration:
#   scripts/sqlx-prepare.sh          # rewrite .sqlx
#   scripts/sqlx-prepare.sh --check  # what CI runs
set -euo pipefail

check=false
case "${1:-}" in
  "") ;;
  --check) check=true ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# 1. A SQLite database with every migration applied. The binary is built without the query check, which needs the
#    cache this script makes.
PULSE_DATABASE_URL="sqlite://$tmp/schema.db?mode=rwc" PULSE_LOG=warn \
  cargo run --quiet --locked --no-default-features -- migrate

# 2. Check every query against that database. sqlx writes one file per query to SQLX_OFFLINE_DIR. The crate is cleaned
#    first so every macro expands again.
out="$tmp/sqlx"
mkdir -p "$out"
cargo clean --quiet -p pulse-api
DATABASE_URL="sqlite://$tmp/schema.db" SQLX_OFFLINE=false SQLX_OFFLINE_DIR="$out" \
  cargo check --quiet --locked --all-targets

if $check; then
  if ! diff -r .sqlx "$out" >/dev/null 2>&1; then
    diff -r .sqlx "$out" || true
    echo "apps/backend/.sqlx is out of date: run apps/backend/scripts/sqlx-prepare.sh and commit the result." >&2
    exit 1
  fi
  echo ".sqlx is up to date."
else
  rm -rf .sqlx
  cp -r "$out" .sqlx
  echo "Wrote .sqlx ($(find .sqlx -name 'query-*.json' | wc -l) queries)."
fi
