# Measure support for personal range estimates

This offline experiment changes no display. Keep observations and results private.
Use synthetic examples in tests and in code review.

## Stop before extracting history when support is sparse

After owner approval of the installation, scope and recipient, run
[scripts/range-support.sql](../../scripts/range-support.sql) with read-only
access to one vehicle. This single SELECT counts exact endpoints in the
last 2,160 hours. It reads no coordinates or identifiers. A Gear transition
must have a simultaneous odometer sample. Sustained drives also need energy
at both ends. The everyday trial needs energy at the last charging stop
and next charging start, and distance for every intervening move.
A restart within an hour continues a session unless disconnected or driven.

If sustained_exact or aligned_windows is below 20, stop that target.
These counts precede losses, late receipt, missing training data and
independence checks. Even 20 does not establish feasibility. The SQL
counts support only. Never score a forecast using these finalised rows
as if they had been visible at departure.

## Synthetic replay

Run `mise exec -- node --test scripts/range-replay.test.mjs` or `mise run light`.
The [pilot](../../scripts/range-replay.mjs) accepts two chronological blocks
of normalised attempts. It has no database client. The test shows the input
shape. Build each attempt from the information visible at its own cutoff.
The pilot measures use for realised kilometres. It cannot certify distance
to empty.

- Use UTC milliseconds in chronological order. Group attempts by discharge.
  Keep a group in one block. Count all starts, including abstentions.
  Use the minute immediately before each departure or the first stationary
  observation of charging cessation. Do not look back for a better start.
  For everyday attempts, set `stopAt` to the vehicle timestamp of that
  specific charging cessation. Keep it fixed across both runs. The visible
  state must include that stop as `lastEnd` and its receipt time in
  `received`. Otherwise count an abstention, even with a usable ledger.
  A later merged pause invalidates the outcome only.
- Each state reports connection, parking, charging, last drive or charge
  end and level observation time. For each completed drive supply start,
  end as at, km, signed kWh, loss and exact-edge status. Use the latest
  receipt of all contributing observations as received. Exclude incomplete
  histories. Freeze operational losses at the same cutoff.
- The everyday ledger is a windowSummary snapshot as of the attempt with
  the first Helsinki date, receipt cutoff, latest contributing receipt,
  partial flag and batteryPer100. Rebuild it for the delayed run as well.
  Set aligned only after accounting for every move including those under
  1 km. A complete day list alone does not establish alignment.
- Derive truth separately using discharges and outcome with exact readings.
  An open movement before the closing boundary invalidates the interval.
  Supply null for an unscorable outcome, including unknown ends, intervening
  charging, missing edges, losses and cuts. Retain signed energy gains.
  The continuous trial scores only drives of at least 50 km.
- Freeze settings on earlier training data. Start with 30 Helsinki dates.
  Try 90 only for sparse training support. Set minimum to the better of
  the 3 and 10 km filters by earlier paired mean absolute kWh error.
  The unchanged 720-hour, 1 km rule remains a separate baseline.

For each block compare the first qualifying outcome per discharge.
Require 10 paired cases, 80% issuance before outcome exclusions and a 10%
MAE reduction against both comparators. Reject increases in either
underprediction frequency or the 90th percentile of positive kWh shortfall
(including zeros). Repeat with receipts delayed 15 minutes. A changed
verdict needs prospective confirmation. These are conservative pilot
settings. No result automatically changes the product.
