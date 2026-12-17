# ADR 0024. Owner passkeys and approval from a second browser

Accepted by the owner on 16 December 2026. Supersedes the password-only
decision in ADR 0003 and the session storage, deadlines, public route list,
and restart behaviour in ADR 0012. ADR 0020 still isolates the agent.

## Decision

One owner has up to eight labelled credentials for the configured web host.
Use the exact HTTPS origin from `WEB_PUBLIC_ORIGIN`. One passkey in
1Password is sufficient. Additional keys are optional. Passki verifies
registration and assertion with mandatory user verification. Require
discoverable credentials. Public login never lists credential IDs.
Check the returned owner handle, credential, signature, and counter.
The server stores the public records, never the owner's private keys.

One login page offers local WebAuthn and a QR code. The car need only
display an SVG, accept a secure cookie, and make same-origin requests.
Native hybrid WebAuthn would add Bluetooth proximity checks, but support
in the car is unconfirmed. Keep the requested page in the initiating tab.
The phone approves only the request identified by the QR fragment. The
server issues a fresh session only to the browser with the matching
two-minute `__Host-telemetry_pair` cookie. Phone approval never logs
the phone in. No redirect, cookie, or vehicle data goes in the QR.

## Threats and limits

- **Substituted QR.** Show the same four digits on both devices. Require
  the owner to check the display and explicitly authorize with a fresh
  passkey assertion. A link preview, scan, or number cannot approve.
  This cannot prove proximity. A person tricked into approving a relayed
  request can still grant a session. Only scan the real site opened
  directly in front of you. See [RFC 10027](https://www.rfc-editor.org/rfc/rfc10027.html)
  and [RFC 8628 §3.3.1](https://www.rfc-editor.org/rfc/rfc8628.html#section-3.3.1).
- **Replay and session fixation.** Keep server challenges in memory for
  two minutes and consume on first answer. Separate login, approval, key
  changes, and recovery. Each approval and redemption works once. Limit
  the pending lists to 32 each and rate-limit new flows. Restart drops
  all pending work. A global throttle can temporarily deny owner access.
- **Stolen browser session.** Require a fresh assertion bound to that
  session and operation for changes. Verify possession of the new key
  before publishing it. Refuse last-key deletion. Removal, recovery,
  and sign-out everywhere invalidate sessions and outstanding assertions.
  The original cookie protections, origin check, logout confirmation,
  and private route default remain. Any person using an unlocked browser
  with a live session can see the location history.
- **Loss of every key.** An operator with shell access to this deployment
  runs `reset-passkey`. On Railway the CLI uses the linked project,
  environment, and web service. A local Unix socket (0600, service UID or root)
  accepts only the digest of a random 256-bit code. No HTTP route issues
  codes. At most one code is live for 15 minutes. A restart or a new code
  cancels it. Only a verified new key consumes it and replaces all keys
  and sessions together. A failed commit may require a new code. A
  compromised operator can replace the keys. Protect Railway access
  separately from the passkey vault.
- **Disclosure.** Keep codes, credential bodies, cookies, QR data, and
  connections out of logs. Use the existing no-store and CSP rules.
  No external QR service. The test-only issuer runs with the isolated
  in-memory adapter and is absent in the release build.

## Durability and deployment

The web process uses the dedicated `telemetry_auth` schema and login.
Its separate SQLx migration runs as an owner operation before activation.
The ingest role's default SELECT and INSERT grants on raw tables must not
apply to authentication. The telemetry reader and collector keep their
existing privileges. No schema migration runs in the web process.

Keep one web instance, with no deployment overlap. Load up to eight
session digests and the credential set on startup. A cold start can wake
Neon once. Public login and pending QR polls use memory. Durable cookies
include an HMAC-SHA-256 tag using an independent random key in the owner
row. The tag allows a lookup only. A made-up token cannot wake Neon.
Refresh a missing issued session from PostgreSQL, including on logout.
A replacement may preload before the old process handles a new login.
Only confirmed absence or a committed removal earns a successful logout.
Check each session against a live database row before granting access,
even on a cache hit. This costs a connection per authenticated request.
A database error denies access. Serialize changes
under the async lock and check the owner revision in the transaction.
An individual sign-out deletes only the matching digest. A login replaces
its previous session, removes expired sessions, and evicts the oldest
remaining login only at capacity. Only an explicit global revocation
clears the set. Never write other session deadlines from the local cache.
Discard the cache across an uncertain commit. Never share this in-memory
authorization model across replicas.

The browser holds a random 256-bit session secret. Of each session, only SHA-256 digests
and expiration times survive a restart. End sessions after 90 days or
30 idle days, whichever comes first. Coalesce idle writes by UTC minute.
A restart may shorten the idle window by less than a minute. Logging out
revokes the session immediately. A restore of old auth data can restore
revoked access. Prefer fresh operator recovery after loss or compromise.

## Password retirement

The owner confirmed direct 1Password login on Mac and iPhone and phone
approval of a second browser and the parked car on 16 December 2026.
The owner chose one vault. Operator recovery covers loss of that key.

First enrollment through recovery revoked every earlier session. The
release check found no successful password login between enrollment and
disabling the password. Keep the sessions issued with passkeys. The
session cookie and the login schema are unchanged. The service requires
the login store and has no password route. Roll back only to a release
with password access disabled. See [web release](../operations/web-release.md).
