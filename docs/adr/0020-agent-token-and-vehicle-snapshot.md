# ADR 0020: Agent token and vehicle snapshot

- Status: Accepted.
- Date: 6 December 2026.
- Deciders: the owner (the data flow to xAI, no rate limit, the grant of
  `bool_value` and `json_value`, and the scope, 6 December 2026); the
  lead of issue #69 (the rest, within ADR 0004).
- Scope: a second way into the web API, for the owner's agent, and the
  route `GET /api/v1/snapshot`. Changes the access model of ADR 0003 and
  ADR 0012: one password and a browser session stay the only way for a
  person. Changes the column grants of ADR 0013 (decision 7).

## Context

- The owner's agent (Tesler, a Grok agent of xAI) runs on a Linux host
  with `curl`. It polls a few times a day for one compact JSON answer
  about the car. The software version and the update state matter most.
- The agent cannot use the browser login: it has no password manager and
  no cookie jar, and the password gives a full session.
- The answers hold vehicle data. Some fields tell where the car is
  (`LocatedAtHome`, `LocatedAtWork`, `LocatedAtFavorite`). The battery and
  consumption answers tell when the owner drives. Data that the agent
  reads goes to xAI.
- The web role read no `bool_value` and no `json_value` (ADR 0013). The
  snapshot needs the boolean states and the `Doors`, `Time`, and
  `TireLocation` objects.

## Decision

1. **Token.** The agent sends `Authorization: Bearer <token>`. The token
   is 32 random bytes as 64 lowercase hex digits. The server holds only
   the SHA-256 digest of the 32 bytes, in the optional variable
   `WEB_AGENT_TOKEN_SHA256`, and compares in constant time. A plain hash
   is enough: the token has 256 random bits, so no guess list makes a
   search shorter, and a slow hash such as Argon2 adds no protection.
   The command `telemetry-web-server new-agent-token` makes a token and
   its digest line.
2. **Off by default.** Without the variable, every agent request gets
   401. A set but malformed value stops the server at start; the log
   names the variable and the reason, never the value.
3. **Guard.** A request to an API route with an `Authorization` header is
   judged only by the agent rules, before the origin rule and the public
   routes. The guard reads no cookie and no session for it. Exactly one
   header in the exact form is accepted. The token never comes from the
   query string.
4. **Allowlist.** Only `GET` on `/api/v1/snapshot`, `/api/v1/battery`, and
   `/api/v1/consumption` accepts the token. The list is "deny unless
   listed": a new route does not accept the token. The token cannot start
   a session or use the session routes. A request with the header to a
   matched route with another method gets 405, and an unknown `/api/`
   path gets 404, both in the normal problem format, as for a request
   without a session. Every other refusal is the 401 problem
   `unauthenticated`. The browser login and session do not change.
5. **Snapshot.** `GET /api/v1/snapshot` gives the newest stored row before
   the time of the read of each of 44 allowlisted fields, with its two
   times. The value keeps its stored type: a missing field is null, the
   invalid marker stays invalid, an enum keeps its number with a label or
   null, a text keeps at most 64 bytes, and a value that JSON cannot hold
   is marked as not shown. The answer holds no coordinates, no
   destination, and no vehicle name. With a row of each field in the form
   that the vehicle sends for it, the answer has 7,978 bytes, below the
   10 kB bound of the test. A row of another form (for example a flags
   object on every field) can give a larger answer. The read uses
   the read slots, deadlines, and error mapping of ADR 0013 decision 7.
   The server keeps no copy between requests.
6. **Grant.** The role `telemetry_web` reads `bool_value` and `json_value`
   of `vehicle_signal`. It still reads no `latitude`, `longitude`,
   `is_resend`, VIN, or `unprocessed_record`. The grants are by column,
   so the role can read every boolean and JSON field, also fields outside
   the snapshot, for example `HomelinkNearby`.
7. **Data flow.** The owner approves the flow of the snapshot, battery,
   and consumption answers to the owner's agent at xAI through the agent
   token.
8. **No rate limit.** The server does not limit agent requests (owner
   decision). Accepted risk: a leaked token or a fast poll keeps the Neon
   compute awake and can use the 100 CU-hours of the month. Neon then
   suspends the compute, which also stops the ingest writes until the
   next month or a plan change. The read slots (2) bound the parallel
   load, not the total. Mitigation: the owner rotates the token
   (`new-agent-token`, set the variable, deploy), and the Neon usage
   check of `docs/web-release.md` shows the CU-hours.

## Threat model

Assets: the agent token, the snapshot, battery, and consumption answers,
and the Neon CU-hours of the month.

| Threat | Control | Residual risk |
| ------ | ------- | ------------- |
| Token guessing | 256 random bits; constant-time compare of the digests | None in practice. |
| A leaked digest | SHA-256 of a 256-bit random token; the digest opens nothing | None in practice. |
| A leaked token (agent host, xAI, the clipboard) | The token reads only three `GET` routes; rotation with `new-agent-token` | The holder reads the answers until the next rotation and deployment (accepted, decision 7). |
| CU-hour exhaustion by a leaked token or a fast poll | Two read slots bound the parallel load; the Neon usage check | No limit of the total (accepted, decision 8). |
| The token opens a session or another route | The guard judges a request with the header only by the agent rules and reads no cookie; the route allowlist | None known. |
| The token in a log, a URL, or an error | The header only, never the query; static log reasons; redacted `Debug` of the token and the digest; the error of a malformed digest holds no value | A client or proxy outside the product can log the header. |
| Token theft on the network | HTTPS only; the Railway edge ends TLS | None known. |

## Key alternatives

- **Argon2 hash of the token.** The same shape as the password hash, but
  each request costs 64 MiB of memory at the parameters of
  `hash-password` and takes the one verification slot of the login, and
  a high-entropy token gets no protection from it.
- **A second password and a session for the agent.** The agent would hold
  a cookie jar and a session that opens every route, also the session
  routes.
- **Accept the token on every private route.** Simpler, but a new route
  would be open to the agent without a decision.
- **A rate limit for agent requests.** It bounds the CU-hours of a leaked
  token. The owner declined it: the agent polls a few times a day, and a
  limit adds state and a failure mode.

## Consequences

- The agent reads three routes with one header. The owner gives the token
  to the agent and sets the digest in Railway.
- Anyone with the token reads the snapshot, battery, and consumption
  answers until the owner rotates the token. The answers hold no
  coordinates; the `LocatedAt*` flags and the drive times still tell
  where and when the owner is.
- A merge that changes `db/**` also releases ingest (its watch path).
  `db/roles.sql` must run on production before the web release, else the
  snapshot read fails with a privilege error (500).
- The contract declares the 401 of the guard on every API operation.

## Cost of reversal

Low. Unset `WEB_AGENT_TOKEN_SHA256` and redeploy the web service to turn
agent access off; the change applies at the next deployment.
Removing the code is one PR. Revoking the grant is one change of
`db/roles.sql` and a run on production.

## Reassessment

- A sign of a leaked token, or Neon CU-hours above the web budget of
  `STACK.md` §4: rotate the token and reassess the rate limit.
- A second agent, a write route, or a route with coordinates for the
  agent: a new owner decision.
