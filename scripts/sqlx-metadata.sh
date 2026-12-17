#!/bin/sh
# Checks or writes the SQLx query metadata against a migrated, isolated
# database (STACK.md §3 and §5): on the test server of
# `scripts/test-postgres.sh` (local or CI). Each crate that depends on SQLx
# keeps its own metadata in `crates/<crate>/.sqlx/`. The script runs
# `cargo sqlx prepare [--check]` once in the directory of each such crate,
# without `--workspace`, so that each image build reads only the metadata
# of its own crate.
#
#   scripts/sqlx-metadata.sh check     # used by `mise run verify`
#   scripts/sqlx-metadata.sh prepare   # writes the metadata after a query change
#
# The script needs Cargo, the SQLx CLI, and jq (the pins of mise.toml).
# TEST_DATABASE_URL must point to the test database; `mise run sqlx-check`
# starts a local test server and sets it (README.md, "Verification"). The script:
#
# 1. accepts only the local test server selected by the launcher;
# 2. refuses a `.sqlx/` directory at the workspace root: the macros read
#    it when a crate has no metadata of its own, and the ingest image does
#    not hold it;
# 3. creates a database with a unique name on the same server, migrates
#    it with `migrations/`, and runs `cargo sqlx prepare` against it in
#    each crate that depends on SQLx;
# 4. drops the database at the end, also after a failure.
#
# The URL keeps every query parameter except `sslmode` and
# `channel_binding`, and gets `sslmode=verify-full`. Every `sqlx` call
# uses `--no-dotenv`, so no `.env` file of a parent directory is read.
# The script never prints the URL.
set -eu

mode=${1:-}
case $mode in
  check) check_flag=--check ;;
  prepare) check_flag= ;;
  *) echo "usage: scripts/sqlx-metadata.sh check|prepare" >&2; exit 2 ;;
esac

if [ -z "${TEST_DATABASE_URL:-}" ]; then
  echo "sqlx-metadata: TEST_DATABASE_URL is not set. Run mise run sqlx-check, which starts a local test server (README.md, Verification)." >&2
  exit 1
fi
# The launcher makes a fresh password and CA. Check the entire URL before
# constructing the temporary database name or installing a cleanup trap.
target=${TEST_POSTGRES_LOCAL_TARGET:-}
case "$TEST_DATABASE_URL" in
  *'
'*) echo "sqlx-metadata: expected a single database URL." >&2; exit 1 ;;
esac
if [ "${TEST_DATABASE_URL#*@}" != "$target" ] ||
   ! printf '%s\n' "$TEST_DATABASE_URL" | LC_ALL=C grep -Eq '^postgresql://neondb_owner:[0-9a-f]{48}@localhost:(5432|1[0-8][0-9]{3})/neondb[?]sslrootcert=/[a-zA-Z0-9_./ -]+/ca[.]crt$'; then
  echo "sqlx-metadata: expected the isolated local test database." >&2
  exit 1
fi

if [ -e .sqlx ]; then
  echo "sqlx-metadata: .sqlx/ exists at the workspace root. Each crate keeps its metadata in crates/<crate>/.sqlx/. Remove the root directory." >&2
  exit 1
fi
# The crates with a SQLx dependency of any kind (normal, dev, or build),
# from the resolved manifests of `cargo metadata`, so that each form of a
# dependency entry counts (an inherited, renamed, or inline-table entry).
# The paths are relative to the workspace root. A failed `cargo metadata`
# stops the script (set -e on the assignment).
metadata=$(cargo metadata --format-version 1 --no-deps --locked)
crates=$(printf '%s\n' "$metadata" | jq -r '
  .workspace_root as $root
  | .packages[]
  | select(any(.dependencies[]; .name == "sqlx"))
  | .manifest_path
  | ltrimstr($root + "/")
  | rtrimstr("/Cargo.toml")')
if [ -z "$crates" ]; then
  echo "sqlx-metadata: no workspace crate depends on sqlx (cargo metadata)" >&2
  exit 1
fi

base=${TEST_DATABASE_URL%%\?*}
case $TEST_DATABASE_URL in
  *\?*) query=${TEST_DATABASE_URL#*\?} ;;
  *) query= ;;
esac
server=${base%/*}
params=$(printf '%s' "$query" | tr '&' '\n' | grep -v -E '^(sslmode|channel_binding)=' | paste -s -d '&' - || true)
name="sqlx_meta_$(date +%s)_$$"
DATABASE_URL="$server/$name?sslmode=verify-full${params:+&$params}"
export DATABASE_URL

cleanup() {
  if ! sqlx database drop --no-dotenv -y --force >/dev/null 2>&1; then
    echo "sqlx-metadata: could not drop database $name; it goes away with the test server" >&2
  fi
}
trap cleanup EXIT
trap 'exit 1' INT TERM

sqlx database setup --no-dotenv --source migrations >/dev/null
# Only this disposable compile-time database puts both sets of tables
# on the same search path. Production has two schemas and two roles.
sqlx migrate run --no-dotenv --ignore-missing --source db/auth-migrations >/dev/null
# `cargo sqlx prepare` sets SQLX_OFFLINE=false
# for its own `cargo check`. Without `--workspace`, it checks only the
# crate of the current directory and uses `<crate>/.sqlx/`.
for crate in $crates; do
  echo "sqlx-metadata: $mode $crate"
  # shellcheck disable=SC2086
  (cd "$crate" && cargo sqlx prepare --no-dotenv $check_flag -- --all-targets --locked)
done
