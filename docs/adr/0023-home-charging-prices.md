# ADR 0023: Read contract prices on the web server

- Implemented for #101 and #108. The owner confirmed the shared service
  as the supported integration on 17 December 2026.
- Extends ADR 0010 decision 5 for outbound TLS. ADR 0020 access is unchanged.

## Decision

Use the shared [Spot Price contract](https://spot.calmdonut.com/api/v1/openapi.json).
Only the web server holds its optional bearer key. After owner authentication,
it can use three GET endpoints to the fixed HTTPS origin, with no redirects,
proxy, or retries. No vehicle observations or identifiers leave the web server.

- `/api/v1/price/history` takes only inclusive local dates `from` and `to`.
  Request consecutive dates with supported grid intervals at home, in
  groups of up to 31 days. Use the date-effective `totalCentsKwh` once.
- `/api/v1/price/all` takes no parameters and returns published prices.
- `/api/v1/price/cheapest` takes only `duration` and `endTime`, once per distinct
  duration of 1 to 1440 minutes. The deadline is the next 07:00 in
  Europe/Helsinki. A 15-minute reserve affects search time only.
  Use the service's chosen start. The cost, cents/kWh, price band, and
  cost per 100 km all use the real delivery interval, including only
  the used fraction of its last tariff. Retain the reserved-window
  comparison as a distinct API field. The forecast route is never used.

The owner chose a local slider on 16 December 2026. Return all reachable
ten-point targets in one answer, retaining the car limit and fixed
reference targets. Ask for the 80% default first and then one distinct
duration at a time alongside the published list. Preserve completed
answers if the shared budget expires. Do not query during a drag.
The estimate never changes the car or the automation.

For longer home cost reports, `GET /api/v1/activity` with `prices=true`
clips the measured grid intervals to each Helsinki day, using their
elapsed time. The web server reads the journal and charging evidence
in one read-only transaction and closes it before requesting prices.
The client combines successive pages and shows partial prices as such.
Other charging locations and DC sessions never receive a home tariff.

Use the web profile's [reqwest client](https://docs.rs/reqwest/0.13.5/reqwest/struct.ClientBuilder.html)
with the existing rustls provider and embedded Mozilla roots. Limit work to
two concurrent reads, three seconds and 2 MiB per response, and five seconds
overall within the request deadline. Return telemetry with explicit missing,
partial, disabled, or unavailable pricing. Never log upstream errors or bodies.

## Consequences

The service can infer charging dates and requested durations. Account
settings must match Europe/Helsinki and the appropriate contract versions.
Prices are fetched on demand after the database read. No tariff history
is copied to Neon. A correction at the source affects later estimates.
A browser client would expose the key. A local tariff replica would need
its own updates and contract rules. Removing the integration needs no
data recovery.
