# Telemetry

A self-hosted Tesla telemetry application designed for one owner and one
vehicle per installation.

Explore where the battery energy went on a drive, how much the car used
while parked, and what the next home charge could cost. The car streams
observations through [Tesla Fleet Telemetry](https://developer.tesla.com/docs/fleet-api/fleet-telemetry).
You control the receiver, database, and dashboard. The application sends
no driving or charging commands.

<img src="web/src/ohjaamo/assets/STUD_3QTR.png" alt="White Model Y Juniper shown in the dashboard" width="460">

[Install Telemetry](docs/installation.md) · [Sign in or recover access](docs/authentication.md) · [Use the dashboard](docs/usage.md)

## What you can see

The dashboard uses Finnish labels, metric units, euros, and Helsinki time.
It shows the same white Model Y illustration for every installation.
The reference vehicle is a Model Y Juniper. Available readings depend on
your car and its firmware.

| Page | Bookmark | What it shows |
| --- | --- | --- |
| Auto | `/auto` | Latest readings, recent drives, and battery history |
| Ajot | `/ajot` | Drive archive, routes, efficiency, and assisted driving |
| Parkissa | `/parkissa` | Stops, idle use, and charging sessions |
| Energia | `/energia` | Energy use, efficiency trends, and home charging costs |
| Lataus | `/lataus` | Charging estimates before the next 07:00 in Helsinki |

Bookmark `/lataus` in the parked car. Scan the login QR with your phone,
compare the four digits on the two screens, and approve with your passkey.
The car returns to the bookmark.

## Before you install

- You need a compatible Tesla, a Tesla developer application, and its
  virtual key paired with the car.
- The [installation guide](docs/installation.md) uses two Railway
  services, Neon PostgreSQL 19, and DNS you control. The receiver needs
  raw TCP and its own TLS certificate. The dashboard needs an HTTPS origin.
- Budget for hosting, database storage, and Tesla usage. The
  [usage estimate](docs/telemetry-usage-estimate.md) explains the 202
  selected signals and how to measure their cost. Check your own limits
  before enabling the stream.
- Decide who can access your server and backups. The database holds your
  VIN and location history. The [privacy model](VISION.md#persistence-and-privacy-posture)
  also covers external map requests and optional integrations.

## First sign-in

Follow [installation](docs/installation.md) through the web deployment.
Register your SSH key with Railway. In the project directory, select your
project, environment, and **web service**.

```sh
railway link
railway status
railway ssh config --dry-run
```

Confirm the web service in the preview. Run the following command in a
private terminal.

```sh
mise run reset-passkey
```

Open `/palautus` on your own dashboard within 15 minutes. Enter the code
and a label, create the passkey, then choose **Vahvista uusi pääsyavain**.
One passkey is enough. [Full instructions](docs/authentication.md#first-passkey)

**Recovery replaces every existing key and signs out every device when
you confirm the new key.** Skip recovery on routine updates. Use
`/turvallisuus` to add a key while keeping the current one.

## Optional integrations

[Spot Price](https://spot.calmdonut.com/) supplies electricity prices for
your contract. Create your own account, configure your tariff history,
and add its API key to the web service. You can use Telemetry without it.
A separate [read-only token](docs/authentication.md#agent-token) lets an
agent read three API routes without a browser session.

## Documentation

| I want to… | Start here |
| --- | --- |
| Set up a new installation | [Installation](docs/installation.md) |
| Look up a setting or its scope | [Configuration](docs/configuration.md) |
| Add a passkey, use QR, or regain access | [Authentication](docs/authentication.md) |
| Understand the readings and calculations | [Dashboard guide](docs/usage.md) |
| Update, back up, restore, or troubleshoot | [Maintenance](docs/maintenance.md) |
| Change the signals or receiver | [Vehicle configuration](docs/operations/vehicle-configuration.md) |
| Release one service | [Ingest](docs/operations/ingest-release.md) or [Web](docs/operations/web-release.md) |
| Understand the design | [Architecture](docs/architecture.md) and [decisions](docs/adr/README.md) |
| Develop and run the checks | [Contributing](CONTRIBUTING.md) |

## License

The project's original code and documentation use the [MIT License](LICENSE).
Third-party material retains its own terms. See the [Tesla vehicle renders and
sources](web/src/ohjaamo/assets/sources.txt), the [protobuf license](crates/ingest/proto/LICENSE),
and the font licenses for [DM Sans](web/src/ohjaamo/assets/dm-license.txt)
and [Space Grotesk](web/src/ohjaamo/assets/space-license.txt).
Tesla owns the vehicle renders. The MIT grant does not cover them.
