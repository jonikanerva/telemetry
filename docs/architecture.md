# Architecture

Each installation has one owner and one vehicle. Two independent
services use the same PostgreSQL database with separate roles. The car
can keep streaming when the web application is offline.

```text
Tesla ── mutual TLS over raw TCP ──▶ Ingest ──▶ raw tables
                                                 │
                                           limited reads
                                                 │
Browser ◀────── HTTPS ──────▶ Web server ◀────────┘
                                ├──▶ login schema
                                └──▶ Spot Price (optional)
```

[Installation](installation.md) covers provisioning.
[Configuration](configuration.md) identifies every operator input.
The [decision index](adr/README.md) records the reasons for the design.

## Data collection

The owner signs a [receiver configuration](operations/vehicle-configuration.md)
with the Tesla application key. The car sends selected signals to the
receiver hostname and external TCP port. Railway passes the encrypted
stream to the ingest container. The receiver proves its identity with the
configured server certificate and the car presents its client certificate.
Neither the signing key nor the Tesla OAuth token is a runtime input.

### The Rust ingest process

The image of ADR 0001 runs the Rust process `ingest`. It starts
`fleet-telemetry` as its child and owns the public port. On Railway an init
that Railway adds is PID 1, and `ingest` is PID 2; under Docker (the CI job
`image-check`) `ingest` is PID 1 (ADR 0001, "Process tree on Railway"):

```text
vehicle ──TCP──▶ gate (ingest, port 4443) ──▶ fleet-telemetry (127.0.0.1:4444)
                                                  │ ZMQ PUB 127.0.0.1:5284
                                                  ▼
                      reader ──▶ queue (64 MiB) ──▶ writer ──▶ PostgreSQL (Neon)
                                                  ▲
                      shortfall check ◀── /metrics 127.0.0.1:9090
```

- The **gate** copies the bytes of each vehicle connection to
  `fleet-telemetry`. It is open only when the child runs, the ZMQ
  subscription has settled, the database check has passed (or degraded
  mode applies), and the queue is below its high mark. A closed gate makes
  the vehicle keep its data in its own buffer.
- The **reader** decodes each ZMQ message and puts it into the **queue**
  with its original bytes. A full queue drops the newest message and
  records the gap.
- The **writer** checks the migrations, then writes the queue every 15
  minutes, at 5,000 signal rows, or when the queue reaches 75 %. It retries
  a failed write with a growing delay and never gives up while the process
  runs.
- The **shortfall check** compares the `dispatch_total` counter of
  `fleet-telemetry` with the received messages every 15 s and records a
  gap of the ZMQ path. When the child dispatches records and the reader
  receives none, the reader replaces its ZMQ socket (ADR 0001, "SUB
  socket").
- On SIGTERM the process closes the gate, drains the ZMQ socket, stops the
  child, and writes the queue and the `stopped` event within 26 s.
- `/health` on `PORT` answers 200 only when the gate is open and the
  database check has passed.
- `raw.ingest_event` records the start, the stop, the gate changes, the
  child exits, the drops, the shortfalls, and degraded mode. The log never
  holds a VIN, a location, a value, a payload, or a database URL.

## Dashboard and API

The web container serves a React application and an Axum API on the same
HTTPS origin. The server exports an [OpenAPI contract](../contract/openapi.json).
The browser uses the generated client through its typed facade. The domain
crate computes periods and measurements from time-bounded observations.
The web role can read only the granted columns and the restricted
drive-position function. See [position access](adr/0022-drive-positions.md).

`GET /api/v1/activity?end=YYYY-MM-DD&days=30&prices=false` returns the
event facts and daily measured contributions for a session. Each
contribution identifies a drive or parked segment, or stays unassigned.
Totals and rankings use the same contributions. Missing readings stay
distinct from a measured zero. Incomplete periods carry a subtotal label
and cannot supply percentages or distance equivalents. Set `prices=true` for the
home cost aggregates. The same 1, 7, and 30 local-day bounds apply as
for the calendar. No location samples, maps, or full measurement series
are in the response. History requests run sequentially, with two browser
data reads at most across panels. The server verifies each completed
drive in `POST /api/v1/drive/previews`. Up to eight drives share one
read-only transaction. Only relative strokes and place names return to
the browser.

## Owner access and integrations

Only a verified passkey can start or approve a browser session. The
requesting browser holds the QR claim cookie. The phone signs an
approval and the requesting tab receives the session. A separate login
role persists public credentials, session digests, deadlines, and a
cookie authentication key. Recovery needs an operator-issued code.
[ADR 0024](adr/0024-owner-passkeys.md) covers the trust boundaries.

The optional reader token authenticates only the three routes in the
[agent guide](authentication.md#agent-token). The snapshot summarizes
the most recent drive and charge starting within 720 hours. The server
caps its Gear and charge-state reads at 20,000 each. A missing start can
make the summary unavailable. Distances use kilometres, energy uses kWh,
and charge level uses percent.

The web service can request prices for a user's tariff and time range
from [Spot Price](configuration.md#spot-price). A browser that opens a
recorded route may request map tiles from OpenFreeMap. The provider can
infer the approximate viewing area. Coordinates, vehicle identifiers,
session tokens, and route timestamps stay out of tile requests.

## Repository layout

| Path                           | Content                                                        |
| ------------------------------ | -------------------------------------------------------------- |
| `ingest/Dockerfile`            | Image of the service: `ingest` and `fleet-telemetry` (ADR 0001) |
| `ingest/entrypoint.sh`         | Start command: writes the TLS files, then starts `ingest run`  |
| `ingest/server_config.json`    | Configuration of `fleet-telemetry`                             |
| `.dockerignore`                | Allowlist of the build inputs of `ingest/Dockerfile` and `webapp/Dockerfile` |
| `config/example.env`, `config/example.env.test` | Templates for local receiver and test settings |
| `config/telemetry_fields.json` | Shared signal names, intervals, and triggers for the vehicle  |
| `crates/ingest/`               | Rust ingest process                                            |
| `crates/ingest/.sqlx/`         | Query metadata of the SQLx macros of `ingest`                  |
| `crates/domain/`               | Package `telemetry-web-domain`: web domain rules of the battery and consumption views, the charge sessions, and the vehicle snapshot |
| `crates/server/`               | Package `telemetry-web-server`: HTTP server, problem mapping, static files, contract export (ADR 0010) |
| `contract/openapi.json`        | Committed OpenAPI 3.1 export of the server                     |
| `packages/api-client/`         | Generated client and Zod schemas (`src/generated/`, never edited) and the facade |
| `web/`                         | The SPA: Vite, React, TanStack Router and Query                |
| `e2e/`                         | Playwright journeys against the test server                    |
| `webapp/Dockerfile`            | Image of the web service: server and built SPA (ADR 0010)      |
| `package.json`, `pnpm-workspace.yaml`, `pnpm-lock.yaml` | pnpm workspace and locked npm packages |
| `migrations/`                  | SQLx migrations of the raw schema (ADR 0002)                   |
| `db/auth-migrations/`, `db/auth-roles.sql` | Isolated login store and grants |
| `db/roles.sql`                 | Database roles, schema, and privileges (ADR 0002)              |
| `scripts/sqlx-metadata.sh`     | Checks or writes `crates/<crate>/.sqlx/` against a test database |
| `scripts/image-check.sh`, `scripts/image-check-web.sh` | Build the images and check the containers (CI job `image-check`) |
| `scripts/contract-check.sh`    | Compares the committed contract and client with a new export   |
| `scripts/bundle-size.sh`       | Checks the gzip size of the initial JS and CSS of the SPA      |
| `Cargo.toml`, `Cargo.lock`     | Rust workspace, lints, and locked dependencies                 |
| `rust-toolchain.toml`          | Rust toolchain version                                         |
| `mise.toml`                    | Tool pins and the project commands                             |
| `clippy.toml`, `deny.toml`     | Clippy and cargo-deny settings                                 |
| `VISION.md`                    | Product intent, non-goals, and privacy posture                 |
| `STACK.md`                     | Technology, commands, infrastructure, and release rules        |
| `DOCTRINE.md`                  | Shared rules: checks, hard lines, authority, and records       |
| `CLAUDE.md`                    | Operating contract for Claude Code                             |
| `AGENTS.md`                    | Operating contract for Codex                                   |
