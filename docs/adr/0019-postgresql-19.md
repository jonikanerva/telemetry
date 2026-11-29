# ADR 0019: PostgreSQL 19 in the Neon project `telemetry-19`

- Status: Accepted, 29 November 2026. Decided by: owner. The lead
  implements the move.
- Update, 29 November 2026: the owner approved the deletion of the
  project `telemetry` (`empty-pine-56940275`, PostgreSQL 18) after every
  row of it was found in the new project. The lead deleted it and renamed
  the project `telemetry-19` (`weathered-feather-52305657`) to
  `telemetry`. Decision 5 is complete. The test guards keep the endpoint
  ID of the deleted project; their comment changes with the next ingest
  change, because a change under `crates/ingest` releases ingest. A Railway rollback to a deployment before
  the switch now names a deleted database; roll forward instead.
- Scope: the major version of the production database and of the test
  databases, the Neon project that holds the production data, and the
  lead's Neon authority. Supersedes grant 3 of ADR 0004 for the new
  project. Supersedes the version `postgres:18.7-trixie` in ADR 0005
  (decision 5) and ADR 0017.

## Context

- PostgreSQL 19 was released on 19 November 2026. Neon supports it from
  the same day (<https://neon.com/docs/postgresql/postgres-version-support>,
  read 29 November 2026).
- Neon has no in-place major upgrade. Each project is locked to the major
  version that it was created with. An upgrade is a new project and a data
  move (<https://neon.com/docs/postgresql/postgres-upgrade>).
- The PostgreSQL 19 limits on Neon (no Data API, no Realtime, no `anon`
  extension) do not apply: the product uses only `plpgsql` and plain SQL.
- The Free plan gives each project its own 1 GB of storage, 100 CU-hours
  each month, and 10 branches, and allows 100 projects
  (<https://neon.com/docs/introduction/plans>). A second project adds no
  cost.
- The production database held about 8 MB when the move started. The
  vehicle was asleep, so the move could lose at most the operational
  records of a restart.
- The owner's other projects moved to PostgreSQL 19 in the same way.

## Decision

1. The production data moves to a new Neon project `telemetry-19`
   (`weathered-feather-52305657`), PostgreSQL 19, region
   `aws-eu-central-1`, database `neondb`, branches `production` and
   `test`. Each compute is fixed at 0.25 CU.
2. The move uses the existing release path: `db/roles.sql` and
   `ingest migrate` build the schema on the new branch, and a data-only
   copy of the schema `raw` (without `_sqlx_migrations`) fills it as the
   table owner `telemetry_migrator`. Each table must have the same row
   count and content checksum in both projects before the switch.
3. The switch sets new role passwords and new Railway variables of both
   services. A rollback in the Railway deployment view restores the old
   variables and so the old project.
4. The test server of `scripts/test-postgres.sh` and of CI uses
   `postgres:19.0-trixie`, the major version of production.
5. The project `telemetry` (PostgreSQL 18) stays unchanged as the
   recovery copy. Its deletion is an irreversible data step and needs the
   owner's approval.
6. Grant 3 of ADR 0004 applies to the project `telemetry-19`: the lead may
   create Neon branches of it as isolated test databases, and application
   roles with limited privileges.

## Key alternatives

- Stay on PostgreSQL 18 until 19.1: rejected by the owner. PostgreSQL 18
  is supported until 2030, but the move is cheapest while the database is
  small and the vehicle is asleep.
- Logical replication: rejected. It needs `enable_logical_replication` on
  the old project and a publication, and the small database copies in
  seconds.

## Consequences

- Test and production run the same major version again.
- The new project has new endpoint IDs. The test guards refuse both
  production endpoints while the old project exists.
- Rows that the old deployment writes after the copy and before its stop
  need a delta copy. The switch records the counts of both projects.

## Cost of reversal

Medium. A move back to PostgreSQL 18 is a new data move. Before the old
project is deleted, a Railway rollback returns to it, but rows written to
the new project after the switch need a copy back.

## Reassessment

When the owner approves the deletion of the project `telemetry`, or when
a PostgreSQL 19 limit on Neon affects a planned feature.
