# Install Telemetry

Start with an empty database and two services you control. The steps
assume a Mac, [Railway](https://railway.com/), Neon PostgreSQL 19, and
Cloudflare DNS. Use your own project, domains, and credentials throughout.
If your installation already has data or a passkey, follow
[Maintenance](maintenance.md) instead. Repeating initial setup can rotate
working database passwords.

## 1. Prepare the accounts and tools

- Check [Tesla's prerequisites](https://developer.tesla.com/docs/fleet-api/fleet-telemetry).
  You need a compatible vehicle, a developer application registered in the
  correct region, its public key hosted on the application domain, and
  the matching virtual key paired with your car. Keep the application
  private key on the operator computer.
- Check [Fleet API billing](https://developer.tesla.com/docs/fleet-api/billing-and-limits)
  and your hosting plans. Allow for other applications sharing the same
  Tesla account. Review the [field set and usage model](telemetry-usage-estimate.md)
  before you enable collection.
- Install Git, [mise](https://mise.jdx.dev/), [rustup](https://rustup.rs/),
  OpenSSL, the [Railway CLI](https://docs.railway.com/cli), and the
  [Neon CLI](https://neon.com/docs/reference/neon-cli). Register your
  public SSH key with Railway. The private key stays local.
- Fork the repository if you want to control which commits reach your
  services. Clone your chosen repository and run the commands below from
  its root. Review the mise tasks before trusting them.

```sh
mise trust
mise install node jq
rustup toolchain install
railway login
neon login
```

Apple's local PostgreSQL container and Chromium are development tools.
You can deploy without the full [contributor setup](../CONTRIBUTING.md).

## 2. Create the infrastructure

1. In Neon, create a PostgreSQL 19 project with an empty production
   branch, the database `neondb`, and the owner role `neondb_owner`.
   If you plan to run the Neon role tests, also create an empty branch
   called `test` **before** adding production data or schemas. Keep it
   separate from the default branch. Never copy vehicle data into it.
2. In your Railway project and chosen environment, prepare two services
   from the same GitHub repository. The examples call them `telemetry`
   and `telemetry-web`. Keep the repository root as the build context.
   Configure the services before deploying. A service with missing
   variables will fail its startup checks.
3. Apply the [ingest settings](../STACK.md#railway-settings-of-the-service-telemetry)
   and [web settings](../STACK.md#railway-settings-of-the-service-telemetry-web).
   Use the separate Dockerfile paths and watch patterns. Only ingest has a
   pre-deploy migration. Set the healthcheck to `/health` on each service.
4. Give ingest a [TCP proxy](https://docs.railway.com/networking/tcp-proxy)
   to port `4443`. Point your receiver DNS name at the proxy with a DNS-only
   CNAME. Save the **external** port for the car.
5. Give the web service a separate custom HTTPS domain. Follow Railway's
   DNS verification instructions. Keep it DNS-only, use one web replica,
   and wait for its TLS certificate. The web service needs no TCP proxy.

**Check.** The receiver and web service have different DNS names. The
receiver's TLS connection goes all the way to the container. Railway ends
HTTPS for the web service. Your Tesla application may use a third domain
for the public key.

## 3. Select the deployment and set local values

Run [Railway link](https://docs.railway.com/cli/link) and select the web
service. Keep that selection for passkey recovery. In a private terminal
with tracing off, enter the identifiers for this installation. The values
below are examples. Substitute the actual values before proceeding.

```sh
railway link
railway status
export NEON_PROJECT_ID='your-neon-project-id'
export NEON_BRANCH='production'
export INGEST_SERVICE='telemetry'
export WEB_SERVICE='telemetry-web'
export WEB_PUBLIC_ORIGIN='https://tesla.example.com'
```

Verify the displayed project and environment. Use the final web origin,
with no trailing slash, path, or explicit default port. The account's
passkey is bound to this hostname.

Copy the [local settings template](../config/example.env) to `.env`
only if you have no existing file. Otherwise add the missing keys.
Set your receiver hostname, external port, and trusted public CA file.
Use the [configuration reference](configuration.md) for all settings.

```sh
cp -n config/example.env .env
```

Issue a certificate and private key for the receiver hostname. The
included public CA is for [Cloudflare Origin CA ECC](https://developers.cloudflare.com/ssl/origin-configuration/origin-ca/).
For another issuer, provide its matching public CA chain. Keep the
receiver private key separate from the Tesla application key.

## 4. Set up a fresh database and service credentials

Use the same private terminal. Check the Neon project and branch in the
console first. The following **first-install block** creates the role
passwords, initializes the separate login schema, and pipes the four
service connections to Railway. Run it once on the selected empty branch.
A failure can leave a partly configured installation. Stop and inspect
the failed step before repeating any password change.

```sh
(
  set -eu
  : "${INGEST_SERVICE:?choose the receiver service}"
  : "${WEB_SERVICE:?choose the dashboard service}"
  test "$INGEST_SERVICE" != "$WEB_SERVICE"
  OWNER_DATABASE_URL="$(neon connection-string "${NEON_BRANCH:?}" \
    --project-id "${NEON_PROJECT_ID:?}" --role-name neondb_owner \
    --database-name neondb --ssl verify-full)"
  : "${OWNER_DATABASE_URL:?missing owner connection}"
  export OWNER_DATABASE_URL
  TELEMETRY_INGEST_PASSWORD="$(openssl rand -hex 32)"
  TELEMETRY_MIGRATOR_PASSWORD="$(openssl rand -hex 32)"
  TELEMETRY_WEB_PASSWORD="$(openssl rand -hex 32)"
  TELEMETRY_AUTH_PASSWORD="$(openssl rand -hex 32)"
  export TELEMETRY_INGEST_PASSWORD TELEMETRY_MIGRATOR_PASSWORD
  export TELEMETRY_WEB_PASSWORD TELEMETRY_AUTH_PASSWORD

  nice -n 19 cargo run --locked -p ingest --example setup_roles
  nice -n 19 mise run setup-passkeys

  target="${OWNER_DATABASE_URL##*@}"
  set_telemetry_connection() {
    printf 'postgresql://%s:%s@%s' "$3" "$4" "$target" |
      railway variable set --service "$1" --skip-deploys --stdin "$2"
  }
  set_telemetry_connection "$INGEST_SERVICE" DATABASE_URL telemetry_ingest "$TELEMETRY_INGEST_PASSWORD"
  set_telemetry_connection "$INGEST_SERVICE" MIGRATION_DATABASE_URL telemetry_migrator "$TELEMETRY_MIGRATOR_PASSWORD"
  set_telemetry_connection "$WEB_SERVICE" DATABASE_URL telemetry_web "$TELEMETRY_WEB_PASSWORD"
  set_telemetry_connection "$WEB_SERVICE" WEB_AUTH_DATABASE_URL telemetry_auth "$TELEMETRY_AUTH_PASSWORD"
)
```

**Check.** The role command reports `roles_applied`, the login setup
exits successfully, and Railway lists the two connection names on each
service. The two `DATABASE_URL` values use different roles. Neither
service receives the owner connection. See [database privileges](configuration.md#database-roles)
for how access is separated.

## 5. Deploy ingest first

Set the [required variables](configuration.md#ingest-service) and supply
the two TLS files privately. These are sample paths. Use your own files.

```sh
railway variable set --service "${INGEST_SERVICE:?}" --skip-deploys --stdin TLS_CERT < secrets/tls.crt
railway variable set --service "${INGEST_SERVICE:?}" --skip-deploys --stdin TLS_KEY < secrets/tls.key
```

Deploy the selected revision. Wait for the pre-deploy command
`/usr/local/bin/ingest migrate` and Railway's `SUCCESS` status. Check the
receiver's certificate against its CA and confirm `database_check_passed`
and `gate_opened` in the logs. See the [ingest checks](operations/ingest-release.md#31-at-once).

**Grant web reads after the tables exist.** Run the
[grant refresh](maintenance.md#refresh-database-grants) now, without any
new passwords. The first role setup could not grant reads on tables
that did not exist yet. Confirm the [route function and column checks](adr/0022-drive-positions.md)
before proceeding.

## 6. Deploy the dashboard and enroll the first key

Set the [web variables](configuration.md#web-service), including the
verified HTTPS origin, before deploying the web service.

```sh
railway variable set --service "${WEB_SERVICE:?}" --skip-deploys "WEB_PUBLIC_ORIGIN=${WEB_PUBLIC_ORIGIN:?}"
```

Deploy the same revision as ingest. Once Railway reports `SUCCESS`,
run these two checks from your operator computer.

```sh
curl -fsS "${WEB_PUBLIC_ORIGIN:?}/health"
curl -sS -o /dev/null -w '%{http_code}\n' "${WEB_PUBLIC_ORIGIN:?}/api/v1/session"
```

Expect the correct revision and HTTP 401 without a session. Follow
[first passkey](authentication.md#first-passkey) on your own domain.
Confirm direct login and approval by QR. An empty dashboard is normal
until the first vehicle records arrive.

## 7. Connect the vehicle

Follow [vehicle configuration](operations/vehicle-configuration.md).
Generate and inspect the local payload, sign it through Tesla's proxy,
then check synchronization. Confirm that the receiver writes new records
while the vehicle is awake. The dashboard can trail the car by 15 minutes.

If you want electricity costs, follow [Spot Price setup](configuration.md#spot-price).
For a separate reader, see [agent access](authentication.md#agent-token).
Neither is required for collection or sign-in.
