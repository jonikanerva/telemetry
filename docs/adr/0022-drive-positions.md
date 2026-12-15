# ADR 0022: One completed drive per location read

- Status: Accepted for #98.
- Date: 15 December 2026.
- Deciders: The owner chose the optional OpenFreeMap background in #98.
  The lead selected the access boundary. Extends ADRs 0002, 0013, and 0020.

## Scope

The owner can inspect a recorded drive. Only the authenticated browser
session may request its route. The existing agent token still has its
three read routes. The drive summary, latest snapshot, and calendar do
not gain coordinates. Send the two UTC boundaries in the body of a
session-protected request. Never log the body or response. Keep positions
in memory only, clear them with the session, and use no-store responses.

## Data access

A direct column grant would expose stationary observations, origin and
destination fields, and the whole history. Instead migration 2 defines a
read-only SQL function owned by the schema's migrator. Its SQL-standard
body binds the migration schema's tables at definition time. Its runtime
search path contains only the catalog and the temporary schema, in that
order. It contains no dynamic SQL. The migration revokes public execution
in the same transaction. The role script grants the web role EXECUTE only
on this signature. Direct column access stays denied.

The function validates a single vehicle and a completed Gear interval
independently of the browser. The start must be R, N, or D after P or at
the beginning of recorded history. The end must be the next P. Only
Location (field 21) rows within those bounds can be returned. Keep the
first 20,000 rows plus one to detect a cut, with the same maximum drive
duration as the journal detail (720 hours). Null positions preserve
invalid reports. A role holder who knows multiple valid pairs can still
call the function for each pair. The database does not identify browser
sessions. The web service enforces that boundary.

## Optional map

The plain line requires no map requests. Activation applies to one drive.
Explain the IP address and area disclosure before loading. Only map
resources from `tiles.openfreemap.org` are approved. Draw the route
locally without sending times, actual points, or credentials. Do not pan
the map with the cursor. Keep the existing line and charts on failure.
The tile provider may infer private places from the requested tiles.
No browser geolocation or geocoding is needed.

### Browser and network boundary

The dashboard sends the UTC boundaries in the JSON bodies of
`POST /api/v1/drive` and `POST /api/v1/drive/route`. It also sends selected
start times in the body of `POST /api/v1/drive-comparison`. This keeps
drive identifiers out of resource timing URLs even when the owner opens
a route from a comparison. The earlier GET operations for measurements
and comparisons remain compatible and never return positions.

The normal session and origin checks run before each POST read. The route
response keeps recorded losses and null fixes. Break the line on either and on
intervals longer than 30 seconds. Only a position within five seconds
can supply the cursor. The browser has no persistent route cache.

The SPA, API responses, and MapLibre renderer keep the original policy
of ADR 0010. Only the same-origin `tiles.worker-<hash>.js` asset gets
a policy permitting connections to `https://tiles.openfreemap.org`.
The worker receives map resource URLs, never the positions, and accepts
only this origin. It refuses redirects, credentials, query strings, and
fragments, omits the referrer, and uses no-store. Closing the map
terminates the worker. MapLibre and its renderer are hosted with the SPA
and loaded on demand. The map can be removed without changing the route
endpoint or the network-free drawing.

## Release and recovery

1. Release the additive migration through the normal ingest pre-deploy
   step. The previous application can run with it. The production web
   version at this step does not use the function.
2. Run the existing role setup with no password variables (README,
   Database roles). Confirm the following returns true, false, false.
   The query reads privilege metadata only.

```sql
SELECT has_function_privilege('telemetry_web',
           'raw.drive_positions(timestamptz,timestamptz)', 'EXECUTE'),
       has_column_privilege('telemetry_web', 'raw.vehicle_signal', 'latitude', 'SELECT'),
       has_column_privilege('telemetry_web', 'raw.vehicle_signal', 'longitude', 'SELECT');
```

3. Release the separately reviewed web change only after verifying the
   grant. For rollback, restore the previous web version and revoke
   EXECUTE on that signature from the web role as the migrator. Confirm
   three false values and keep the function and stored data intact.
   A later run of the current role script restores execution, so remove
   its grant in a reviewed change before any permanent rollback.
   The isolated role test exercises the upgrade, denial, grant, and
   revocation using real role sessions.

[PostgreSQL function definitions](https://www.postgresql.org/docs/19/sql-createfunction.html)
describe SQL body binding and security-definer privileges.
