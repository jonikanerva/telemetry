# ADR 0022: One verified drive per position query

- Status: Accepted for #98.
- Date: 15 December 2026.
- Deciders: The owner chose the optional OpenFreeMap background in #98.
  On 16 December 2026 the owner requested an automatic map when opening a
  drive and small route silhouettes on the dashboard and in lists.
  The lead selected the access boundary. Extends ADRs 0002, 0013, and 0020.
- Amended: 26 December 2026. The owner approved automatic Finnish place
  names for the ends of each drive, also in the stored history.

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

## List previews

A session may submit one to eight pairs of start and end times in the
body of `POST /api/v1/drive/previews`. The browser requests groups
near the viewport. Each group uses one bounded, read-only transaction.
The server calls the existing function separately for each pair.
There is no direct column grant. A pair that the database cannot verify
produces no line. Return only normalized x and y strokes in request
order. Drop isolated points and omit a truncated path or one with more
than 32 strokes. Never connect strokes across a loss, invalid reading,
or a gap longer than 30 seconds.

A recognizable route shape can still be sensitive. The response is
session-only, uses no-store, and never goes to the agent or the map
provider. The separate `GET /api/v1/activity` exposes bounded event
facts, including home, work, or favorite flag evidence, to the owner
session only. A favorite flag does not identify a particular place.

## Place names of the drive ends

Each preview also has `origin_area` and `destination_area`. The name is
the Finnish district in Helsinki, Espoo, and Vantaa, and the municipality
in the rest of Finland. The server finds it in the positions that it
already read for the line, so there is no new grant, route, query, or
stored value. The names of old drives appear in the same way.

The lookup uses public boundaries in the server binary
([sources and licences](../../crates/domain/src/area/README.md)). It makes
no external request, and there is no map tile, geocoder, or address. The
response has names only, never a position, a time, or a distance.

A name needs evidence. It is null in these cases:

- The nearest position is more than 60 seconds from the gear change.
- The adjacent position is missing or invalid, or the step between the two
  is faster than 70 m/s.
- A recorded loss touches the interval from the gear change to the
  adjacent position, or the list of losses is cut.
- The position is outside the boundaries, or within about 150 m of another
  municipality. The municipal boundaries are generalised to 1:1 000 000.

The browser prefers the home and work flags of the vehicle to these names,
and these names to the favorite flag. For a stay, a home or work flag
counts only when the car reported it while parked. Without one, the stay
has the name of the adjacent arrival, then of the departure. A place name can
show where the owner lives or works. It has the same protection as the
line: owner session only, no-store, no log, and no agent access. The names
do not change the recognition of a home charge or its cost.

## Background for the opened drive

The owner selected automatic display when opening a drive. No map
library or tile request is needed on list pages. Only map resources from
`tiles.openfreemap.org` are approved. Draw the route locally without
sending times, actual points, or credentials. Keep the line and charts
on failure. The tile provider sees the browser IP address and may
infer private places from the requested area and zoom. No browser
geolocation or external geocoding is needed.

### Browser and network boundary

The dashboard sends the UTC boundaries in the JSON bodies of
`POST /api/v1/drive`, `POST /api/v1/drive/route`, and the preview read.
Browser history holds an opaque reference to the selected event.
A reload opens the list. The earlier measurement and comparison
operations remain compatible and never return positions.

The normal session and origin checks run before each POST read. The route
response keeps recorded losses and null fixes. Break the line on either and on
intervals longer than 30 seconds. Only a position within five seconds
can supply the cursor. The browser has no persistent route cache.

The SPA, API responses, and MapLibre renderer keep the original policy
of ADR 0010. Only the same-origin `tiles.worker-<hash>.js` asset gets
a policy permitting connections to `https://tiles.openfreemap.org`.
The worker receives map resource URLs, never the positions, and accepts
only this origin. It refuses redirects, credentials, query strings, and
fragments, omits the referrer, and uses no-store. Leaving the drive
terminates the worker. MapLibre and its renderer are hosted with the SPA
and loaded on demand. The map can be removed without changing the route
endpoint or the network-free drawing.

## Release and recovery

The dashboard update is web-only. Check the existing privileges below
and restore the previous web build to reverse this update. It does not
change any grant, migration, or ingest watch path.

The original rollout of the function used these steps.

1. Release the additive migration through the normal ingest pre-deploy
   step. The previous application can run with it. The production web
   version at this step does not use the function.
2. Run the [grant refresh](../maintenance.md#refresh-database-grants)
   without password variables. Confirm the following returns true, false, false.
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
