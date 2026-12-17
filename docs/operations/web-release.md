# Release of the web image

This runbook is for the lead. It releases the image of ADR 0010
(`webapp/Dockerfile`) to the Railway service `telemetry-web`, checks the
release, and recovers from a failed release. STACK.md section 15 holds the
Railway settings in the table "Railway settings of the service
`telemetry-web`". This runbook does not repeat the values of that table;
the deployment test of the server (`crates/server/tests/deployment.rs`)
checks the table against the image and the code.

Rules:

- Do not put a password, a password hash, a session token, an agent
  token or its digest, a database URL, a VIN, a location, or a signal
  value into a PR, an issue, or a commit.
- `railway` commands use the service `telemetry-web` in the environment
  `production` (`-s telemetry-web -e production`). The commands below
  leave out these two flags. Link the intended web service with
  `railway link` and verify the selection with `railway status`. Set
  `WEB_PUBLIC_ORIGIN` to your own HTTPS web origin for local checks.
  Confirm the web service using `railway ssh config --dry-run` before
  making changes. Never use a sample hostname for an authenticated request.
- The web service has no TCP proxy and no `up.railway.app` domain. Its
  only public address is the configured custom domain. The
  Railway edge ends TLS with a Let's Encrypt certificate. The Cloudflare
  record `tesla` is DNS only: a proxied record lets Cloudflare read the
  battery data and the session cookie (STACK.md section 15).
- The web service reads vehicle data as the role `telemetry_web`
  (ADR 0013). It runs no migration. A raw data migration that the web
  needs ships in an ingest release first (`docs/operations/ingest-release.md`).
- A merge to `main` that changes a watch path of the service is a web
  release. A merge that changes `Cargo.lock` or a member `Cargo.toml` is
  also an ingest release (`docs/operations/ingest-release.md`).

## 1. Before the merge

1. Confirm that the PR has all acceptance evidence: the full check
   (`STACK.md` §14: a green `ci` job or one local `mise run verify`),
   green `vuln` and `image-check` jobs of the current PR head, and for a
   hard-line change the PASS of the independent review.
2. If the service does not exist: create the service `telemetry-web` in
   the selected Railway project from the GitHub repository, branch `main`
   (ADR 0004, grant 2). Do not generate a Railway domain. Do not add a
   TCP proxy.
3. Before the first release that reads the database: create the role
   `telemetry_web` on the branch `production`. Use the procedure of
   README.md, "Database roles", and set only `TELEMETRY_WEB_PASSWORD`
   (the web-only run). The script then does not change the password or
   the LOGIN attribute of `telemetry_ingest` and `telemetry_migrator`, so
   the ingest service can still log in. Expected: one JSON line
   `roles_applied`. Run the script once, from a checkout of the head of
   the PR to merge. Then check `pg_roles`: `telemetry_web` has LOGIN, and
   the ingest roles keep their LOGIN. Do not run the first-run case of
   `docs/operations/ingest-release.md`, section 1, step 2 for this release: it
   rotates the ingest passwords. The script is idempotent. Run it again
   without a password variable after a migration that adds a table or a
   column that the web reads, and after a change of the web grants of the
   script (`web_columns`). The snapshot of ADR 0020 needs the grants of
   `bool_value` and `json_value`: run the script without a password
   variable, from a checkout of the head of the PR to merge, before the
   merge. Then check the grants as the role that ran the script:
   `SELECT a.attname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid WHERE n.nspname = 'raw' AND c.relname = 'vehicle_signal' AND a.attnum > 0 AND NOT a.attisdropped AND has_column_privilege('telemetry_web', c.oid, a.attnum, 'SELECT') ORDER BY 1`
   lists `bool_value` and `json_value`, and not `latitude` or `longitude`.
   Do not use `information_schema.column_privileges`: it shows no rows for
   the owner role, because that role does not inherit the grant roles.
4. Set the service variables without a deployment. The values are the
   rows of the table "Railway settings of the service `telemetry-web`"
   whose column "Where the lead sets it" names a variable. Use
   `railway variable set --skip-deploys <NAME>=<value>`. Do not set
   `WEB_STATIC_DIR`: the image sets it, and a service variable replaces
   the image value.
   - The server requires `WEB_PUBLIC_ORIGIN` and `WEB_AUTH_DATABASE_URL`.
     It refuses an invalid setting or an unavailable login store. Check
     variable names only. A deployment needs no owner password or hash.
   - `WEB_AGENT_TOKEN_SHA256` is optional (ADR 0020). The owner sets it
     (README, "Agent token"); the lead does not ask for the token or the
     digest. Without it, agent access is off and every request with an
     `Authorization` header gets 401. A malformed value stops the server
     at the start with the event `invalid_configuration` and the field
     `name` `WEB_AGENT_TOKEN_SHA256`; the healthcheck then fails, and
     Railway keeps the old deployment.
   - `SPOT_PRICE_API_KEY` is optional and secret. Supply it only to
     `telemetry-web` through secret input. Never print it. Confirm the
     account time zone and contract history privately. See README,
     “Home electricity and the next charge”, for optional assumptions.
     Removing the variable and redeploying disables price reads without
     changing stored history.
   - `DATABASE_URL` is a secret:
     `postgresql://telemetry_web:<web password>@<host>/neondb?sslmode=verify-full`,
     with the direct host of the owner URL of step 3, not the `-pooler`
     host. Do not write the value into a document, a PR, or a log. Set it
     from standard input, so that the value does not reach the shell
     history: `railway variable set --skip-deploys --stdin DATABASE_URL`.
   - The release build does not start without `DATABASE_URL`. The log
     has the event `invalid_configuration` with the field `name`
     `DATABASE_URL` and the field `reason` `missing`. The healthcheck
     then fails, and Railway keeps the old deployment.
5. Set the service settings: the rows of the same table whose column
   "Where the lead sets it" names the service settings (the watch paths
   one pattern each line). Apply them without a deployment, as in
   `docs/operations/ingest-release.md`, section 1, step 4.
6. Read the settings back (`railway service` or the Railway MCP tool
   `get-service-config`) and compare each value with the table. For
   `DATABASE_URL`, confirm only that the variable exists. Do not print
   its value.

Order of the steps:

- Steps 3 and 4 come before the merge of the first version that reads
  the database. Without `DATABASE_URL`, the new deployment fails at
  start-up, and Railway keeps the old deployment.
- With `DATABASE_URL`, `GET /api/v1/battery` answers only a request with
  a valid session (the session guard of ADR 0012); without a session it
  answers 401 and reads no database.
- For drive routes, wait for the ingest deployment of migration 2,
  then run step 3 without password variables and verify the function
  grant and column denials as described in [ADR 0022](../adr/0022-drive-positions.md).
  Existing installations reuse this grant for route previews. Check the
  privilege metadata without reapplying grants on a web-only release.
- The grants of step 3 come before the merge of a version that reads a
  newly granted column. Without them, the new read fails with a privilege
  error: 500 `internal_error`, never an empty answer. The battery and
  consumption APIs do not read the new columns.
- `db/roles.sql` is an input of the ingest image (watch path `/db/**`).
  A merge that changes it also releases ingest
  (`docs/operations/ingest-release.md`). The ingest service reads no web grant.
- The custom domain stays attached during a release. Do not remove it
  and do not proxy its record at Cloudflare (STACK.md section 15).

## Owner login

Use one web instance with zero overlap. The app loads public keys and
session digests once on startup. A new process drops unfinished requests.
The operator runs the isolated migration before setting the new URL.
This leaves the old web release and the raw schema compatible throughout.

1. With the reviewed version, use the direct owner connection to the
   selected Neon branch. Confirm the project, branch, and role before
   proceeding. On first installation only, generate a random application
   password as below. On later migrations omit it to preserve the login.
   Run this in a private shell without tracing or command echo of values.

   ```sh
   export OWNER_DATABASE_URL="$(neon connection-string production \
     --project-id "${NEON_PROJECT_ID:?select the Neon project}" --role-name neondb_owner \
     --database-name neondb --ssl verify-full)"
   export TELEMETRY_AUTH_PASSWORD="$(openssl rand -hex 32)"
   nice -n 19 mise run setup-passkeys
   ```

2. Check that the isolated role cannot use `raw`, that the telemetry
   roles cannot use `telemetry_auth`, and that the authentication role
   can read and update the owner row and manage its sessions. It must
   lack DDL and migration access. Keep the existing web `DATABASE_URL`.
   Use the same direct endpoint for the new role. On first install,
   after a successful setup, pipe the new URL directly into Railway.

   ```sh
   printf 'postgresql://telemetry_auth:%s@%s' "$TELEMETRY_AUTH_PASSWORD" "${OWNER_DATABASE_URL##*@}" | \
     railway variable set --skip-deploys --stdin WEB_AUTH_DATABASE_URL
   unset OWNER_DATABASE_URL TELEMETRY_AUTH_PASSWORD
   ```

3. Release the web image. Confirm health, unauthenticated denials, and
   the absence of a code issuer on HTTP. On first installation the owner
   runs [first enrollment](../../README.md#owner-passkeys) privately. One
   1Password key suffices for direct sign-in and phone approval of a QR
   from the parked car. Confirm the comparison number and bookmark.
4. Keep credentials and sessions across routine releases. Operator
   recovery replaces every key and revokes all sessions, so never use
   recovery as a release check. Verify recovery with the isolated tests.
   Never store a passkey, recovery code, browser token, or service secret
   in release evidence.

## 2. The merge

Merge the PR with a merge commit. Watch the deployment:

| Phase       | Command                                | Expected                                                                                                                                             |
| ----------- | -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| Build       | `railway logs --build <deployment id>` | The `apt-get upgrade` step runs (not `CACHED`) and lists the installed versions. A `CACHED` step means that the variable `NO_CACHE` of the table is missing or wrong: set it and build again (STACK.md section 15, "Build cache"). `pnpm run build:web` and `cargo build --release --locked -p telemetry-web-server` end without error. |
| Healthcheck | Railway deployment view                | The healthcheck on `/health` passes; the status is `SUCCESS`.                                                                                        |
| Start       | `railway logs <deployment id>`         | One JSON line `listening` with the port. The version is the value of `/health` (section 3).                                                         |

If the healthcheck fails, Railway keeps the old deployment. The first
deployment has no old deployment: the service then has no running
deployment, which affects no other service. Read the deploy log, fix the
cause in a new PR, and merge again.

## 3. Post-release checks

Check the resolver before and after each release, and on a change of
service variables or DNS settings. Follow the [shared check](../security/image-advisories.md#resolver-settings)
for `telemetry-web`.

Record each result in the PR. A check that cannot run yet is "pending"
with its reason.

| Check                  | Command                                                                                     | Expected                                                                                                     |
| ---------------------- | ------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| Deployed revision      | `railway ssh -- sh -c 'echo $RAILWAY_GIT_COMMIT_SHA'`, or the deployment view               | The merge commit SHA.                                                                                        |
| Health and version     | `curl -s ${WEB_PUBLIC_ORIGIN:?}/health`                                                | `200` and `{"status":"ok","version":"<merge commit SHA>"}`.                                                  |
| User of the process    | `railway ssh -- grep -e ^Uid -e ^Gid /proc/1/status /proc/[0-9]*/status`                    | The server process has `Uid` and `Gid` 10001.                                                                |
| No secret in the log   | `railway logs --since 1h`                                                                   | No line holds a variable value, a password, a hash, a cookie, an agent token, a price, or a price service key. Record only the count of such lines. |
| API without a session  | `curl -s -i ${WEB_PUBLIC_ORIGIN:?}/api/v1/session`                                     | `401` and a problem with the code `unauthenticated`. No database query runs.                                 |
| Password login retired | Same-origin JSON `POST /api/v1/session` with `{}` | `405 method_not_allowed` and no session cookie. A configured owner can use a local passkey or QR approval. |
| Battery API without a session | `curl -s -i ${WEB_PUBLIC_ORIGIN:?}/api/v1/battery`                              | `401` and a problem with the code `unauthenticated`. The session guard answers before the battery handler, so no database query runs. |
| Snapshot API without a session | `curl -s -i ${WEB_PUBLIC_ORIGIN:?}/api/v1/snapshot`                            | `401` and a problem with the code `unauthenticated`. No database query runs.                                 |
| Wrong agent token      | `curl -s -i -H "Authorization: Bearer $(printf '0%.0s' $(seq 64))" ${WEB_PUBLIC_ORIGIN:?}/api/v1/snapshot` | `401` and a problem with the code `unauthenticated`. The log has one `request_refused` line with the reason `agent_token`, or `agent_off` when the owner has not set the variable. |
| Agent token (owner)    | The owner runs the [status-only token check](#agent-token-status-check) below. | `200` for the snapshot and `401` for the session route. The log has one `agent_request` line. Pending until the owner sets the variable and reports the result. |
| Back-forward cache (owner) | After the login, the owner opens another site in the same tab, logs out in a second tab, and goes Back in the first tab | The login page, not the earlier data (the `pageshow` reload of ADR 0012, decision 14; no browser test covers this path). |
| Login (owner)          | The owner opens `${WEB_PUBLIC_ORIGIN:?}/`, logs in, opens a drive from Auto, returns, selects the battery gauge, and signs out at `/ulos` | The login page, Auto after login, the selected drive, the battery history, and the login page after logout. The log has one `login_succeeded` and one `logout` line. The release verification stays pending until the owner reports the result. |
| Dashboard bookmarks | Request `/auto`, `/ajot`, `/parkissa`, `/energia`, and `/lataus` without credentials | All return the SPA shell with the deployed revision and no vehicle data. The session check protects each view. |
| Dashboard API | Request `GET /api/v1/activity` and same-origin `POST /api/v1/drive/previews` with `{}` without a cookie | Both return `401 unauthenticated` before parameter validation. |
| Public checks          | `curl -sI ${WEB_PUBLIC_ORIGIN:?}/` and `curl -sI ${WEB_PUBLIC_ORIGIN:?}/assets/missing.js` | A valid TLS certificate, `200` with `content-type: text/html` for `/`, the security headers of ADR 0010 (with HSTS and the CSP), and `404` for the missing asset. |
| Battery API read time  | Section 4                                                                                   | The read times are in the budgets of STACK.md section 4.                                                     |

### Agent token status check

Run this only if agent access is enabled. In a private shell with tracing
off, confirm that `WEB_PUBLIC_ORIGIN` is your own HTTPS web origin and
supply `AGENT_TOKEN` from your secret manager. Run the following block
without changing the output options. It sends the header over stdin and
discards both response bodies. The expected output is `200` followed by
`401`. Record only the two status codes.

```sh
(
  set -eu
  : "${WEB_PUBLIC_ORIGIN:?select your HTTPS web origin}"
  : "${AGENT_TOKEN:?set the agent token privately}"
  for route in /api/v1/snapshot /api/v1/session; do
    printf 'Authorization: Bearer %s\n' "$AGENT_TOKEN" |
      curl -q --proto '=https' -sS -H @- -o /dev/null -w '%{http_code}\n' \
        "$WEB_PUBLIC_ORIGIN$route"
  done
)
```

## 4. Battery API read time

This check is the evidence for the row "Battery API, cold Neon" of
STACK.md section 4. Run it after each release that changes the battery
read, and after a change of the Railway region or the Neon region.

Privacy rules of the measurement:

- Use only the request log lines of the server and the HTTP status. A
  request log line holds the fields `method`, `route` (the route
  template), `status`, and `latency_ms`.
- Never record a response body, a signal value, a VIN, or a location.
- The record of the measurement holds only the range key, the status,
  and the times.

Who and when: the owner runs the measurement, because only the owner
can log in with the passkey. The lead prepares the commands and
records the result.

In the authenticated browser, open the battery view and select the range.
Keep the session cookie in the browser.

Read the server times with `railway logs --since 1h`. Select the lines
with the route `/api/v1/battery` and read `status` and `latency_ms`.

Cold read:

1. Wait until the Neon production compute is suspended. The Neon console
   shows the compute as idle and suspended. The car must be asleep, so
   that the ingest service does not wake the compute.
2. Make one request with the range key `30d`.
3. The pass condition is a status of `200` and a time of at most 8 s.
   Use the `time_total` of `curl` if available, else `latency_ms`.

When a check fails:

1. Record the range keys, the statuses, and the times in the release PR
   or in an issue. Do not record a value of the data.
2. Report the result to the owner.
3. Keep the service running. The read stays correct; only the time is
   longer than the budget.
4. The next step is fewer round trips (ADR 0013), not an
   index.

## 5. Recovery

Use a rollback in the Railway deployment view. Railway restores the image
and the custom variables of the selected deployment
(<https://docs.railway.com/deployments/deployment-actions>). The web
process runs no migration. Keep the isolated login schema
intact. Choose a passkey-capable deployment with no password variable.
A rollback must never re-enable a retired credential. If login data was lost or restored from a backup,
use operator recovery before resuming use. After a rollback, compare the variables and the settings with
STACK.md section 15 and repeat steps 4 to 6 of section 1 before the next
merge.

- **To an image that does not read the database.** Roll back.
  `DATABASE_URL` can stay: that image ignores the variable.
- **To stop all database reads.** Remove the variable `DATABASE_URL`.
  The next deployment then fails at start-up, and the old deployment
  keeps running. The running deployment keeps the variable in its
  process, so it continues to read. To stop its reads at once, use the
  next item, or roll back to an image that does not read the database.
- **To stop all web reads at once, without a deployment.** Run
  `ALTER ROLE telemetry_web NOLOGIN` as the owner role `neondb_owner` on
  the branch `production`, for example in the Neon SQL Editor. The
  server opens one connection for each request, so each later request
  fails at the connect and answers a problem, never data. Expected: 500
  `internal_error`, because PostgreSQL refuses the login with an
  SQLSTATE of class 28. A read that runs already ends with its
  transaction. The ingest roles do not change. To undo it, run
  `ALTER ROLE telemetry_web LOGIN`, or run the web-only procedure of
  section 1, step 3, which also sets a new password.
- **The role `telemetry_web`.** The role stays after a rollback. It can
  only read, so it does no harm. Only a decision of the lead removes it.

A failed web release does not affect the ingest service: the services
have separate images, deployments, and watch paths. The ingest service
keeps the vehicle connection.
