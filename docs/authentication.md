# Authentication and recovery

One installation has one owner. A single passkey is enough. Use your
preferred WebAuthn provider. The reference setup uses 1Password on Mac
and iPhone. The server stores public credentials, never the private key.

| What you need | Action |
| --- | --- |
| First key on an empty installation | [Enroll using Railway SSH](#first-passkey) |
| Sign in on the current device | [Use your passkey](#direct-login) |
| Sign in in a parked Tesla | [Approve from your phone](#qr-login) |
| Add another key, remove a key, or end a session | [Manage access](#manage-access) |
| Lost key or new hostname | [Recover access](#recovery-and-hostname-changes) |
| Give a program read access | [Issue a separate agent token](#agent-token) |

## First passkey

Complete [installation through step 6](installation.md#6-deploy-the-dashboard-and-enroll-the-first-key).
Use a private terminal from the repository root. SSH identifies the
operator to Railway. The passkey identifies the owner to the dashboard.

1. Run `railway link` and select your project, environment, and **web**
   service. If the project is already linked, `railway service link` can
   select another service. Inspect `railway status` and the service in
   `railway ssh config --dry-run`. These commands do not issue codes.
2. Run `mise run reset-passkey`. Keep the 64-character code in your
   terminal. It is valid once for 15 minutes. A new code or a service
   restart invalidates it. Do not copy it into chat, a URL, a log, or CI.
3. On your own HTTPS dashboard, choose **Ota pääsyavain käyttöön** or open
   `/palautus`. Enter a recognizable label in **Avaimen nimi** and the
   code in **Palautuskoodi**. The label does not select a password manager.
4. Choose **Jatka** and **Luo pääsyavain**. Save the key with your
   provider. Then choose **Vahvista uusi pääsyavain** and authenticate
   with that same key.
5. The app returns to `/login`. Choose **Kirjaudu tällä laitteella**
   to start your first session.

Only the final proof registers the key. An interrupted enrollment leaves
the previous credentials usable. On a server outside Railway, run
`telemetry-web-server reset-passkey` as the web service user in the
running web container. The issuer uses a local Unix socket. Production
has no HTTP endpoint for issuing codes.

## Direct login

Open the dashboard or a bookmark. Choose **Kirjaudu tällä laitteella**
and confirm with your passkey provider. The page returns to the bookmark.

If the phone cannot find a synced passkey, check the exact hostname,
the passkey entry in the mobile vault, and the system autofill provider.
Try direct sign-in on the phone to isolate a provider issue from QR
approval. Reopening the browser and password manager may refresh their
state. Keep any working key and session until you know recovery is needed.

## QR login

1. While parked, open your own dashboard bookmark in the car, for
   example `/lataus`. The same flow works in another browser.
2. Scan the displayed QR with the phone camera. On the phone, check the
   website and compare all four digits with the original screen.
3. Choose **Hyväksy kirjautuminen** and authenticate with the passkey.
   Only the browser that requested approval gets a new session. The
   phone can close the confirmation page.

The QR expires after two minutes. Choose **Luo uusi QR-koodi** if needed.
Never approve a QR someone sent you. Matching digits do not prove physical
proximity. Approval gives that browser access to the full driving history.

## Manage access

Open **Turvallisuus** at `/turvallisuus`. To add a key, enter a label
and select **Lisää pääsyavain**. Authorize with a current key, then create
and confirm the new one. You can have up to eight keys. Removing a key
requires a fresh assertion and signs out all devices. The app refuses
to delete the last key here.

Use `/ulos` and **Kirjaudu ulos** to end one session. Choose **Kirjaudu
ulos kaikilta laitteilta** in **Turvallisuus** to end every session,
including the car. A browser session lasts up to 90 days and ends after
30 idle days. A browser may discard its cookies sooner.

## Recovery and hostname changes

**Successful recovery replaces every registered key and closes all
sessions.** If the only key was lost, follow the [first passkey](#first-passkey)
procedure with a new code. Keep access to your hosting account and SSH
independent of the vault you might need to recover.

A normal release with the same hostname and login store keeps your
keys and sessions. For a server move, preserve the login database and
the HTTPS origin. A different hostname changes the WebAuthn relying
party ID. Prepare operator access first, verify the new origin, and
enroll a new key there. Retire the old deployment and its access.
See [ADR 0024](adr/0024-owner-passkeys.md) for what the server checks.

## Agent token

Agent access is off by default. A separate bearer token permits only
`GET /api/v1/snapshot`, `GET /api/v1/battery?range=24h`, and
`GET /api/v1/consumption?range=7d`. The ranges shown are examples. The
token cannot create a session or change data.

**Before sharing a token**, decide who may see drive and charge times
and whether the car was last observed at home, at work, or at a favorite
place. The snapshot includes the latest available `LocatedAtHome`,
`LocatedAtWork`, and `LocatedAtFavorite` readings. They can be stale.
The responses exclude the VIN and coordinates.

On macOS, use a private shell with tracing disabled. Verify that Railway
is linked to your web service. The command below saves the digest in
Railway and copies the token to your clipboard. Keep the token and digest
out of chat, issue trackers, CI, and command arguments.

```sh
(
  set -eu
  result="$(nice -n 19 cargo run --quiet --locked -p telemetry-web-server -- new-agent-token)"
  printf '%s' "${result#*WEB_AGENT_TOKEN_SHA256=}" |
    railway variable set --skip-deploys --stdin WEB_AGENT_TOKEN_SHA256
  printf '%s\n' "$result" | sed -n 's/^agent_token=//p' | tr -d '\n' | pbcopy
)
```

Save the token in the reader's secret store and clear the clipboard.
Deploy the web service with the new setting. Use the
[status-only check](operations/web-release.md#agent-token-status-check)
to verify it privately. Send the bearer header only to your verified web
origin. The [OpenAPI document](../contract/openapi.json) describes the
responses.

Rotate a suspected leak immediately by repeating the steps and deploying.
Remove `WEB_AGENT_TOKEN_SHA256` and redeploy to turn access off. Token
rotation leaves browser sessions alone. A token has no separate rate
limit and repeated reads can keep the database awake.
