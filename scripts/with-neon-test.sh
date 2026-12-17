#!/bin/sh
# The test connection is private. Resolve its allowed host separately
# from Neon's branch metadata before any integration test can connect.
set -eu
: "${NEON_PROJECT_ID:?set NEON_PROJECT_ID for the test project}"
: "${NEON_TEST_DATABASE_URL:?set NEON_TEST_DATABASE_URL for its test branch}"
branch=$(neon branches get test --project-id "$NEON_PROJECT_ID" -o json |
  jq -er --arg project "$NEON_PROJECT_ID" '
    select(.project_id == $project and .name == "test" and .default == false
      and .primary == false and .protected == false) | .id | select(startswith("br-"))') ||
  { echo "A separate non-default Neon branch named test is required." >&2; exit 1; }
TEST_NEON_HOST=$(neon postgres computes list --project-id "$NEON_PROJECT_ID" --branch "$branch" -o json |
  jq -er --arg branch "$branch" '
    [.[] | select(.branch_id == $branch and .type == "read_write")] |
    select(length == 1) | .[0].host | select(startswith("ep-") and endswith(".neon.tech"))') ||
  { echo "Cannot identify a unique Neon test compute." >&2; exit 1; }
unset TEST_POSTGRES_LOCAL_TARGET TEST_POSTGRES_SERVER PGHOST PGHOSTADDR PGPORT PGDATABASE PGUSER \
  PGPASSWORD PGPASSFILE PGSERVICE PGSERVICEFILE PGOPTIONS PGSSLMODE PGSSLROOTCERT PGSSLCERT PGSSLKEY
export TEST_NEON_HOST
export TEST_DATABASE_URL="$NEON_TEST_DATABASE_URL"
exec "$@"
