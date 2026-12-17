# Maintenance and recovery

Use these instructions after the [first installation](installation.md).
Keep the same web hostname, database, and login schema through normal
updates. You do not need a new passkey or vehicle configuration each time.

## Update the application

1. Review the changes you want to deploy, including schema changes and
   any changes to [configuration](configuration.md). Bring them into the
   branch connected to your Railway services when you are ready.
2. Check the target with `railway status`. The selected default service
   may be the web service. Pass the intended service explicitly for
   ingest commands. Use the [ingest runbook](operations/ingest-release.md)
   and [web runbook](operations/web-release.md) for the applicable paths.
3. Deploy ingest first when the release adds raw tables, columns,
   functions, or grants needed by web. The ingest pre-deploy step runs
   pending raw migrations. Refresh grants when the web reads change.
   Apply any login migration separately before deploying web.
4. Verify the deployed revision, health, and unauthenticated denials.
   A web restart cancels pending QR approvals and unconsumed operator
   codes. Stored passkeys and valid browser sessions survive.
5. The vehicle continues to stream the last configuration it accepted.
   A change to the [field file](../config/telemetry_fields.json) has no
   effect on the car until the operator [signs and sends it](operations/vehicle-configuration.md).

## Refresh database grants

Run from the repository root in a private terminal, with tracing off.
Set `NEON_PROJECT_ID` and `NEON_BRANCH` to the intended project and branch
first. Check the project and branch yourself before making changes.
The following block leaves all login passwords unchanged.

```sh
(
  set -eu
  unset TELEMETRY_INGEST_PASSWORD TELEMETRY_MIGRATOR_PASSWORD
  unset TELEMETRY_WEB_PASSWORD TELEMETRY_AUTH_PASSWORD
  OWNER_DATABASE_URL="$(neon connection-string "${NEON_BRANCH:?}" \
    --project-id "${NEON_PROJECT_ID:?}" --role-name neondb_owner \
    --database-name neondb --ssl verify-full)"
  : "${OWNER_DATABASE_URL:?missing owner connection}"
  export OWNER_DATABASE_URL
  nice -n 19 cargo run --locked -p ingest --example setup_roles
)
```

Expect `roles_applied`. The script resets the web grants to the explicit
column list and function grants in [db/roles.sql](../db/roles.sql).
Verify [drive-position access](adr/0022-drive-positions.md) after applying
the grants. A column added later remains unreadable until it is approved
and granted. Direct access to coordinates and the VIN stays disabled.

## Apply a login migration

Only run this when a release changes the login schema or its grants.
The web service does not run migration commands. In the same kind of
private shell, select the same project and branch before running this block.

```sh
(
  set -eu
  unset TELEMETRY_AUTH_PASSWORD
  OWNER_DATABASE_URL="$(neon connection-string "${NEON_BRANCH:?}" \
    --project-id "${NEON_PROJECT_ID:?}" --role-name neondb_owner \
    --database-name neondb --ssl verify-full)"
  : "${OWNER_DATABASE_URL:?missing owner connection}"
  export OWNER_DATABASE_URL
  nice -n 19 mise run setup-passkeys
)
```

Check that the login role has no access to `raw` and that vehicle roles
have no access to `telemetry_auth`. This procedure grants no new passkey.
See [login store checks](operations/web-release.md#owner-login).

## Back up and restore

- **PostgreSQL.** Keep protected backups covering both `raw` and
  `telemetry_auth`, including their separate migration histories. Check
  your provider's actual retention and recovery options. Telemetry does
  not schedule backups. Treat a database backup like the car's full
  location history. Limit access and encrypt exported copies.
- **Configuration.** Keep the local settings, original Tesla application
  key, and other private key material in storage you control. Keep the
  previous generated vehicle configuration before changing it. Keep
  production connection strings and TLS credentials in the corresponding
  service's secret settings. A Git clone alone cannot restore these.
- **Restoring.** Restore privately before directing traffic to the new
  database. Check schema ownership, migration state, read permissions,
  and data coverage. Reapply the limited grants as needed. Set each
  service's own connection URLs before accepting traffic. A backup can
  restore revoked sessions and keys. Restrict access until the operator
  has completed [recovery](authentication.md#recovery-and-hostname-changes)
  with a fresh key. Check that the old installation can no longer serve
  data. A code rollback cannot recover lost records.

## Troubleshooting

| Symptom | First check |
| --- | --- |
| The web service fails before opening its port | Check required settings, the separate login role and schema, and direct database connectivity. Never paste connection strings into logs. |
| A page returns 500 after a migration | Verify the new column or function grants. A failed read is different from an empty history. |
| The SSH command cannot find the server | Check the selected web service with `railway ssh config --dry-run` and ensure a healthy web instance is running. |
| A recovery code no longer works | Check the 15-minute window and whether a deployment or another code invalidated it. |
| The car shows an expired QR | Create a fresh QR in the original tab and compare the two numbers again. |
| No records arrive while the car is awake | Check the receiver hostname, external port, CA, synchronization, and Tesla's telemetry errors. See [vehicle checks](operations/vehicle-configuration.md#verify-the-stream). |
| Prices are missing | Check the [Spot Price settings](configuration.md#spot-price), tariff coverage, and time zone. |
| Database usage grows unexpectedly | Check storage, reader activity, token polling, and [the measurement queries](../scripts/usage-measurement.sql). |

## Rollback and credential rotation

Check the target version's schema compatibility and saved variables
before a [Railway rollback](https://docs.railway.com/deployments/deployment-actions).
A rollback can restore old configuration. Never select a release that
restores retired password access. Follow the service-specific recovery
instructions for [ingest](operations/ingest-release.md#4-recovery) and
[web](operations/web-release.md#5-recovery).

When rotating a database password, set only the corresponding setup
variable in a private shell. Run its setup command and replace just
that role's connection in the affected service. Use the stdin pattern
in [installation](installation.md#4-set-up-a-fresh-database-and-service-credentials).
A password change can interrupt connections until deployment. Never
repeat the entire new-installation block for a single rotation. For a
reader token, follow [agent rotation](authentication.md#agent-token).
