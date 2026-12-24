# Contributing to Telemetry

Start with the [product vision](VISION.md), [architecture](docs/architecture.md),
and [project rules](DOCTRINE.md). The [stack](STACK.md) defines commands,
tool versions, and required evidence. The [web profile](docs/stack-web-profile.md)
covers the frontend and API. For a deployment, use
[installation](docs/installation.md) or [maintenance](docs/maintenance.md).

## Development setup

Development works on macOS and Linux. Both need [mise](https://mise.jdx.dev/),
[rustup](https://rustup.rs/), OpenSSL, and a container tool:

- macOS: [Apple container](https://github.com/apple/container) version 1 or later.
- Linux (Debian or Ubuntu): Docker that your user can call without sudo,
  and the commands `nc` and `shasum`.

The test scripts use Apple container when it is installed, else Docker. Review the project tasks before running them.

```sh
mise trust
nice -n 19 mise run setup
nice -n 19 mise run light
```

Setup installs pinned development tools, Rust, npm dependencies, and
Chromium. On Linux, it also installs the system packages of Chromium with
sudo. It checks the container tool and pulls the same PostgreSQL 19 image
used in CI. The regular checks need neither a production connection nor a
Tesla account.

### Cloud machine

An instabox sandbox has the Linux tools above. The commands are the same.
The build output of one worktree takes about 12 GB after `mise run verify`,
so choose a data disk of at least 40 GB for more than one worktree.
`cargo clean` frees the space. In T3 Code, save
`mise trust && nice -n 19 mise run setup` as a project script that runs
when a worktree is created. Each new worktree is then ready to use.

## Commands

| Command | When to run |
| --- | --- |
| `mise run format` | Format Rust and frontend sources |
| `mise run light` | Fast feedback without database tests or the browser suite |
| `mise run lint` | Check Rust, TypeScript, and frontend lint rules |
| `mise run contract` | Regenerate OpenAPI and the API client after a change to an HTTP route or type |
| `mise run sqlx-prepare` | Regenerate SQLx metadata after a query or migration change |
| `mise run sqlx-check` | Compare metadata with the isolated migrated database |
| `mise run build` | Build release binaries and web assets and check bundle size |
| `mise run test` | Run tests, including browser journeys, against an isolated server |
| `mise run verify` | Full local verification when required by the [checks policy](DOCTRINE.md#checks) |
| `mise run test-neon` | Run the two [Neon role tests](#neon-role-tests) |
| `mise run vuln` | Check dependencies and image advisories against the [reviewed exceptions](docs/security/image-advisories.md) |

Use `nice -n 19` for resource-intensive local commands. Commit the
[OpenAPI export](contract/openapi.json) and generated client together.
Commit SQLx metadata in each affected crate's `.sqlx/` directory. Never
edit generated output by hand. The CI image job also verifies both Linux
containers. See [required checks](STACK.md#14-applicability-and-evidence).

## Local web server

The browser tests use the real router over loopback HTTPS with an
in-memory login store. For an interactive session, keep production
connections out of the process and point it at the test scenarios.

```sh
nice -n 19 cargo build --locked -p telemetry-web-server --features test-server
nice -n 19 pnpm run build:web
sh e2e/tls-cert.sh e2e/.tls
(
  unset DATABASE_URL WEB_AGENT_TOKEN_SHA256 SPOT_PRICE_API_KEY
  PORT=4173 WEB_STATIC_DIR=web/dist WEB_TEST_TLS_CERT=e2e/.tls/cert.pem \
    WEB_PUBLIC_ORIGIN=https://localhost:4173 WEB_AUTH_DATABASE_URL=postgresql://unused@localhost/test \
    WEB_TEST_SCENARIO_DIR=e2e/scenarios WEB_TEST_TLS_KEY=e2e/.tls/key.pem \
    target/debug/telemetry-web-server serve-test
)
```

Open `https://localhost:4173` in a local test browser. The generated
certificate is self-signed and expires after two days. Use browser storage
tools to set the cookie `telemetry_test_scenario` to `calendar` at path
`/`, or choose another filename stem in [the scenarios](e2e/scenarios/).
The fake source needs both the directory and this cookie.

Only the loopback test server exposes `POST /test-only/auth/recovery`.
To use the test enrollment screen, request a disposable local code
in a second terminal and follow [the enrollment steps](docs/authentication.md#first-passkey)
at `https://localhost:4173/palautus`. Use a test credential.

```sh
curl -fsS --cacert e2e/.tls/cert.pem -X POST https://localhost:4173/test-only/auth/recovery | jq -r .
```

Do not use the Railway recovery command for a local test. Restarting the
test server clears its state. The [browser journeys](e2e/passkeys.spec.ts)
use a virtual authenticator for unattended checks.

## Neon role tests

Run `mise run test-neon` after changes to `crates/ingest/src/storage/`,
`db/`, `migrations/`, or a TLS crate in `Cargo.lock`, and before an ingest
release. These two tests use real Neon role membership. They are separate
from `verify`.

1. Choose a separate, unprotected, non-default Neon branch named `test`.
   It must have no production data or `raw` schema. Never reset it from
   a production parent. Sign in with the Neon CLI.
2. Copy [config/example.env.test](config/example.env.test) to `.env.test`
   if needed. Set `NEON_PROJECT_ID` and `NEON_TEST_DATABASE_URL` using
   the direct test endpoint as described in [configuration](docs/configuration.md).
3. Run `nice -n 19 mise run test-neon`. Expect both role tests to pass.
   A missing branch or an unexpected connection target stops the run.
   Do not change the guard to accept production.

## Pull requests

- Start from an issue or a direct request. Use a short `feat/`, `fix/`,
  `chore/`, or `docs/` branch. Use [Conventional Commits](https://www.conventionalcommits.org/).
- Record the goal, changes, checks, and any unverified behavior in the
  [PR template](.github/pull_request_template.md). Update affected
  [decisions](docs/adr/README.md) and operating instructions.
- Protect secrets and location data. Use synthetic data for tests.
  Never post a connection string, token, QR value, passkey response,
  location, or VIN. Operator authorization belongs to each installation.
- Follow the [independent review rules](DOCTRINE.md#checks) for sensitive
  changes. Use a merge commit and remove the task branch after merge.
  Changes on a linked branch may deploy one or both services.

[AGENTS.md](AGENTS.md) and [CLAUDE.md](CLAUDE.md) describe the maintainer's
coding-agent workflow. Neither agent software nor any agent permission is
a prerequisite for running Telemetry.
