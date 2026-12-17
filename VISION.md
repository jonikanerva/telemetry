# Product Vision

> A change of this file needs the owner's approval.
> This file owns product direction, not technology.

## Vision

A self-hosted Tesla telemetry application designed for one owner and one
vehicle per installation.

The owner understands how their Tesla uses energy over time. The car's own
telemetry becomes a private history that the owner can explore.

## Goal

Collect the telemetry of one vehicle continuously. Turn it into a history of
drives, charging sessions, and parked periods. Show that history as charts.
A live dashboard while the car is awake is optional.

## Audience and environment

Each owner runs a private installation and chooses their infrastructure,
domains, and credentials without changing tracked files. The reference
installation uses Railway, Neon, and Cloudflare. The [installation guide](docs/installation.md)
and [configuration reference](docs/configuration.md) cover the setup.

The dashboard is in Finnish and uses Helsinki time, metric units, and
euros. It uses a white Model Y Juniper illustration. The owner can use a
laptop or phone and check a charging estimate in the parked car.

The vehicle sends data only while awake and online. Each owner selects a
budget and billing limit after accounting for all users of their Tesla
application. A billing suspension can remove the vehicle configuration.
Review [the usage model](docs/telemetry-usage-estimate.md) before enabling
the stream.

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
- **Stay inside the agreed budget.** Base the field selection, write
  cadence, and data retention on the installation's Tesla, Neon, and
  Railway allowances. Obtain owner approval before adding costs.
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
   in Helsinki. The touch slider changes the estimate only.
   The vehicle keeps its own charge limit.

Owners can opt into [Spot Price](https://spot.calmdonut.com/) with
their own account. The cost of a home charge uses the energy in each
measured interval and the historical total price for that interval,
including the contract margin, transfer, and taxes. Keep unknown prices
unknown. Do not query Tesla charging history for this feature.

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
- No dependency on a home automation system.
- One owner and one vehicle per installation. No multi-user accounts,
  public registration, shared fleet, or centrally hosted service.
- No new paid infrastructure and no new external provider without owner
  approval.

Signs of drift: a feature that needs the `vehicle_cmds` scope, a second user
in the same installation,
a public URL without access control, or a monthly cost beyond the agreed
Tesla budget.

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
- Tesla usage stays within the owner's agreed budget. Database and
  hosting usage stay within the selected plans.
- The car sleeps as it did before telemetry was enabled.

## Persistence and Privacy Posture

| Data or capability               | Purpose                               | Storage or recipient                  | Retention or expiry                           |
| -------------------------------- | ------------------------------------- | ------------------------------------- | --------------------------------------------- |
| Raw signals: location, charge, energy, driving, charging, and climate values; lock, door, window, seat, Sentry Mode, guest mode, and valet mode states; the number of paired keys; navigation time and distance to the destination (not the destination); the software version; the vehicle name; the `LocatedAtHome`, `LocatedAtWork`, `LocatedAtFavorite`, and `HomelinkNearby` flags; the `HomelinkDeviceCount` | Source for periods and charts         | Neon Postgres                         | No deletion until the derived periods exist; the owner sets the period in the web phase |
| Drives, charges, parked periods  | Long-term history                     | Neon Postgres                         | No expiry                                     |
| Vehicle identification number    | Identifies the data source            | Neon Postgres                         | No expiry                                     |
| Tesla application private key    | Signs the vehicle telemetry config    | Owner's computer only                 | Kept while the product is in use              |
| Ingest TLS certificate and key   | Server identity for the vehicle       | Railway service variables             | Until the certificate or trust chain is replaced or expires  |
| Tesla OAuth access token         | Sends the telemetry config to Tesla   | Owner's computer only, `.env`         | About 8 hours                                 |
| Database credentials of `telemetry_ingest` and `telemetry_migrator` | Let the ingest service write records and apply migrations | Railway service variables | Kept while the product is in use; rotate after a suspected leak |
| Operational records (`raw.ingest_event`): starts, stops, gate changes, child exits, drops, shortfalls | Make gaps and restarts visible | Neon Postgres | No expiry |
| Owner passkeys | Let the owner use a passkey on this device or approve a QR request on a phone | Private key in the owner’s passkey provider. Public credentials and labels in Neon | Until removal or owner recovery |
| Login sessions | Keep the owner signed in across web releases | Secure browser cookie. Session digests, deadlines, and a cookie authentication key in Neon | Up to 90 days, 30 days idle, or earlier revocation |
| Login and recovery requests | Bind a new login to the requesting browser and allow operator recovery | Volatile web process memory, short-lived QR claim cookie, and operator code digest | Two minutes for login, 15 minutes for recovery. A restart clears pending requests |
| Authentication database credential | Limit access to the private login store | Web service variables | Until rotation |
| Price queries | Optional charging costs and estimates | Spot Price receives requested dates, durations, deadlines, and its own API key | Subject to the chosen account's terms |
| Agent token | Optional access for an owner-selected reader | The reader stores the token. The web service stores the SHA-256 digest. | Until rotation or removal |
| Snapshot, battery, and consumption results | Optional reader access to three routes | The reader can see drive and charge times and the last reported home, work, and favorite-place flags. The responses exclude coordinates and VIN. | Controlled by the owner and reader |
| Map resources and tiles | Background of an opened drive | OpenFreeMap receives the IP address, requested area, and zoom | Controlled by the provider |
| Development records | Support authorized work | An approved coding provider may receive the content shown to its model | Controlled by that provider |

Keep installation settings in the owner's environment. Keep
private data and credentials out of version control, images, browser
bundles, issue reports, and CI. The operator selects their services.
Only approved data flows may leave the installation.

- The configured storage and hosting providers handle the private data.
  Additional recipients require owner authorization. An opened route
  can reveal an approximate area through tile requests. Keep vehicle
  identifiers, recorded coordinates, measurement series, and credentials
  out of those requests.
- Only a configured Spot Price account receives price requests. The
  service can infer charging dates and requested durations. It receives
  no VIN, location, or vehicle measurements.
- The reader can learn when the owner travels and charges. The snapshot
  includes the latest available `LocatedAtHome`, `LocatedAtWork`, and
  `LocatedAtFavorite` readings. They can reveal whether the car was last
  observed at home, at work, or at a favorite place. The three responses
  exclude the VIN and coordinates.
- Access control (ADR 0024): one owner signs in with a passkey. The
  same page offers approval from a phone via QR and direct sign-in.
  The owner can manage keys and sign out everywhere. A server operator
  can issue a short-lived recovery code for the first key or after loss
  of all keys. No public registration, email recovery, or vehicle action.
  One passkey is sufficient. There is no password login.
- Agent access (ADR 0020): the owner's agent reads three read-only API
  routes (the vehicle snapshot, battery, and consumption) with a token.
  The token cannot log in, change data, or open another route. The
  server stores only a hash of the token. Agent access is off when the
  hash is not set. The owner replaces the token after a suspected leak.
  The server does not limit the number of agent requests.
- Coding agents require the installation owner's permission for the
  intended environment, scope, and data recipient. An agent's model
  provider receives whatever the task exposes to the model. This may
  include logs or query results. Grant no production access based on a
  clone or a historical decision. Agents never print or read a secret
  file, including `.env*`. An agent loads a URL only in the shell.
  Production database access is read-only. Never put secrets in a
  task brief, a repository, an image, or a log. The repository's
  [Codex](AGENTS.md) and [Claude Code](CLAUDE.md) contracts specify how
  maintainers coordinate work and independent review.
- Telemetry and diagnostics: none to external services. Application logs
  must not contain the VIN, location, or signal values.
- The ingestion service redacts VIN-shaped values from child process
  diagnostics and keeps vehicle records out of the service logs.
- The owner has authorized no automatic deletion of raw history.

## Open Questions

Choose a retention policy for the installation before measured growth
reaches the storage limit. Protect history that cannot be collected
again. See the [storage model](docs/telemetry-usage-estimate.md#storage).
