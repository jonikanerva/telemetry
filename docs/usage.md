# Dashboard guide

After [sign-in](authentication.md), use **Auto** for the most recent
readings. A sleeping vehicle keeps its last readings. Check the update
time before relying on them. A gap means the measurement is missing.
A measured zero is a value.

[Drives](#inspect-a-drive) · [Assisted driving](#tesla-assisted-driving) ·
[Charging](#inspect-charging) · [Electricity costs](#home-electricity-and-the-next-charge)

## Ohjaamo

The single-car dashboard has five bookmarkable, session-protected routes.
Opening the root goes to **Auto**. Login restores the requested route.

| Page | Path | Purpose |
| --- | --- | --- |
| Auto | `/auto` | Latest observations and three recent trips. Select the battery gauge to open its history. |
| Ajot | `/ajot` | Trip archive, TAD (`/ajot/tad`), and statistics (`/ajot/tilastot`). |
| Parkissa | `/parkissa` | Current and past stays, their charges, and idle use. |
| Energia | `/energia` | Home costs, driving efficiency (`/energia/ajokulutus`), energy use (`/energia/energiankaytto`), and battery history (`/energia/akku`). |
| Lataus | `/lataus` | A touch-friendly estimate for the parked car. |

Select the last update in the navigation rail to refresh. To sign out,
open `/ulos` and select **Kirjaudu ulos**.
Visiting a page never ends the session. The next login returns to the bookmark.

The initial archive holds 30 Helsinki dates. Extend it in 30-day steps
or choose a calendar month. The app preserves filters and the return
position when a detail closes. For a stay at a calendar
boundary the client retrieves adjoining stationary events before
filtering the grouped stays. A detail uses an opaque history reference.
The selected event exists only in memory. A reload opens the list.
The short-drive toggle reveals trips under one kilometre and sub-minute
moves without a distance. List filters never delete observations.

## Range estimates

**Auto** and **Energia → Akku** show two estimates. Each estimate has a
fixed place and meaning. One estimate never replaces the other.

| Label | Meaning |
| --- | --- |
| Viime ajojen kulutuksella | The distance at the average consumption of your recent drives. |
| Teslan nimellisarvio | The `RatedRange` of the car, converted from miles to kilometres. |

The first estimate is the usable energy divided by the recent
consumption. The two parts have these rules:

- **Consumption.** Add the net battery energy of the eligible drives.
  Divide the sum by the total distance of the same drives. A drive is
  eligible when it started in the last 720 hours, has ended, covers at
  least one kilometre, has a measured distance and energy, and has no
  recorded loss. A net energy gain in a drive reduces the sum.
- **Energy.** Fit a line to `EnergyRemaining` against simultaneous
  `BatteryLevel` readings. The slope gives the capacity. Multiply the
  capacity by the current `BatteryLevel`. The fit allows a buffer at
  zero. The fit needs at least ten paired readings between 10% and 95%,
  at least 20 percentage points of spread, and R² of at least 0.98.
  Nominal capacity is separate.

A missing estimate shows a dash and a reason. The reason can be a
missing `BatteryLevel`, a missing capacity fit, no eligible drives,
nonpositive consumption, a failed request, or a drive list or loss list
that a read limit cut. A cut list also removes the kilometres and the
cost per 100 km on **Lataus**, and the estimated lost distance on
**Parkissa**. A battery level of zero gives zero kilometres.
The percentage reading can use `Soc` when `BatteryLevel` is missing.
The personal estimate never uses `Soc`.

Auto shows the time of the percentage reading. Both pages show a notice
when the vehicle data is overdue. The last estimates stay visible while
the car sleeps, drives, or charges.

In **Akku**, open **Miten toimintamatka on arvioitu?** to see the time
window, the number of included and excluded drives, the total distance,
the longest drive, the consumption, and the energy.

The estimate has limits. The estimate does not include battery use
while parked. The first energy sample of a drive can be up to one hour
older than the drive, so the consumption can include a part of the
preheating. The estimate has no evidence for a journey that is longer
than the longest included drive.

## Inspect a drive

Select a recent drive or an **Ajot** row. Travel between adjacent
drives with the arrow buttons. The five views cover speed, charge
level, battery use, temperature, and the 30 minutes before departure.
Speed and temperature lines connect successive readings. Temperature
extends the first and last readings to the drive edges. These visual
estimates never add observations to the cursor, map, or calculations.
The temperature cursor lists all four series. Each shows its last
observation, because the car sends a temperature only when it changes. A
dash marks an invalid reading, a recorded loss, or no reading yet.
The pre-departure interval starts no earlier than the previous return
to Park. Icons mark observed active functions. The energy change is
the net battery change over the measured portion of that interval.

The dashboard sends the journal's complete UTC `start` and `end`
instants, including fractions, in the JSON body of `POST /api/v1/drive`.
The measurement and comparison APIs remain available, including
`POST /api/v1/drive-comparison`. These reads require an owner session.
Browser POST requests require the application origin and keep drive
identifiers out of browser and proxy URLs.

For drive measurements the server verifies both gear boundaries,
accepts up to 720 hours per drive, and reads up to
20,000 observations per field plus one to detect a cut. A cut field cannot
supply an estimate for the whole drive. The journal's one-hour lookback
still applies to boundary values. The response has no location fields.
The agent token cannot read this route.

**Ajoreitti** draws the selected route from a separate session-only
`POST /api/v1/drive/route` request. The line and charts work without
OpenFreeMap. The browser requests the background automatically only when
the selected drive has a drawable route. The tile host sees the requested area and
IP address. No route samples, timestamps, or vehicle identifiers go to
the provider. Two fixes suffice to show the observed endpoints. A recorded loss,
invalid fix, or gap over 30 seconds breaks the line even with only
two fixes. A cursor without a position within five seconds has no marker.

## Place names

**Auto**, **Ajot**, **TAD**, the drive detail, and **Parkissa** name the
places of a drive automatically, also for old drives. Home and work come
from the location flags of the car. Another place in Helsinki, Espoo, or
Vantaa has its district, and the rest of Finland has the municipality.
There is nothing to configure.

A drive with one known end has a name such as **Paluu kotiin**,
**Lähtöpaikka · Kamppi**, or **Määränpää · Turku**. A place stays unnamed
when the car sent no reliable position within a minute of the start or
the end, for example in an underground car park, and close to a municipal
border. A stay keeps a home or work label from parking or charging.
Otherwise it uses the arrival district or municipality, then the departure
area. If the lookup fails, **Paikkatietojen haku epäonnistui** appears
with **Yritä uudelleen**. You can still open the drive or stay. See
[ADR 0022](adr/0022-drive-positions.md#place-names-of-the-drive-ends).

## Tesla Assisted Driving

Open **Ajot** and select **TAD**. The owner session protects the page and
`GET /api/v1/tad`. The agent token cannot read it.

[Tesla's field definitions](https://developer.tesla.com/docs/fleet-api/fleet-telemetry/available-data)
give total miles (`MilesSinceReset`, 258) and assisted miles
(`SelfDrivingMilesSinceReset`, 259) since the statistics reset. The summary
shows the newest usable pair at one vehicle timestamp among the last 20,000
assisted readings, independent of the selected days. It converts miles to
kilometres and gives the assisted share. A double zero can be transient.
The summary skips it and never assumes a reset date.

The **TAD** tab shows the most recent drives. The archive, Auto, and the drive
detail use the same per-drive evidence. The API covers 1, 7, or 30
Helsinki days per read.

The vehicle refreshes the assisted counter only after a full mile and at a
new connection. Between these it sends the old value again, also beside a
current total. The share uses refreshed readings only: a changed assisted
value, or a repeated total, which marks the full report of a connection.
The total between its own readings comes from interpolation, or from the
odometer when the readings are far apart. Between two refreshed readings,
the total change minus the assisted change is the manual distance.

Pedal use locates that distance. Assistance keeps the accelerator signal
at zero, and a brake press ends assistance. The manual distance goes first
to pedal use at the start and end of the drives, then to pedal use on the
way. An accelerator press that only overrides the speed adds no manual
distance, so it does not count. A share is an estimate with an error of
about 50 m.

The drive detail lists the manual stretches and marks them on the map and
the speed chart. **TAD keskeytyi** is a takeover on the way. **Lähtö itse**
and **Loppu itse** are manual driving at the ends, usually parking. The
data does not tell the reason for a takeover. A takeover shorter than about
50 m does not show. One without pedal use lowers the share but has no
place.

The newest drive covers only its measured part until the car connects
again. A recorded loss, a counter reset, or an incomplete read prevents a
claim for the affected part or drive. The server reads at most 20,000
observations per field plus one to detect a cut.

Auto shows whole PSI converted from the four bar readings. The
session-only TAD route also supplies `SelfDrivingSoftwareVersion` when
available. No map version is inferred. The agent snapshot is unchanged.

## Inspect charging

Open **Parkissa**. Contiguous stationary periods and charges form one
stay. The current stay comes first. Completed stops shorter than 15
minutes are hidden. The list shows the charge level lost outside
charging, so a charge does not cancel later idle use. The detail uses
measured battery energy for the estimated lost distance. Activity flags
describe observations and cannot attribute kWh to individual systems.

The AC plot divides measured charger input by elapsed hours. Show a
sustained drop only for a complete continuous home session with at least
two samples and 15 minutes on both sides. Fit the two time-weighted
levels, requiring a drop of at least 2 kW and 20% and a standard
deviation of at most 0.9 kW per level. The change is evidence of a lower
rate. The data cannot establish its cause.

`GET /api/v1/charges` accepts the calendar's `end` and `days` parameters.
It requires a browser session. The agent token cannot read this route.
The server uses the journal's state context and reads at most 20,000
samples per field plus one to detect a cut. A cut field is omitted. A
truncated read cannot supply charger input, efficiency, or a comparison.
Only consistent in-session location flags supply a place category.
No previous location is carried forward.

[Tesla's field descriptions](https://developer.tesla.com/docs/fleet-api/fleet-telemetry/available-data)
distinguish usable `Soc` (%), nominal `EnergyRemaining` (kWh),
charger-side `ACChargingEnergyIn` (kWh), and battery-side
`DCChargingEnergyIn` (kWh, also during AC charging). Positive power
observations during charging identify AC or DC. AC power stays in source
units. DC power is in kW. The module temperatures assume °C.

Only AC sessions supply grid intervals. Each interval keeps the times and
difference of consecutive nondecreasing counter readings within one
active period. Invalid samples and recorded losses break coverage.
No reset is assumed.

The counter reports about once a minute, independently of the charge
state. Each active period needs a counter reading at or just before
its start and another at or just after its end. An adjacent reading
outside the period can supply the boundary within two minutes, without
a loss, a reset, or another charge between them. The measured difference
counts over the active time only. A small positive reading after the
start cannot establish the starting value.

Any other edge is a measurement gap. A session is complete when every
active period has both edges and no gap inside.

The efficiency divides the battery gain by positive grid input over the
common metered span, when the gain lies between zero and the input.
A partial subtotal stays partial. Only a confirmed home session with
grid intervals can have a cost estimate (below).

The API retains the DC comparison operation. Its optional
`first` and `second` parameters identify the two journal starts in UTC.
Each power value is observed at the usable charge sample or linearly
interpolated from readings within 15 seconds on each side. Traces split
at pauses, losses, invalid samples, and gaps over two minutes. An
unmatched charge sample breaks the comparison. For nondecreasing traces
the times cover the widest shared continuous rise, with linear estimates
at its boundaries. No common rise means no elapsed comparison.

## Home electricity and the next charge

Open **Lataus** or bookmark `/lataus`.
The page and its data require a browser session.
The page estimates what a charge at home would cost. It never schedules
a charge or contacts the vehicle.

Set up [Spot Price and your charging assumptions](configuration.md#spot-price)
to see costs. If contract or meter data is missing, the app leaves the
affected part unpriced.

- **History.** Split each measured AC counter delta uniformly over its
  elapsed time. Multiply the energy in each covered part by that
  interval's historical total in cents/kWh, including margin, transfer,
  tax and VAT. Each tariff applies from its start up to its exclusive
  end. A complete total has no note. If the counter or the tariffs have
  gaps, show only a subtotal and name the reason. The priced and measured
  kWh appear only when prices are missing. A successful empty reply means
  no historical prices. A failed or timed-out request affects only
  charges with meter intervals on its Helsinki dates. Any priced subtotal
  stays visible.
- **Energy.** Aggregate meter intervals on their local day of use.
  A gap makes only the affected days partial. An overnight charge can
  have a complete second day even when its starting reading is missing.
  Weight the home price by matching grid kWh. The per-100-km cost uses
  total battery use, measured distance, the matched home charging
  efficiency, and the weighted home price. Omit it without sufficient
  evidence. Battery use counts each pair once, excludes charging, and
  keeps unassigned use separate. A pair across midnight requires both
  readings inside the selected range. Breaks and missed charge
  boundaries limit coverage. The since-charge report keeps its own
  measurement bounds.
- **Plan.** Start at `BatteryLevel`, then offer every higher multiple
  of ten up to 100%. The default is 80%, or the current reading when
  already there or above. The browser switches estimates locally. The
  API also keeps the car's own limit when known. A missing or invalid
  battery reading prevents an estimate. A sleeping car retains the
  last battery level. Its timestamp is available on that reading.
  A valid price always has a grade. Refresh from the navigation rail.
- **Timing.** The next 07:00 in Helsinki is the deadline. The search
  reserves 15 additional minutes. Only actual charging time supplies
  the finish, cost, rate, price grade, and normalized driving cost.
  Grid kWh equal configured usable capacity times the positive gain
  in percentage points divided by 100 minus the loss percentage.
  The API still includes the whole-window comparison. It expires
  the plan at `valid_until` (midnight, deadline, a start time, or a
  fresh reading's limit, whichever comes first). The browser also
  limits display to five minutes. Refresh to request new prices.

The [price integration decision](adr/0023-home-charging-prices.md)
describes the request boundaries. Check the actual account coverage,
model inputs, and the parked browser privately before relying on estimates.
