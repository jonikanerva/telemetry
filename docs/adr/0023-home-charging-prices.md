# ADR 0023: Read contract prices on the web server

- Status: Proposed for #101 and #108.
- Extends ADR 0010 decision 5 for outbound TLS. ADR 0020 access is unchanged.

## Decision

Use the owner's [spot-price contract](https://spot.calmdonut.com/api/v1/openapi.json).
Only the web server holds its optional bearer key. After owner authentication,
it can use three GET endpoints to the fixed HTTPS origin, with no redirects,
proxy, or retries. No vehicle observations or identifiers leave the web server.

- `/api/v1/price/history` takes only inclusive local dates `from` and `to`.
  Request consecutive dates with supported grid intervals at home, in
  groups of up to 31 days. Use the date-effective `totalCentsKwh` once.
- `/api/v1/price/all` takes no parameters and returns published prices.
- `/api/v1/price/cheapest` takes only `duration` and `endTime`, once per distinct
  duration of 1 to 1440 minutes. The deadline is the next 07:00 in
  Europe/Helsinki. A 15-minute reserve affects search time only. Use the service's local window and
  `averageTotalCentsKwh` for the indicator. Price partial intervals by
  actual duration. The forecast route is never used.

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
