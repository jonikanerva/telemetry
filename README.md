# Telemetry

A private service that collects the telemetry of one Tesla vehicle and turns
it into a history of drives, charging sessions, and parked periods.

The vehicle streams its data with Tesla
[Fleet Telemetry](https://github.com/teslamotors/fleet-telemetry). This
repository contains the ingest service that receives the stream and
stores it, and the web application that shows it.

## Status

| Part                | State                                                             |
| ------------------- | ----------------------------------------------------------------- |
| Ingest service      | Deployed: the image of ADR 0001. The vehicle connects. `config/telemetry_config.json` selects 202 fields ([usage estimate](docs/telemetry-usage-estimate.md)); the vehicle streams the config that the owner sent last. No record reaches the Railway log. |
| Rust ingest process | Live. `ingest/Dockerfile` builds the image of ADR 0001: `ingest` starts `fleet-telemetry`, receives the records over ZMQ, and writes them to PostgreSQL. On Railway an init is PID 1 and `ingest` is PID 2. A merge to `main` that changes a watch path releases it; [STACK.md](STACK.md) section 15 has the release steps and the post-release checks. |
| Storage             | Live on the Neon branch `production` of the project `telemetry` (PostgreSQL 19, ADR 0019): schema `raw`, migrations, and writer in `crates/ingest` (ADR 0002). `ingest migrate` runs as the Railway pre-deploy command. |
| Application and web | Live: the web server (`crates/server`), the SPA (`web/`) with owner passkeys (ADR 0024) and the battery view (ADR 0013), the generated API client, and the image `webapp/Dockerfile` (ADR 0010). The Railway service `telemetry-web` serves the custom domain `tesla.calmdonut.com`. See [VISION.md](VISION.md) for the product direction. |

## How it works

```text
Tesla vehicle
   │  mTLS WebSocket, port 57438
   ▼
telemetry.calmdonut.com  (DNS only, CNAME to the Railway TCP proxy)
   │  raw TCP; the proxy does not terminate TLS
   ▼
ingest                   (Rust: the gate on port 4443)
   │  127.0.0.1:4444
   ▼
fleet-telemetry          (Tesla's upstream server, child of ingest)
   │  ZMQ on 127.0.0.1:5284
   ▼
ingest → PostgreSQL      (Neon; planned: application and web)
```

- The vehicle authenticates with a client certificate from Tesla. The ingest
  service terminates mTLS itself.
- The vehicle trusts the server certificate through the CA in its telemetry
  config. The service uses a Cloudflare Origin CA certificate.
- A telemetry config tells the vehicle where to connect and which signals to
  send. The config is signed with the Tesla application private key.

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

## Repository layout

| Path                           | Content                                                        |
| ------------------------------ | -------------------------------------------------------------- |
| `ingest/Dockerfile`            | Image of the service: `ingest` and `fleet-telemetry` (ADR 0001) |
| `ingest/entrypoint.sh`         | Start command: writes the TLS files, then starts `ingest run`  |
| `ingest/server_config.json`    | Configuration of `fleet-telemetry`                             |
| `.dockerignore`                | Allowlist of the build inputs of `ingest/Dockerfile` and `webapp/Dockerfile` |
| `config/telemetry_config.json` | Telemetry config for the vehicle: host, port, CA, and signals  |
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

## Requirements

- A Tesla developer application with a public key hosted on its domain, and
  the matching virtual key paired with the vehicle.
- A host that forwards raw TCP to the container. An HTTP proxy that
  terminates TLS does not work.
- A DNS name for the ingest service and a TLS certificate for that name.

## Configuration

The start command `ingest/entrypoint.sh` reads two variables. It writes
them to files with mode 0600 for `fleet-telemetry`, removes them from the
environment, and starts `ingest run`.

| Variable   | Content                               |
| ---------- | ------------------------------------- |
| `TLS_CERT` | Server certificate chain, PEM format  |
| `TLS_KEY`  | Server private key, PEM format        |

`ingest run` reads these variables and stops at the start when one is
missing or not valid (`crates/ingest/src/config.rs`). The `ENV` lines of
`ingest/Dockerfile` set the fixed values. The Railway service variables
hold the other values. Do not set an image value as a Railway variable:
a service variable replaces the value of the image.

| Variable                        | Content                                                        | Source           |
| ------------------------------- | -------------------------------------------------------------- | ---------------- |
| `PORT`                          | Port of `/health`: 8080                                        | Railway variable |
| `INGEST_GATE_PORT`              | Public port of the gate: 4443                                  | Image            |
| `INGEST_UPSTREAM_PORT`          | Loopback port of `fleet-telemetry`: 4444                       | Image            |
| `INGEST_ZMQ_PORT`               | Loopback port of the ZMQ PUB socket of `fleet-telemetry`: 5284 | Image            |
| `INGEST_METRICS_PORT`           | Loopback port of its Prometheus metrics: 9090                  | Image            |
| `INGEST_CHILD_PROGRAM`          | Absolute path of the `fleet-telemetry` program                 | Image            |
| `INGEST_CHILD_CONFIG`           | Absolute path of its configuration file                        | Image            |
| `DATABASE_URL`                  | URL of the role `telemetry_ingest`; a secret                   | Railway variable |
| `INGEST_FLUSH_INTERVAL_SECONDS` | Optional: the flush interval, 1 to 900, default 900            | Not set          |

`ingest migrate` reads `MIGRATION_DATABASE_URL`, the URL of the role
`telemetry_migrator` (a Railway variable). Variables that start with
`INGEST_TEST_` shorten limits for the end-to-end tests. Only a debug build
reads them, and the image holds a release build.

Local files that must never be committed. `.gitignore` excludes them.

| Path                     | Content                                               |
| ------------------------ | ----------------------------------------------------- |
| `.env`                   | Short-lived Tesla OAuth access token                  |
| `.env.test`              | `TEST_DATABASE_URL` of the Neon branch `test`         |
| `secrets/tesla_fleet.key`| Tesla application private key                         |
| `secrets/tls.*`          | Server certificate and key                            |
| `.bin/`                  | Locally built Tesla tools                             |

## Owner passkeys

Open [Telemetry](https://tesla.calmdonut.com/) and select **Kirjaudu
tällä laitteella**. To sign in on the parked car or another browser,
open your bookmark there and scan its QR with your phone camera. Confirm
the site and four digits on both displays before tapping **Hyväksy
kirjautuminen**. Never approve a QR someone sent you. The requesting
browser returns to its bookmark. The phone gains no session from approval.

**First key or loss of all keys.** With operator access to the production
web service, run `mise run reset-passkey` in the repository. This uses
Railway SSH and prints a one-use code to your own terminal. Keep it
private. To select a registered local key for this command only, set
`TELEMETRY_SSH_IDENTITY` to its path. This leaves your SSH settings
unchanged and skips the SSH agent for that connection. Open [recovery](https://tesla.calmdonut.com/palautus) within
15 minutes, enter the code and a label, and create the key. Prove the
new key by signing with it. Until that succeeds the old keys stay valid.
Success replaces **all** old keys and ends all sessions. Restarting the
service disarms recovery. Outside Railway run the same binary command
`telemetry-web-server reset-passkey` on the web host as its service user.

**Second key.** Sign in, open [Turvallisuus](https://tesla.calmdonut.com/turvallisuus),
and select **Lisää pääsyavain**. Authenticate with the existing key, save
the new one in a different vault, and verify it. Use 1Password and Apple
Passwords. Each removal requires a new assertion and ends all sessions.
The final key cannot be deleted here. Use recovery to replace it.

With the login store enabled, sessions survive releases. They last at most
90 days or 30 idle days. Select **Kirjaudu ulos kaikilta laitteilta** to
revoke every session, including the car. A browser can discard its own
cookies sooner. See [activation and cutover](docs/web-release.md#owner-login).

## Web password

Keep the password during the owner's device trial only. The service
holds only an Argon2id hash of the password in the
Railway variable `WEB_PASSWORD_HASH`. The owner makes the hash on the
owner's computer; the password and the hash never pass through an agent,
a PR, an issue, or a log.

1. Make a long random password in the password manager. Use 20 or more
   characters. The command accepts 16 to 1024 bytes.
2. Copy the password to the clipboard. In the repository on macOS, run
   these commands. They make the hash and set the variable without a
   deployment. Neither the password nor the hash appears on the screen,
   in the shell history, or in the process list. `&&` stops the second
   step when `hash-password` fails; its error goes to standard error:

   ```sh
   HASH="$(pbpaste | cargo run --quiet --locked -p telemetry-web-server -- hash-password)" \
     && printf '%s' "$HASH" \
     | railway variable set -s telemetry-web -e production --skip-deploys --stdin WEB_PASSWORD_HASH
   unset HASH
   ```

   On another system, replace `pbpaste` with `(IFS= read -rs PW &&
   printf '%s' "$PW")`: `read -s` reads without an echo, and `printf` is a
   shell builtin.
3. Clear the clipboard.
4. The new value applies at the next deployment. Revoke existing
   sessions from **Turvallisuus** when changing a password.

`hash-password` removes one line end at the end of the input. Every other
character, also a space, is part of the password. Its output is one line
that starts with `$argon2id$v=19$m=65536,t=3,p=1$`. The shell command
substitution `$(...)` removes its line end, and `printf '%s'` adds none.

The server rejects a configured hash outside the
accepted parameters (`crates/server/src/auth/password.rs`). The error
names the variable and the reason, never the value.

A server with neither the login store nor a valid password refuses to start.

## Ohjaamo

The single-car dashboard has five bookmarkable, session-protected routes.
Opening the root goes to **Auto**. Login restores the requested route.

| Page | Path | Purpose |
| --- | --- | --- |
| Auto | [`/auto`](https://tesla.calmdonut.com/auto) | Latest observations and three recent trips. Select the battery gauge to open its history. |
| Ajot | [`/ajot`](https://tesla.calmdonut.com/ajot) | Trip archive, [TAD](https://tesla.calmdonut.com/ajot/tad), and [statistics](https://tesla.calmdonut.com/ajot/tilastot). |
| Parkissa | [`/parkissa`](https://tesla.calmdonut.com/parkissa) | Current and past stays, their charges, and idle use. |
| Energia | [`/energia`](https://tesla.calmdonut.com/energia) | Home costs, [driving efficiency](https://tesla.calmdonut.com/energia/ajokulutus), [energy use](https://tesla.calmdonut.com/energia/energiankaytto), and [battery history](https://tesla.calmdonut.com/energia/akku). |
| Lataus | [`/lataus`](https://tesla.calmdonut.com/lataus) | A touch-friendly estimate for the parked car. |

Select the last update in the navigation rail to refresh. To sign out,
open [`/ulos`](https://tesla.calmdonut.com/ulos) and select **Kirjaudu ulos**.
Visiting a page never ends the session. The next login returns to the bookmark.

The initial archive holds 30 Helsinki dates. Extend it in 30-day steps
or choose a calendar month. The app preserves filters and the return
position when a detail closes. For a stay at a calendar
boundary the client retrieves adjoining stationary events before
filtering the grouped stays. A detail uses an opaque history reference.
The selected event exists only in memory. A reload opens the list.
The short-drive toggle reveals trips under one kilometre and sub-minute
moves without a distance. List filters never delete observations.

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
read-only transaction. Only relative strokes return to the list.

The estimated driving range uses the energy divided by distance of
measured, completed trips of at least one kilometre without recorded
losses over the last 30 days. The energy per percentage point is the
slope of `EnergyRemaining` against simultaneous `BatteryLevel` readings.
The fit allows a buffer at zero. It needs at least ten paired readings
between 10% and 95%, at least 20 percentage points of spread, and
R² of at least 0.98. A missing fit or nonpositive consumption yields
no personal estimate. Nominal capacity is separate. The car estimate
uses the reported `RatedRange` in miles converted to kilometres.

## Inspect a drive

Select a recent drive or an **Ajot** row. Travel between adjacent
drives with the arrow buttons. The five views cover speed, charge
level, battery use, temperature, and the 30 minutes before departure.
Speed and temperature lines connect successive readings. Temperature
extends the first and last readings to the drive edges. These visual
estimates never add observations to the cursor, map, or calculations.
The pre-departure interval starts no earlier than the previous return
to Park. Icons mark observed active functions. The energy change is
the net battery change over the measured portion of that interval.

The dashboard sends the journal's complete UTC `start` and `end`
instants, including fractions, in the JSON body of `POST /api/v1/drive`.
The measurement and comparison APIs remain available, including
`POST /api/v1/drive-comparison`. These reads require an owner session.
Browser POST requests require the application origin and keep drive
identifiers out of browser and proxy URLs.

For drive measurements the server verifies both gear boundaries,
accepts up to 720 hours per drive, and reads up to
20,000 observations per field plus one to detect a cut. A cut field cannot
supply an estimate for the whole drive. The journal's one-hour lookback
still applies to boundary values. The response has no location fields.
The agent token cannot read this route.

**Ajoreitti** draws the selected route from a separate session-only
`POST /api/v1/drive/route` request. The line and charts work without
OpenFreeMap. The browser requests the background automatically only when
the selected drive has a drawable route. The tile host sees the requested area and
IP address. No route samples, timestamps, or vehicle identifiers go to
the provider. Two fixes suffice to show the observed endpoints. A recorded loss,
invalid fix, or gap over 30 seconds breaks the line even with only
two fixes. A cursor without a position within five seconds has no marker.

## Tesla Assisted Driving

Open **Ajot** and select **TAD**. The owner session protects the page and
`GET /api/v1/tad`. The agent token cannot read it.

[Tesla's field definitions](https://developer.tesla.com/docs/fleet-api/fleet-telemetry/available-data)
give total miles (`MilesSinceReset`, 258) and assisted miles
(`SelfDrivingMilesSinceReset`, 259) since the statistics reset. The summary
shows the newest usable pair at one vehicle timestamp among the last 20,000
assisted readings, independent of the selected days. It converts miles to
kilometres and gives the assisted share. A double zero can be transient.
The summary skips it and never assumes a reset date.

The **TAD** tab shows the most recent drives. The archive, Auto, and the drive
detail use the same per-drive evidence. The API covers 1, 7, or 30
Helsinki days per read. The percentage uses the widest interval with
paired readings and a positive total change. A separate assisted sample
outside that interval cannot hide a valid pair. A partial label means
the measured interval covers only part of the trip.

A paired reading from the adjoining parking period can extend the
interval. Two verified parking pairs can bracket a short trip even
without an assisted reading between the shifts. Require Park
throughout, no recorded loss, a shift odometer reading, and a separate
odometer observation within 30 seconds of the pair. All intervening
odometer readings must agree within one step (0.1 mile). Look up to 24
hours on each side. Never cross another departure. Without a matching
total, a positive observed assisted change and both shift odometer
readings give a lower bound against the recorded drive distance.
The UI rounds that bound down and marks it with ≥. A shorter paired
interval cannot replace a higher proven minimum with a lower share.

The journal odometer estimate bounds positive changes. A decrease,
invalid counter, double zero, inconsistent distance, recorded loss, or
incomplete measurement or loss read prevents a claim for that drive.
The server reads at most 20,000 observations per field plus one to detect
a cut. Samples cannot identify the exact times when assistance was active.

Auto shows whole PSI converted from the four bar readings. The
session-only TAD route also supplies `SelfDrivingSoftwareVersion` when
available. No map version is inferred. The agent snapshot is unchanged.

## Inspect charging

Open **Parkissa**. Contiguous stationary periods and charges form one
stay. The current stay comes first. Completed stops shorter than 15
minutes are hidden. The list shows the charge level lost outside
charging, so a charge does not cancel later idle use. The detail uses
measured battery energy for the estimated lost distance. Activity flags
describe observations and cannot attribute kWh to individual systems.

The AC plot divides measured charger input by elapsed hours. Show a
sustained drop only for a complete continuous home session with at least
two samples and 15 minutes on both sides. Fit the two time-weighted
levels, requiring a drop of at least 2 kW and 20% and a standard
deviation of at most 0.9 kW per level. The change is evidence of a lower
rate. The data cannot establish its cause.

`GET /api/v1/charges` accepts the calendar's `end` and `days` parameters.
It requires a browser session. The agent token cannot read this route.
The server uses the journal's state context and reads at most 20,000
samples per field plus one to detect a cut. A cut field is omitted. A
truncated read cannot supply charger input, efficiency, or a comparison.
Only consistent in-session location flags supply a place category.
No previous location is carried forward.

[Tesla's field descriptions](https://developer.tesla.com/docs/fleet-api/fleet-telemetry/available-data)
distinguish usable `Soc` (%), nominal `EnergyRemaining` (kWh),
charger-side `ACChargingEnergyIn` (kWh), and battery-side
`DCChargingEnergyIn` (kWh, also during AC charging). Positive power
observations during charging identify AC or DC. AC power stays in source
units. DC power is in kW. The module temperatures assume °C.

Only AC sessions supply grid intervals. Each interval keeps the times and
difference of consecutive nondecreasing counter readings within one
active period. Invalid samples and recorded losses break coverage.
No reset is assumed. The estimate divides the battery gain by positive
grid input only when both cover the same complete session, the boundary
samples coincide, and the gain lies between zero and the input.
A partial subtotal stays partial. Only a confirmed home session with
grid intervals can have a cost estimate (below).

The API retains the DC comparison operation. Its optional
`first` and `second` parameters identify the two journal starts in UTC.
Each power value is observed at the usable charge sample or linearly
interpolated from readings within 15 seconds on each side. Traces split
at pauses, losses, invalid samples, and gaps over two minutes. An
unmatched charge sample breaks the comparison. For nondecreasing traces
the times cover the widest shared continuous rise, with linear estimates
at its boundaries. No common rise means no elapsed comparison.

## Home electricity and the next charge

Open **Lataus** or bookmark `/lataus`.
The owner session protects the page and `GET /api/v1/next-charge`.
The page estimates what a charge at home would cost. It never schedules
a charge or contacts the car or Home Assistant.

Set the optional secret `SPOT_PRICE_API_KEY` on **telemetry-web** only,
as the raw key, without the bearer prefix. The service account needs the
correct contract history and Europe/Helsinki time zone. Leave the key
unset to disable both price reads. No browser variable or database
migration is needed. The optional server variables below are assumptions
for future charging only. Use decimal points.

| Variable | Assumption | Default | Range |
| --- | --- | --- | --- |
| `HOME_USABLE_KWH` | Usable battery energy | 75 kWh | 1 to 200 |
| `HOME_CHARGING_KW` | Constant grid power | 11 kW | 1 to 22 |
| `HOME_LOSS_PERCENT` | Share of grid energy lost | 0% | 0 to 50 |

- **History.** Split each measured AC counter delta uniformly over its
  elapsed time. Multiply the energy in each covered part by that
  interval's historical total in cents/kWh, including margin, transfer,
  tax and VAT. Each tariff applies from its start up to its exclusive
  end. Show the priced kWh and only a subtotal if either the counter or
  the tariffs have gaps. A successful empty reply means no historical
  prices. A failed or timed-out request affects only charges with meter
  intervals on its Helsinki dates. Any priced subtotal stays visible.
- **Energy.** Aggregate meter intervals on their local day of use.
  Weight the home price by matching grid kWh. The per-100-km cost uses
  total battery use, measured distance, the matched home charging
  efficiency, and the weighted home price. Omit it without sufficient
  evidence. Battery use counts each pair once, excludes charging, and
  keeps unassigned use separate. A pair across midnight requires both
  readings inside the selected range. Breaks and missed charge
  boundaries limit coverage. The since-charge report keeps its own
  measurement bounds.
- **Plan.** Start at `BatteryLevel`, then offer every higher multiple
  of ten up to 100%. The default is 80%, or the current reading when
  already there or above. The browser switches estimates locally. The
  API also keeps the car's own limit when known. A missing or invalid
  battery reading prevents an estimate. A sleeping car retains the
  last battery level. Its timestamp is available on that reading.
  A valid price always has a grade. Refresh from the navigation rail.
- **Timing.** The next 07:00 in Helsinki is the deadline. The search
  reserves 15 additional minutes. Only actual charging time supplies
  the finish, cost, rate, price grade, and normalized driving cost.
  Grid kWh equal configured usable capacity times the positive gain
  in percentage points divided by 100 minus the loss percentage.
  The API still includes the whole-window comparison. It expires
  the plan at `valid_until` (midnight, deadline, a start time, or a
  fresh reading's limit, whichever comes first). The browser also
  limits display to five minutes. Refresh to request new prices.

The [price integration decision](docs/adr/0023-home-charging-prices.md)
describes the request boundaries. Check the actual account coverage,
model inputs, and the parked browser privately before relying on estimates.

## Agent token

The owner's agent reads the API with a token instead of the password
(ADR 0020). The token opens only `GET` on three routes:
`/api/v1/snapshot`, `/api/v1/battery`, and `/api/v1/consumption`. It
cannot log in, change data, or open another route. The service holds
only the SHA-256 digest of the token in the optional Railway variable
`WEB_AGENT_TOKEN_SHA256`. Without the variable, agent access is off.

Make a token and set the variable on the owner's computer. The token and
the digest never pass through an agent of this repository, a PR, an
issue, or a log.

1. In the repository on macOS, run these commands. They make a token,
   set the digest without a deployment, and copy the token to the
   clipboard. Neither value appears on the screen or in the shell
   history:

   ```sh
   OUT="$(cargo run --quiet --locked -p telemetry-web-server -- new-agent-token)" \
     && printf '%s' "${OUT#*WEB_AGENT_TOKEN_SHA256=}" \
     | railway variable set -s telemetry-web -e production --skip-deploys --stdin WEB_AGENT_TOKEN_SHA256 \
     && printf '%s\n' "$OUT" | sed -n 's/^agent_token=//p' | tr -d '\n' | pbcopy
   unset OUT
   ```

2. Paste the token into the secret store of the agent. Clear the
   clipboard.
3. The new digest applies at the next deployment of the service. Redeploy
   the service in the Railway deployment view, or wait for the next
   release. Agent rotation does not revoke durable browser sessions.

The agent sends the token in the `Authorization` header, never in the
URL:

```sh
curl -sS --fail-with-body -H "Authorization: Bearer $AGENT_TOKEN" \
  https://tesla.calmdonut.com/api/v1/snapshot
```

The snapshot holds the newest value of each snapshot field and the
summaries `last_drive` and `last_charge`: the last drive and the last
charge session that start in the 720 hours before the answer. A summary
is `null` when no drive or session starts in that range. The snapshot
keeps the newest 20,000 Gear readings and 20,000 charge state readings.
If a row limit leaves the start unknown, the summary can be `null` even
when the 720-hour range contains readings. Distances are in km, energy
in kWh, and the charge level in percent.

The battery and consumption routes need a range, for example
`/api/v1/battery?range=24h` and `/api/v1/consumption?range=7d`. A
refused request gets `401` with the problem code `unauthenticated`: no
token, a wrong or old token, a header in another form, a route outside
the three routes, or `HEAD`. Two cases are different, as for a request
without a session: another method on one of the three routes gets
`405`, and an unknown `/api/` path gets `404`, both in the problem
format. `contract/openapi.json` describes the answers.

To rotate the token, repeat the steps: the old token gets `401` after the
deployment. Rotate it at once after a suspected leak. The server does
not limit the number of agent requests, so a leaked token can keep the
Neon compute awake and use the monthly CU-hours. To turn agent access
off, remove the variable in the Railway variables view and redeploy.

The server stops at the start when the variable is set but is not 64
lowercase hex digits. The error names the variable and the reason, never
the value.

## Deployment

Railway builds `ingest/Dockerfile` from `main` and deploys it. A merge to
`main` that changes a watch path is a release. The pre-deploy command
`ingest migrate` applies the migrations first; a failure stops the
deployment. A redeploy disconnects the vehicle for a short time. The
vehicle reconnects by itself and buffers its data meanwhile.

[STACK.md](STACK.md) section 15 lists the infrastructure, the Railway
settings, the release steps, the post-release checks, and the recovery
path.

## Change the vehicle telemetry config

The vehicle accepts a config only when the Tesla application private key
signs it. Tesla's
[`tesla-http-proxy`](https://github.com/teslamotors/vehicle-command) signs
the request. The owner does every step on the owner's computer. The
private key and the OAuth token stay there. Do not put a token, a key, or
the VIN in a file of this repository, a PR, or an issue.

Each signal that the vehicle sends counts against the Tesla usage of the
application, together with Home Assistant. When usage exceeds the billing
limit, Tesla removes the config from the vehicle, does not restore it, and
suspends the API also for Home Assistant (ADR 0018).

### Before the first send of a larger config

1. Open the usage page of the Tesla developer dashboard
   (`/dashboard/usage`). Read the usage of the current and the last month.
   The usage is Home Assistant plus the config that the vehicle streams
   now.
2. Add a payment method: "Manage Payment" on the same page. The default
   billing limit is 0, and Tesla allows a higher limit only with a payment
   method.
3. Set the billing limit: "Update Limit". The limit is 20 EUR each
   month. Tesla does not say whether the limit counts the usage before or
   after the monthly discount of 10 USD. The limit stays far above the
   highest modelled month in both readings: the noise case of the extreme
   month in [the usage estimate](docs/telemetry-usage-estimate.md) plus
   Home Assistant is about 12.0 USD of usage. Keep the limit when the
   dashboard shows the usage (ADR 0018).

### Send the config

1. Get a new Tesla OAuth access token. It expires in about 8 hours. Put
   it in `.env` (see "Configuration", local files). Load it with
   `set -a; . ./.env; set +a`, and give the commands the variable, for
   example `-H "Authorization: Bearer $<variable of .env>"`. Never type
   the token on a command line, so that it stays out of the shell
   history.
2. Start `tesla-http-proxy` locally with the application private key.
3. Send `POST /api/1/vehicles/fleet_telemetry_config` through the proxy
   with the VIN and `config/telemetry_config.json` of the merged `main`.
   The car does not need to be awake.
4. Wake the car once with the Tesla phone app, for example by opening the
   app. The vehicle adopts the config when it next connects. Do not use
   the API `wake_up` endpoint: Tesla bills each wake.
5. Read `GET /api/1/vehicles/{vin}/fleet_telemetry_config` until `synced`
   is `true`.
6. Read `GET /api/1/vehicles/{vin}/fleet_telemetry_errors`. The list must
   be empty.
7. Check new field numbers in `raw.vehicle_signal` when adding fields.
   For `include_fields`, compare timestamps after sync. Look for
   `Odometer`, `EnergyRemaining`, and `Soc` with each `Gear` publication,
   and `EnergyRemaining` and `Soc` with each `DetailedChargeState`
   publication. Check both ends of a drive and a charge. Distinguish
   invalid markers from usable values. Check that `MilesSinceReset` (258)
   carries `SelfDrivingMilesSinceReset` (259) at the same vehicle instant
   and that field 278 reports a version. The assisted counter also has
   its own publications. A trigger that has not fired yet
   leaves that check pending.

### Roll back

Send the previous config from Git with the same steps, for example
`git show <commit>:config/telemetry_config.json`. Do not use
`DELETE /api/1/vehicles/{vin}/fleet_telemetry_config`: it stops all
collection.

### Checks after the send

The statements of `scripts/usage-measurement.sql` give the stored
values; "Measure the usage" in
[the usage estimate](docs/telemetry-usage-estimate.md) tells how to run
them and how to compare them with the dashboard.

- After two days: read the usage on the dashboard, and run statements 1
  to 3 and 8. The usage since the send must stay near the planning month
  of the usage estimate (3.35 USD for a full month). If it grows much
  faster, roll back and report it.
- After one week: compare the connections and the connected time of the
  week before and the week after the send (statements 4 and 5). The car
  must sleep as before (`VISION.md`, "Success Definition"). If it sleeps
  less, roll back and report it.
- After the first full month: run every statement, compare the
  dashboard usage with the planning month of the usage estimate, and
  read the bill. Report a difference to the lead, so that the estimate
  gets the measured value.

## Verification

The project commands are mise tasks. Install
[mise](https://mise.jdx.dev/) and [rustup](https://rustup.rs/), then run:

```sh
mise trust
mise run setup
mise run verify
```

`mise run verify` runs the database tests on a new local PostgreSQL
server in [Apple `container`](https://github.com/apple/container) (version
1 or later). The task starts a stopped service of the tool itself. It needs
no database URL. `mise run setup` checks the tool and pulls the image.

`mise run verify` is the single local gate. During development, run
`mise run light`: the fast checks and the tests without a database.
[STACK.md](STACK.md) section 3 lists the tasks and what each one checks. `mise run setup` also installs
Node.js and pnpm (pinned in `mise.toml`), the npm packages, and the
Playwright browser (Chromium).

After a change of an HTTP type or route, export the contract and generate
the client again, and commit both:

```sh
mise run contract
```

The web server reads `PORT`, `WEB_STATIC_DIR` (the image sets it), and the
optional `RAILWAY_GIT_COMMIT_SHA` (the version). The test server serves
HTTPS and also reads `WEB_TEST_TLS_CERT` and `WEB_TEST_TLS_KEY`: the PEM
files of its certificate and key. `e2e/tls-cert.sh` makes a self-signed
certificate for `localhost` that is valid for 2 days, in the ignored
directory `e2e/.tls/`. To run the test server with the built SPA locally:

```sh
cargo build --locked -p telemetry-web-server --features test-server
pnpm run build:web
sh e2e/tls-cert.sh e2e/.tls
PORT=4173 WEB_STATIC_DIR=web/dist WEB_TEST_TLS_CERT=e2e/.tls/cert.pem \
  WEB_TEST_TLS_KEY=e2e/.tls/key.pem target/debug/telemetry-web-server serve-test
```

Then open <https://localhost:4173> and accept the self-signed certificate.

The GitHub Actions workflow `.github/workflows/ci.yml` also runs
`mise run ci` on linux/amd64 for each pull request that is not a draft and
each push to `main`. Its job `image-check` builds both images and checks
the running containers (`scripts/image-check.sh`,
`scripts/image-check-web.sh`) with Docker, and its job `vuln` runs
`mise run vuln`. On a pull request, these two jobs run only when one of
their inputs changes (`scripts/ci-select.sh`). The full check is a green
`ci` job or one local `mise run verify` (STACK.md section 14).

`scripts/test-postgres.sh` starts the test server, locally and in CI
(STACK.md section 3, ADR 0017). Each run gets a server of its own with a
new test CA, and every connection verifies the server certificate
(`sslmode=verify-full`).

Two role tests need Neon. Run them with `mise run test-neon` after a
change of the storage code, `db/`, `migrations/`, or a TLS crate, and
before an ingest release. The task needs `NEON_TEST_DATABASE_URL`: the URL
of the role `neondb_owner` on the Neon branch `test` of the project
`telemetry`. Keep it in `.env.test` or another local file; never commit
it:

```sh
set -a; . ./.env.test; set +a   # exports NEON_TEST_DATABASE_URL; the value must be in quotes
mise run test-neon
```

The tests refuse the production endpoint. Each test works in a schema of
its own and removes it, so two runs can share the branch.

After a change of a query or a migration, write the query metadata again
and commit the `.sqlx/` directory of each crate with queries (for example
`crates/ingest/.sqlx/`):

```sh
mise run sqlx-prepare
```

## Database roles

The ingest process uses two database roles (ADR 0002, "Roles and
privileges"): `telemetry_migrator` owns the schema `raw` and runs
`ingest migrate`; `telemetry_ingest` runs `ingest run` and can only read
and insert. The web service uses a third role, `telemetry_web`. It can
only read, and only the columns that the web uses. Each grant is a
`SELECT` on a list of columns, never on a whole table. The array
`web_columns` in `db/roles.sql` holds the list.

The web role has no direct access to `vehicle_signal.latitude` or
`longitude`. After migration 2 and a new role setup, it can call
`drive_positions` for one complete drive (ADR 0022). It cannot read
`is_resend`, the VIN, `unprocessed_record`,
`vehicle_alert`, or `vehicle_error`. It reads `bool_value` and
`json_value` for the vehicle snapshot (ADR 0020). A column that a migration adds
stays unreadable for the web role.
`db/roles.sql` creates the three roles and the schema. Run it once
on each Neon branch that runs the service, before the first deployment
that runs `ingest migrate`. The script is idempotent. A run changes the
password and the LOGIN attribute of a role only when the run gives the
password of that role. A role without a given password keeps its
password and its LOGIN attribute. A role that a run creates without a
password cannot log in until a later run gives its password.

The script grants the web role its table privileges only on tables that
exist. On a new branch, the tables exist only after `ingest migrate`.
Run the script again after the first `ingest migrate`. Each run
removes every other privilege of the web role in the schema and grants
the exact set again, in one transaction.

A new column or table in a query of the web needs a new grant: add it
to `web_columns` in `db/roles.sql`, and run the script again after the
migration that creates it. The route uses a separate function grant.
Run the password-free procedure after migration 2 and before releasing
the route API. See [ADR 0022](docs/adr/0022-drive-positions.md) for
privilege verification and recovery.

The procedure needs no `psql`. It runs the script through the same Rust
code that the tests use:

1. Read the owner URL of the branch with the Neon CLI (`neon`, the global
   mise tool):

   ```sh
   export OWNER_DATABASE_URL="$(neon connection-string production \
     --project-id <project-id> --role-name neondb_owner \
     --database-name neondb --ssl verify-full)"
   ```

   Then generate a password only for each role that needs a new
   password. Each variable that you set changes the password of its
   role, and the service that uses the role cannot connect until its
   Railway variable has the new password (step 3).

   - The first run on a new branch: all three roles.

     ```sh
     export TELEMETRY_INGEST_PASSWORD="$(openssl rand -hex 32)"
     export TELEMETRY_MIGRATOR_PASSWORD="$(openssl rand -hex 32)"
     export TELEMETRY_WEB_PASSWORD="$(openssl rand -hex 32)"
     ```

   - The web role only, for example its first run on a branch where the
     ingest roles exist: set only `TELEMETRY_WEB_PASSWORD`.

     ```sh
     export TELEMETRY_WEB_PASSWORD="$(openssl rand -hex 32)"
     ```

   - A run after a migration: no password variable. The run needs only
     `OWNER_DATABASE_URL`.

   A password must have 32 to 128 letters and digits, so it needs no
   escape in a URL; the program refuses other passwords. An unset
   variable keeps the password and the LOGIN attribute of its role.

2. Run the script:

   ```sh
   cargo run --locked -p ingest --example setup_roles
   ```

   The program logs one JSON line: `roles_applied`, or `roles_failed` with
   a static class and code. It never logs the URL or a password. The
   passwords reach the server as plain text, because Neon accepts no
   other form. They are bound values of a `set_config()` statement and
   then part of an `ALTER ROLE` statement, so a Neon server log can show
   them (ADR 0002). After a suspected leak, repeat the procedure with new
   passwords.

3. Set the Railway variable of each role whose password changed in
   step 1, with the host of the owner URL. A role without a new
   password keeps its variable. Use the direct host, not the `-pooler`
   host: the connections set the `search_path` at start, and
   `ingest migrate` takes a session lock. Set the variables with
   `railway variable set --skip-deploys`, so that no deployment starts
   (`docs/ingest-release.md`, section 1).

   - Service `telemetry`, ingest role:
     `DATABASE_URL=postgresql://telemetry_ingest:<ingest password>@<host>/neondb?sslmode=verify-full`
   - Service `telemetry`, migrator role:
     `MIGRATION_DATABASE_URL=postgresql://telemetry_migrator:<migrator password>@<host>/neondb?sslmode=verify-full`
   - Service `telemetry-web`, web role:
     `DATABASE_URL=postgresql://telemetry_web:<web password>@<host>/neondb?sslmode=verify-full`

4. Unset the variables of step 1 and close the shell.

## Contributing

This is a personal project. Work follows the contracts in this repository:

- Each change starts from a GitHub issue or a direct task.
- Each change uses a `feat|fix|chore|docs/<topic>` branch and a pull
  request. Nothing is pushed directly to `main`.
- Commits use [Conventional Commits](https://www.conventionalcommits.org/).
- A hard-line change gets an independent review before merge.
- Pull requests merge with a merge commit.

[CLAUDE.md](CLAUDE.md), [AGENTS.md](AGENTS.md), and [DOCTRINE.md](DOCTRINE.md)
contain the full rules.

## License

No license is granted. All rights reserved.
