// Offline pilot. Times are UTC milliseconds. Inputs are observations, never
// final session summaries backdated to when the car produced the first row.
const minute = 60_000;
const hour = 60 * minute;
const helsinki = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Europe/Helsinki' });

// Only completed discharge intervals have a measurable outcome. A later
// restart can invalidate an issuance, but must never erase the attempt.
export function discharges(edges) {
  const result = [];
  let stop;
  let separated = false;
  for (const edge of edges) {
    if (edge.kind === 'stop') {
      stop = edge;
      separated = false;
    } else if (edge.kind === 'disconnect' || edge.kind === 'departure') {
      separated = true;
    } else if (edge.kind === 'charge' && stop) {
      if (separated || edge.at - stop.at > hour) result.push([stop.at, edge.at]);
      stop = undefined;
    }
  }
  return result;
}

// Completed drives include sub-kilometre moves. Missing exact readings are
// null, even if the historical display could use an earlier observation.
export function outcome(start, end, drives, energy, loss) {
  const first = energy.get(start);
  const last = energy.get(end);
  if (loss || first == null || last == null || end <= start) return null;
  let km = 0;
  for (const drive of drives) {
    if (drive.start >= end) continue;
    if (drive.end == null) return null;
    if (drive.end <= start) continue;
    if (drive.start < start || drive.end > end || drive.km == null || drive.km < 0 || drive.loss) return null;
    km += drive.km;
  }
  return km > 0 ? { km, kwh: first - last } : null;
}

function pooled(drives, minimum) {
  let km = 0;
  let kwh = 0;
  for (const drive of drives) {
    if (drive.km == null || drive.km < minimum || drive.kwh == null || drive.loss) continue;
    km += drive.km;
    kwh += drive.kwh;
  }
  return km > 0 && kwh > 0 ? (1000 * kwh) / km : null;
}

// A snapshot of the ledger must be rebuilt from the visible prefix. Never
// substitute today's journal for an earlier windowSummary.
export function issue(target, at, observations, { delayed = false, days = 30, minimum = 3, stopAt } = {}) {
  const cutoff = at - (delayed ? 15 * minute : 0);
  const visible = observations.filter((row) => row.at <= at && row.received <= cutoff);
  const state = visible.findLast((row) => row.kind === 'state');
  // The last state reflects the observed connection, Gear and charge edges.
  // Never search backwards for a different state that would permit issuance.
  if (
    !state?.connected ||
    !state.parked ||
    state.charging ||
    state.truncated ||
    state.levelAt < state.lastEnd ||
    !Number.isFinite(state.levelAt) ||
    at - state.levelAt > 20 * minute ||
    state.levelAt > at
  )
    return null;
  // A pre-charge state can still be fresh after a short top-up. Require
  // the visible state to include the stop that anchored this attempt.
  if (target === 'everyday' && (!Number.isFinite(stopAt) || state.lastEnd !== stopAt || state.at < stopAt)) return null;
  const drives = visible.filter((row) => row.kind === 'drive' && row.start < at);
  const rolling = drives.filter((row) => row.start >= at - 720 * hour);
  const baseline = pooled(rolling, 1);
  const comparator = pooled(rolling, minimum);
  const date = new Date(helsinki.format(at) + 'T00:00:00Z');
  date.setUTCDate(date.getUTCDate() - (days - 1));
  const from = date.toISOString().slice(0, 10);
  if (target === 'continuous') {
    const training = drives.filter((row) => row.exact && helsinki.format(row.start) >= from);
    return { baseline, comparator, candidate: pooled(training, 50) };
  }
  const ledger = visible.findLast(
    (row) => row.kind === 'ledger' && row.at === at && row.from === from && row.cutoff === cutoff,
  );
  const candidate =
    ledger && !ledger.partial && ledger.aligned && ledger.batteryPer100 > 0 ? 10 * ledger.batteryPer100 : null;
  return { baseline, comparator, candidate };
}

function metrics(errors) {
  const n = errors.length;
  if (!n) return null;
  const sum = (fn) => errors.reduce((total, e) => total + fn(e), 0);
  const shortfall = errors.map((e) => Math.max(-e, 0)).sort((a, b) => a - b);
  return {
    mae: sum(Math.abs) / n,
    bias: sum((e) => e) / n,
    optimistic: sum((e) => Number(e < 0)) / n,
    p90: shortfall[Math.ceil(n * 0.9) - 1],
  };
}

// One target and one chronological block. Choose the baseline competitor
// before evaluation. Count abstentions before checking outcome quality.
export function score(target, attempts) {
  const seen = new Set();
  const errors = { candidate: [], baseline: [], comparator: [] };
  let issued = 0;
  for (const { group, rates, actual } of attempts) {
    if (rates?.candidate > 0) issued++;
    if (!actual || (target === 'continuous' && actual.km < 50) || seen.has(group)) continue;
    seen.add(group);
    if (!rates || !Object.keys(errors).every((key) => rates[key] > 0)) continue;
    for (const key of Object.keys(errors)) errors[key].push((rates[key] * actual.km) / 1000 - actual.kwh);
  }
  const candidate = metrics(errors.candidate);
  const baseline = metrics(errors.baseline);
  const comparator = metrics(errors.comparator);
  const paired = errors.candidate.length;
  const sparse = paired < 10 || issued < attempts.length * 0.8;
  const beats = (other) =>
    other.mae > 0 &&
    candidate.mae <= 0.9 * other.mae &&
    candidate.optimistic <= other.optimistic &&
    candidate.p90 <= other.p90;
  return {
    eligible: attempts.length,
    issued,
    scorableGroups: seen.size,
    paired,
    candidate,
    baseline,
    comparator,
    verdict: sparse ? 'insufficient' : beats(baseline) && beats(comparator) ? 'pass' : 'fail',
  };
}

// Blocks are chronological and fixed before inspecting outcomes. Never
// let a discharge contribute independent evidence on both sides of a cut.
export function pilot(target, blocks) {
  const groups = new Set(blocks[0].map((row) => row.group));
  if (blocks.length !== 2 || blocks[1].some((row) => groups.has(row.group))) {
    throw new Error('Expected two disjoint blocks');
  }
  const results = blocks.map((rows) => score(target, rows));
  return { results, passes: results.every((block) => block.verdict === 'pass') };
}

// Predictions are frozen separately from truth. The caller supplies complete
// chronological blocks, including every start at which no rate was available.
export function replay(target, blocks, settings) {
  let previous = -Infinity;
  for (const { at } of blocks.flat()) {
    if (!Number.isFinite(at) || at <= previous) throw new Error('Expected chronological starts');
    previous = at;
  }
  function run(delayed) {
    return pilot(
      target,
      blocks.map((rows) =>
        rows.map(({ group, at, stopAt, observations, actual }) => ({
          group,
          actual,
          rates: issue(target, at, observations, { ...settings, delayed, stopAt }),
        })),
      ),
    );
  }
  const primary = run(false);
  const sensitivity = run(true);
  return { primary, sensitivity, timingChanged: primary.passes !== sensitivity.passes };
}
