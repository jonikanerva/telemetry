# ADR 0020: Agent token and vehicle snapshot

- Status: Accepted.
- ADR 0022 extends decision 6 with one function grant for completed
  drives. The column grants and the agent allowlist stay unchanged.
- Date: 6 December 2026.
- Deciders: the owner (the data flow to xAI, no rate limit, the grant of
  `bool_value` and `json_value`, and the scope, 6 December 2026; the
  charge session rules 1 to 5 of decision 9 and the charge times in the
  data flow, 7 December 2026); the lead of issue #69 (the rest, within
  ADR 0004).
- Updated: 7 December 2026, decisions 5, 7, and 9: the summaries of the
  last drive and the last charge session.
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
   is marked as not shown. The answer also holds the summaries of
   decision 9. The answer holds no coordinates, no destination, and no
   vehicle name. With a row of each field in the form that the vehicle
   sends for it and both summaries, the answer has 8,511 bytes, below the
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
   token. The answers hold the drive times and the charge times.
8. **No rate limit.** The server does not limit agent requests (owner
   decision). Accepted risk: a leaked token or a fast poll keeps the Neon
   compute awake and can use the 100 CU-hours of the month. Neon then
   suspends the compute, which also stops the ingest writes until the
   next month or a plan change. The read slots (2) bound the parallel
   load, not the total. Mitigation: the owner rotates the token
   (`new-agent-token`, set the variable, deploy), and the Neon usage
   check of `docs/operations/web-release.md` shows the CU-hours.

9. **Summaries.** The snapshot holds `last_drive` and `last_charge`: the
   last drive and the last charge session that start in the 720 hours
   before the read, or null. The bound keeps each statement of the read
   small. The charge state read and the Gear read each scan one field of
   one vehicle on the primary key, with a row limit. The value reads take
   the value fields of one vehicle in the window of one drive or one
   session. The loss read takes, for each summary, the first loss row of
   `raw.ingest_event` that meets the span of that summary. The rules are
   in `telemetry_web_domain::charge` and
   `telemetry_web_domain::snapshot::summary`.
   - The drive is the last drive of the consumption rule that starts in
     the range, with its values. The charge level at its start and at its
     end are two independent boundary values: the newest `Soc` sample at
     or before the start, at most 1 hour before it, and the newest sample
     after the start and at or before the end. A drive in progress has
     the start value only.
   - Owner rules (7 December 2026): (1) a charge starts at the first
     `Charging` state, not at `Starting`; (2) `Charging` intervals belong
     to one charge session only when the pause between them (the end of
     one `Charging` interval to the start of the next) is at most 1 hour,
     and no `Disconnected` state and no drive start lies between them; a
     pause longer than 1 hour starts a new session, also while the cable
     stays connected; (3) the charge
     level comes from the signal of the battery view (`Soc`); (4) the
     energy added is the charging-energy counter if it resets for each
     session, else the change of `EnergyRemaining`; (5) the distance is in
     km, converted from the source unit at the output.
   - Evidence (read-only aggregates of production as the web role,
     7 December 2026): the charge state is `DetailedChargeState` (field
     179, `value_type` 32); `ChargeState` (field 2) never has the value
     Charging. Four closed `Charging` intervals exist, all AC. No
     `Disconnected` value exists yet. `ACChargingEnergyIn` does not reset
     at each interval, and `DCChargingEnergyIn` has no reliable reset.
     The car stays on the charger for weeks with a 50 % limit and tops up
     for a few minutes every few days (owner fact). The four stored
     intervals are four such top-ups, days apart.
   - Lead decision for rule 4: no counter is proven to reset, so the
     energy added is the end minus the start `EnergyRemaining`. A missing
     boundary value gives an unknown energy, never 0.
   - Rules of the lead for rule 2: a pause of exactly 1 hour joins the
     intervals. The drive start is the drive rule of the consumption
     view: the car cannot drive while it is plugged in. The session
     starts at its first `Charging` and ends at the end of its last
     interval. A session whose last interval has no end is in progress
     and has only start values. An ended session grows when a `Charging`
     comes within 1 hour of its end. A drive start while an interval has
     no end gives an unknown end (`end_unknown`), never a guessed time;
     this is the only case of `end_unknown`. The drive start is the
     latest possible end: the loss check of the session stops there.
   - Losses: a summary gets `data_loss` when a recorded loss meets its
     own span, ends included. The span of a drive ends at its end; the
     span of a session ends at its end or at the drive start of an
     unknown end. A summary in progress spans to the time of the read.
   - Range start: a session that can have started before the range is
     left out. This is the case when the newest reading before the range
     is `Charging`, or when that reading is another state than
     `Disconnected` and the first `Charging` of the range comes at most 1
     hour after it. The time of that reading is the latest possible end
     of the last interval before the range. The left out session ends at
     a `Disconnected` state, a drive start, or a pause longer than 1
     hour. In these two cases the Gear read starts at that reading, so a
     drive between it and the range start also ends the session.
   - Row limits: the charge state read and the Gear read keep the newest
     20,000 readings each. After a cut, the history is complete only
     after the oldest kept reading. The later of the two cut points then
     takes the place of the range start, so a session that can have
     started at or before it is left out. A cut never gives another start
     and never joins two sessions.
   - A place of a charge is not in the summary. The snapshot already
     holds the `LocatedAt*` flags of the newest rows.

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

- **A charging-energy counter for the energy added (decision 9).**
  Owner rule 4 prefers a counter that resets for each session. The stored
  data shows no such reset, so the counter would add the energy of
  earlier sessions.
- **One session for each plug-in connection (decision 9, rule 2).** A
  `Disconnected` state or a drive start would end the session. The car
  stays connected for weeks and tops up every few days, so one session
  would span weeks, and the change of `EnergyRemaining` over the whole
  stay would hide most of the energy of the top-ups. The owner chose the
  pause bound of 1 hour.
- **No range bound for the summaries (decision 9).** A drive or a session
  of any age would be found, but the Gear and charge state reads would
  grow with the history.

## Consequences

- The agent reads three routes with one header. The owner gives the token
  to the agent and sets the digest in Railway.
- Anyone with the token reads the snapshot, battery, and consumption
  answers until the owner rotates the token. The answers hold no
  coordinates; the `LocatedAt*` flags, the drive times, and the charge
  times still tell where and when the owner is.
- A summary older than 720 hours is null. A charge session that can
  have started before the range is left out (decision 9, range start).
  A charge in progress is hidden only when its session started before
  the range or within 1 hour after the newest reading before the range
  without a drive or a disconnect between them, or when a row limit cut
  the read before the session start.
  A top-up session starts a few minutes before it ends, so this needs a
  session of about 720 hours, a lost end reading, or a charge at the
  range start.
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
- Decision 9, rule 4: enough stored sessions, AC and DC, to prove that a
  charging-energy counter resets for each session.
- Decision 9, rule 2: a charge session with a pause longer than 1 hour
  that the owner sees as one charge, or top-ups that come less than 1
  hour apart.
