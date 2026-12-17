# Configuration reference

[Install a new system](installation.md) · [Change a deployed system](maintenance.md)

Each service owns its runtime variables. Each checkout has its own CLI
links and local settings. The repository contains the example values,
the public field selection, and a public CA certificate. Keep the actual
values in the places below. No separate installation handbook is required.

## Local files and commands

| Input | Read by | Meaning |
| --- | --- | --- |
| `TELEMETRY_HOSTNAME` | `generate-telemetry-config` | Receiver DNS hostname covered by the TLS certificate, without scheme or port |
| `TELEMETRY_PORT` | Same | Public TCP proxy port assigned to your receiver, from 1 to 65535 |
| `TELEMETRY_CA_FILE` | Same | Path to public PEM CA certificates, relative to the repository root or absolute |
| `NEON_PROJECT_ID` | `test-neon` and operator commands | Your Neon project ID. The test target is resolved separately from the connection URL. |
| `NEON_TEST_DATABASE_URL` | `test-neon` | Secret direct URL of `neondb_owner` on the isolated `test` branch in database `neondb` |
| `OWNER_DATABASE_URL` | Role and login setup only | Temporary owner connection selected in the operator shell |
| `TELEMETRY_INGEST_PASSWORD`, `TELEMETRY_MIGRATOR_PASSWORD`, `TELEMETRY_WEB_PASSWORD` | `setup_roles` | New passwords for selected roles only |
| `TELEMETRY_AUTH_PASSWORD` | `setup-passkeys` | New password for the isolated login role only |

- **`.env`** starts from [config/example.env](../config/example.env). The
  generator uses the three receiver settings only. An exported value
  overrides the file. The generated `config/telemetry_config.local.json`
  stays local. Review it before signing. Keep short-lived Tesla tokens on
  your computer and out of the generated file.
- **`.env.test`** starts from [config/example.env.test](../config/example.env.test).
  Only the Neon test task loads it. Use a direct URL with TLS, such as
  `postgresql://neondb_owner:<password>@<test-host>/neondb?sslmode=verify-full`.
  Do not set `TEST_DATABASE_URL` globally. The local and CI test launchers
  supply their own connection and CA.
- **Operator shell.** Select the production branch and service names as
  described in [installation](installation.md#3-select-the-deployment-and-set-local-values).
  Supply passwords through a private shell with tracing off. Use random
  32 to 128 character alphanumeric passwords. `openssl rand -hex 32`
  generates a suitable value. An unset setup password preserves the
  existing role login. Never put the owner URL in Railway.
- **Railway CLI.** The recovery task uses the web service selected by
  [`railway link`](https://docs.railway.com/cli/link). No project ID,
  key name, or SSH path is compiled into Telemetry. Check deployment
  contexts in each checkout. Keep private keys in your SSH configuration
  or key manager. See [authentication](authentication.md).
- **`secrets/`** can hold local certificate and key files. Git ignores
  that directory and local dotenv files. The [Docker allowlist](../.dockerignore)
  excludes them and the local vehicle configuration from both builds.

## Ingest service

The [ingest deployment table](../STACK.md#railway-settings-of-the-service-telemetry)
defines Dockerfile, watch paths, port, timeouts, restart policy, and
deployment variables. These service variables carry secrets.

| Variable | Required contents |
| --- | --- |
| `TLS_CERT` | Full PEM certificate chain for the receiver hostname |
| `TLS_KEY` | Matching private key in PEM format |
| `DATABASE_URL` | Direct PostgreSQL URL for `telemetry_ingest` |
| `MIGRATION_DATABASE_URL` | Direct PostgreSQL URL for `telemetry_migrator`, used by the pre-deploy command |

The [entrypoint](../ingest/entrypoint.sh) writes the two PEM files with
mode 0600, removes their variables and the migrator URL from the runtime
environment, then drops privileges. Only the receiver handles vehicle TLS.

The [ingest Dockerfile](../ingest/Dockerfile) supplies the gate port
(4443), child port (4444), ZMQ port (5284), metrics port (9090), and
child program and config paths. Keep these image defaults. Only the
gate is exposed through the TCP proxy. The healthcheck uses `PORT`.
`INGEST_FLUSH_INTERVAL_SECONDS` defaults to 900 seconds and accepts
1 to 900. More frequent writes can increase database usage.
Keep all `INGEST_TEST_*` settings out of production.

## Web service

Apply the [web deployment table](../STACK.md#railway-settings-of-the-service-telemetry-web).
Replace the sample name with the domain you control.

| Variable | Scope | Value |
| --- | --- | --- |
| `WEB_PUBLIC_ORIGIN` | Required | HTTPS origin in lowercase, without a path, trailing slash, or explicit default port |
| `DATABASE_URL` | Required, secret | Direct URL for the read-only `telemetry_web` role |
| `WEB_AUTH_DATABASE_URL` | Required, secret | Direct URL for `telemetry_auth` in the same database |
| `WEB_AGENT_TOKEN_SHA256` | Optional, secret | Lowercase 64-character digest for [agent access](authentication.md#agent-token). Leave unset to disable. |
| `SPOT_PRICE_API_KEY` | Optional, secret | [Spot Price](#spot-price) account API key, without the Bearer prefix |
| `HOME_USABLE_KWH` | Optional | Usable battery energy, 1 to 200 kWh, default 75 |
| `HOME_CHARGING_KW` | Optional | Constant grid power, 1 to 22 kW, default 11 |
| `HOME_LOSS_PERCENT` | Optional | Charging loss, 0 to 50 percent, default 0 |

Use decimal points. The charging assumptions affect future estimates
only. Railway supplies `RAILWAY_GIT_COMMIT_SHA` for `/health`, and the
image sets `WEB_STATIC_DIR`. A missing login store or a malformed
configuration stops startup. A fresh login store has no registered key.

## Spot Price

1. Open [Spot Price](https://spot.calmdonut.com/) and choose **Login or
   Signup**. Configure your contract history and the Europe/Helsinki
   time zone.
2. Get the API key from the dashboard. Store it as `SPOT_PRICE_API_KEY`
   on the **web service only** and deploy that service.
3. Check **Lataus** for published prices and **Energia** for covered
   historical home charging intervals. Missing tariff history can leave
   parts of a charge unpriced.

The server uses the fixed [Spot Price API](https://spot.calmdonut.com/api/docs).
It sends dates and timing parameters with your API key. It sends no
VIN or coordinates. Removing the variable and redeploying turns off
price requests. It leaves the stored telemetry intact.

## Database roles

Use direct connections with `sslmode=verify-full`. Session-level settings
and migration locks require direct access. Do not select a pooler endpoint.

| Role | Required access |
| --- | --- |
| `telemetry_migrator` | Owns `raw` and applies [raw migrations](../migrations/) |
| `telemetry_ingest` | Reads and inserts telemetry without changing stored history |
| `telemetry_web` | Reads selected columns and calls the restricted drive-position function |
| `telemetry_auth` | Updates the owner record and manages session digests in `telemetry_auth` only |

[Raw grants](../db/roles.sql) apply only to existing tables. Refresh them
after a migration adds data the web service reads. The web role cannot
directly select the VIN or latitude and longitude columns. It can obtain
positions for a verified completed drive through [ADR 0022](adr/0022-drive-positions.md).
The [login grant script](../db/auth-roles.sql) and [login migrations](../db/auth-migrations/)
have a separate scope. Only the operator applies them. Routine application
startup never creates roles or tables.
