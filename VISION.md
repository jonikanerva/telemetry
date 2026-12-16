# Product Vision

> A change of this file needs the owner's approval.
> This file owns product direction, not technology.

## Vision

The owner understands how their Tesla uses energy over time. The car's own
telemetry becomes a private history that the owner can explore.

## Goal

Collect the telemetry of one vehicle continuously. Turn it into a history of
drives, charging sessions, and parked periods. Show that history as charts.
A live dashboard while the car is awake is optional.

## Audience and environment

- One person, the owner, uses this product. One vehicle: a 2025 Tesla Model Y Long Range AWD.
- The owner mostly uses Chrome on a laptop, occasionally a phone, and the parked car’s browser for charging estimates.
- The product runs on the owner's existing infrastructure: Railway (Hobby
  plan), Neon (Free plan), and Cloudflare (Free plan). The domain is
  `calmdonut.com`.
- The owner's Home Assistant uses the same Tesla developer application. Both
  share one monthly Tesla usage discount of 10 USD, one payment method, and
  one billing limit. The owner pays the usage above the discount, up to an
  agreed overage of about 10 EUR each month (ADR 0018).
- Tesla removes the telemetry configuration from the vehicle when usage
  exceeds the billing limit, also with a payment method on file. Tesla does
  not restore the configuration. The owner keeps the billing limit far
  above the expected usage.
- The vehicle sends data only when it is awake and online.

## Core Principles

- **History first.** A lost hour of data cannot be collected again. Data
  collection must continue when the web application fails or deploys.
  Accepted loss budget: a crash, a
  deploy, or a Neon outage can lose up to 15 minutes of queued data. A
  restart during a database outage longer than 15 minutes can lose the
  whole in-memory queue; this loss is also accepted. Each such loss stays
  visible as a gap.
- **Keep the source meaning.** No data is not zero. A gap stays a gap. Store
  the value and unit that the vehicle sent. Convert units for display.
- **Private by default.** The data shows where the owner is and when the
  owner is away. Nothing is public.
- **Stay inside the agreed budget.** The product adds no paid service
  except Tesla usage inside the agreed overage. Neon and Railway stay in
  their current plans without extra cost. Field selection and write
  patterns respect the Tesla, Neon, and Railway limits.
- **Low operations.** The owner does not maintain the product weekly.
  Certificates, configuration, and retention work without routine manual steps.

## Product Shape

The vehicle streams signals to the ingest service. The application stores the
signals and derives three kinds of period:

| Period | Starts and ends                          | What the owner sees                                             |
| ------ | ---------------------------------------- | --------------------------------------------------------------- |
| Drive  | Gear leaves P until gear returns to P    | Route, distance, duration, energy used, Wh/km, temperatures     |
| Charge | Charging starts until charging ends      | Place, energy added, power, start and end charge level, cost    |
| Parked | End of a drive or charge until the next  | Charge level loss, duration, outside temperature                |

The owner uses five directly bookmarkable pages, with dark styling and
one consistent navigation rail. Each page starts with a small number
of readings or a visualization. Detailed readings belong with the
selected drive, stay, or report.

1. **Auto** shows the last observed state of the car, range estimates,
   temperatures, odometer, tires, available software information, and
   the most recent drives. The gauge opens the battery history.
2. **Ajot** shows the archive, Tesla Assisted Driving share, seasonal
   comparisons, and individual drives. Short moves are hidden by default.
3. **Parkissa** combines stationary time and charging in a single stay.
   It distinguishes battery use while parked from energy added and
   shows charging power changes. Completed stops under 15 minutes stay
   out of the list.
4. **Energia** compares costs and energy use over time, explores driving
   efficiency against temperature, speed, distance, and time, and shows
   the battery history.
5. **Lataus** estimates the cheapest home charge before the next 07:00
   in Helsinki. The touch slider changes the estimate only. Home
   Assistant continues to use the limit in the car.

Charging cost: the price source is the
owner's `spot-price` service, for charging at home. The cost of a session
is the energy of each interval times the price of that interval, plus the
fixed parts from configuration: transfer, taxes, and margin. At other
places the cost is unknown. The view shows an unknown cost as unknown,
never as zero. The product does not use the Tesla charging history,
because it spends the shared Tesla usage.

The drive view shows a line, the first and last observed positions, the
distance, and the duration. It follows the time cursor and leaves gaps
visible. Opening a drive automatically loads its OpenFreeMap background
when a route is available. If the map fails, the line works on its own.
Lists use local silhouettes without a map or an external request.

States that every view handles: loading, data, no data yet, a gap in the
data, the car is asleep, the data is stale, and the service is unavailable.
A failed request must not look like an empty result.

## Non-Goals & Drift Guardrails

- No vehicle commands. The product reads data only.
- No Home Assistant integration. Home Assistant keeps its own polling.
- No accounts, no sharing, and no second vehicle.
- No public service and no general product for other Tesla owners.
- No new paid infrastructure and no new external provider without owner
  approval.

Signs of drift: a feature that needs the `vehicle_cmds` scope, a second user,
a public URL without access control, or a monthly cost beyond the agreed
Tesla overage.

## Decision Filter

- Does the change protect or improve the completeness of the history?
- Does the change keep location data private?
- Does the change stay inside the agreed Tesla budget and the Neon and
  Railway plans?
- Does the change answer a question about battery, consumption, charging, or
  driving that the owner wants to follow over time?
- Does the change add routine manual work for the owner?

## Success Definition

- The history of drives, charges, and parked periods has no gaps except when
  the car was asleep or offline, or a loss within the accepted loss budget (Core
  Principles). Each gap is visible as a gap.
- The owner can see battery, consumption, and charging trends over months.
- The views can be up to 15 minutes behind the vehicle.
- The monthly Tesla usage stays inside the discount plus the agreed
  overage. The Neon and Railway usage stays inside their allowances.
- The car sleeps as it did before telemetry was enabled.

## Persistence and Privacy Posture

| Data or capability               | Purpose                               | Storage or recipient                  | Retention or expiry                           |
| -------------------------------- | ------------------------------------- | ------------------------------------- | --------------------------------------------- |
| Raw signals: location, charge, energy, driving, charging, and climate values; lock, door, window, seat, Sentry Mode, guest mode, and valet mode states; the number of paired keys; navigation time and distance to the destination (not the destination); the software version; the vehicle name; the `LocatedAtHome`, `LocatedAtWork`, `LocatedAtFavorite`, and `HomelinkNearby` flags; the `HomelinkDeviceCount` | Source for periods and charts         | Neon Postgres                         | No deletion until the derived periods exist; the owner sets the period in the web phase |
| Drives, charges, parked periods  | Long-term history                     | Neon Postgres                         | No expiry                                     |
| Vehicle identification number    | Identifies the data source            | Neon Postgres                         | No expiry                                     |
| Tesla application private key    | Signs the vehicle telemetry config    | Owner's computer only                 | Kept while the product is in use              |
| Ingest TLS certificate and key   | Server identity for the vehicle       | Railway service variables             | Certificate expires in 2041; CA root in 2029  |
| Tesla OAuth access token         | Sends the telemetry config to Tesla   | Owner's computer only, `.env`         | About 8 hours                                 |
| Database credentials of `telemetry_ingest` and `telemetry_migrator` | Let the ingest service write records and apply migrations | Railway service variables | Kept while the product is in use; rotate after a suspected leak |
| Operational records (`raw.ingest_event`): starts, stops, gate changes, child exits, drops, shortfalls | Make gaps and restarts visible | Neon Postgres | No expiry |
| Owner passkeys | Let the owner use a passkey on this device or approve a QR request on a phone | Private keys in the owner's password managers. Public credentials and labels in Neon | Until removal or owner recovery |
| Login sessions | Keep the owner signed in across web releases | Secure browser cookie. Session digests, deadlines, and a cookie authentication key in Neon | Up to 90 days, 30 days idle, or earlier revocation |
| Login and recovery requests | Bind a new login to the requesting browser and allow operator recovery | Volatile web process memory, short-lived QR claim cookie, and operator code digest | Two minutes for login, 15 minutes for recovery. A restart clears pending requests |
| Authentication database credential | Limit access to the private login store | Web service variables | Until rotation |
| Temporary web password hash | Preserve access during device verification | Web service variable, managed by the owner | Remove after both passkeys, recovery, and the car have been verified |
| Time range of a charge at home | Read the electricity price for the charging cost | The owner's `spot-price` service; the request holds no location and no VIN | Not checked yet (the owner's service) |
| Agent token | Lets the owner's agent read the vehicle snapshot, battery, and consumption answers | The token: the owner's agent (Tesler, a Grok agent of xAI). The SHA-256 hash: Railway service variables of the web service; the owner creates both on the owner's computer | Until the owner replaces the token |
| Vehicle snapshot, battery, and consumption answers to the owner's agent | The agent follows the software version, the update state, and the state of the car | The owner's agent at xAI; the answers hold no coordinates and no VIN, but they hold the drive times and the charge times | Not controlled by the product (xAI) |
| Map resources and requested tiles | Background for one opened drive | OpenFreeMap sees the IP address, requested area, and zoom | Outside the application's control |
| What a development task shows a coding agent: code, logs, and query results, also location, VIN, and signal values when the task needs them | The owner's coding agents build, check, and operate the product | The model provider of the agent: OpenAI, Anthropic, Google, or xAI with Cursor and SpaceX (one company, as the owner states) | Not controlled by the product (the provider) |

- Forbidden data flows: location, VIN, or signal data to any party other
  than Neon and Railway without owner approval. No secret in the repository,
  in an image, or in the browser bundle. Allowed flow: the request to the
  owner's `spot-price` service holds a time range only, with no location
  and no VIN. When the owner opens a drive with a route, the browser may request
  styles, fonts, sprites, and tiles from OpenFreeMap. The requested tile
  area may identify a private place. Route samples, drive times, vehicle
  data, identifiers, and credentials stay out of these requests.
  Allowed flow: the vehicle snapshot, battery, and consumption
  answers go to the owner's agent at xAI through the agent token. They
  hold no coordinates and no VIN; the `LocatedAtHome`, `LocatedAtWork`,
  and `LocatedAtFavorite` flags, the drive times, and the charge times
  are in them.
  Allowed flow: what a development task shows a coding agent goes to the
  model provider of that agent (Coding agents). For Grok and Cursor, the
  provider is xAI with Cursor and SpaceX. This flow can hold location,
  VIN, and signal values.
- Access control (ADR 0024): one owner signs in with a passkey. The
  same page offers approval from a phone via QR and direct sign-in.
  The owner can manage keys and sign out everywhere. A server operator
  can issue a short-lived recovery code for the first key or after loss
  of all keys. No public registration, email recovery, or vehicle action.
  Keep password access only through the owner's real-device trial.
- Agent access (ADR 0020): the owner's agent reads three read-only API
  routes (the vehicle snapshot, battery, and consumption) with a token.
  The token cannot log in, change data, or open another route. The
  server stores only a hash of the token. Agent access is off when the
  hash is not set. The owner replaces the token after a suspected leak.
  The server does not limit the number of agent requests.
- Coding agents (ADR 0021): the owner's coding agents of four model
  providers have the same access: OpenAI (Codex), Anthropic (Claude:
  Opus, Fable), Google (Antigravity, Gemini), and xAI with Cursor and
  SpaceX (Grok, also through Cursor). The owner states that xAI, Cursor,
  and SpaceX are one company. The access covers the
  code, the rules for the handling of secrets, the test database, the
  Railway checks, and production data. What an agent reads goes to the
  provider of its model: code, logs, and query results, also location,
  VIN, and signal values when a task needs them. The same rules apply to
  each agent. An agent never prints or reads a secret file, such as
  `.env*`. An agent loads a URL only in the shell. Access to the
  production database is read-only. No secret goes into a task brief,
  the repository, an image, or a log. A review by a coding agent of
  another provider, in a separate context, counts as the independent
  review of `DOCTRINE.md` → Checks. The repository holds two agent
  contracts: `CLAUDE.md` for Claude Code and `AGENTS.md` for Codex.
- Telemetry and diagnostics: none to external services. Application logs
  must not contain the VIN, location, or signal values.
- The ingest service writes no record to the Railway log.
  `fleet-telemetry` writes a VIN on some error paths; `ingest` replaces
  each VIN-shaped token with `[vin]` before the log line. The Railway log
  of the deployments before the image of ADR 0001 holds records with the
  VIN and the location until Railway removes them.
- Approved deletion policies: none. No raw signal is deleted until the
  derived periods exist. The raw signal retention rule becomes a deletion policy when the owner
  approves it in the web phase.

## Open Questions

Owner decisions:

- Retention period for raw signals. The owner decides it in the web
  phase, with the measured growth. At the planning rate of the 201-field
  vehicle config, the 1 GB of Neon fills in about 17 months (ADR 0018),
  so the decision is due before then. If the measured growth is faster,
  the lead reports it to the owner at once.

Delegated technical choices, recorded as ADRs when significant:

- The interface of the `spot-price` service, and whether it keeps a price
  history. Not checked yet. The lead checks both when the charging view is
  built, and reports to the owner if the history is missing.
