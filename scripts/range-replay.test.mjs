import assert from 'node:assert/strict';
import test from 'node:test';
import { discharges, issue, outcome, pilot, score, replay } from './range-replay.mjs';

const hour = 3600000;
const t = Date.parse('2026-03-30T00:00:00+03:00');
const state = {
  kind: 'state',
  connected: true,
  parked: true,
  charging: false,
  lastEnd: t - hour,
  at: t - 0.3 * hour,
  levelAt: t - 0.3 * hour,
  received: t - 0.3 * hour,
};
function drive(km, kwh, start = t - 2 * hour) {
  return { kind: 'drive', start, at: start + hour, received: start + hour, km, kwh, exact: true };
}

test('discharge starts after the final charging pause, unless interrupted', () => {
  const edges = [
    { kind: 'stop', at: 0 },
    { kind: 'charge', at: hour },
    { kind: 'stop', at: 2 * hour },
    { kind: 'charge', at: 4 * hour },
  ];
  assert.deepEqual(discharges(edges), [[2 * hour, 4 * hour]]);
  for (const kind of ['disconnect', 'departure']) {
    assert.deepEqual(discharges([edges[0], { kind, at: 1 }, ...edges.slice(1)]), [
      [0, hour],
      [2 * hour, 4 * hour],
    ]);
  }
});

test('one depletion includes preparation, parking and short moves, never bridges missing edges', () => {
  const energy = new Map([
    [0, 40],
    [1, 39],
    [3, 38],
    [10, 36],
  ]);
  const drives = [
    { start: 1, end: 3, km: 0.5 },
    { start: 5, end: 9, km: 12 },
  ];
  assert.deepEqual(outcome(0, 10, drives, energy, false), { km: 12.5, kwh: 4 });
  assert.equal(outcome(0, 10, drives, energy, true), null);
  assert.equal(outcome(0, 9, drives, energy, false), null);
  assert.equal(outcome(0, 10, [{ ...drives[0], km: null }], energy, false), null);
  assert.deepEqual(
    outcome(
      1,
      3,
      drives,
      new Map([
        [1, 39],
        [3, 40],
      ]),
      false,
    ),
    { km: 0.5, kwh: -1 },
  );
});

test('an open movement inside a discharge invalidates the whole distance', () => {
  const energy = new Map([
    [t, 50],
    [t + hour, 46],
  ]);
  const completed = { start: t, end: t + hour / 4, km: 7 };
  const open = { start: t + hour / 3, end: null, km: null };
  assert.equal(outcome(t, t + hour, [completed, open], energy, false), null);
  assert.deepEqual(outcome(t, t + hour, [completed, { ...open, start: t + hour }], energy, false), { km: 7, kwh: 4 });
});

test('a short top-up must be visible even when the delayed ledger and a previous state are ready', () => {
  const cutoff = t - hour / 4;
  const previous = { ...state, lastEnd: state.at };
  const charging = { ...state, at: t - hour / 6, received: t - hour / 6, charging: true };
  const stopped = { ...state, at: t, received: t, lastEnd: t, levelAt: t };
  const ledger = {
    kind: 'ledger',
    at: t,
    from: '2026-03-01',
    cutoff,
    received: cutoff,
    aligned: true,
    partial: false,
    batteryPer100: 25,
  };
  const history = [previous, charging, stopped, ledger, { ...ledger, cutoff: t, received: t }];
  assert.equal(issue('everyday', t, history, { stopAt: t }).candidate, 250);
  const rates = issue('everyday', t, history, { stopAt: t, delayed: true });
  assert.equal(rates, null);
  const block = score('everyday', [{ group: 1, rates, actual: { km: 10, kwh: 2 } }]);
  assert.equal(block.eligible, 1);
  assert.equal(block.issued, 0);
  assert.equal(issue('everyday', t, [previous, ledger], { stopAt: previous.at, delayed: true }).candidate, 250);
});

test('freeze receipt and event times, including delayed observations and signed gains', () => {
  const past = [
    state,
    drive(60, 12),
    drive(10, -1),
    drive(2, 1),
    drive(60, 30, t),
    { ...drive(60, 30), received: t + 1 },
  ];
  assert.deepEqual(issue('continuous', t, past), { baseline: 12000 / 72, comparator: 11000 / 70, candidate: 200 });
  const late = { ...drive(60, 6), received: t };
  assert.equal(issue('continuous', t, [...past, late]).candidate, 150);
  assert.equal(issue('continuous', t, [...past, late], { delayed: true }).candidate, 200);
  assert.equal(issue('continuous', t, [...past, { ...state, at: t, received: t, parked: false }]), null);
  assert.equal(issue('continuous', t, [{ ...state, levelAt: t - hour }]), null);
});

test('Helsinki calendar window crosses DST and excludes the preceding date', () => {
  const first = Date.parse('2026-03-01T00:00:00+02:00');
  const past = [{ ...state, lastEnd: state.at }, drive(50, 10, first), drive(50, 20, first - 1)];
  assert.equal(issue('continuous', t, past).candidate, 200);
  assert.equal(issue('continuous', t, past).baseline, 300);
  const ledger = {
    kind: 'ledger',
    at: t,
    from: '2026-03-01',
    cutoff: t,
    received: t,
    aligned: true,
    partial: false,
    batteryPer100: 25,
  };
  assert.equal(issue('everyday', t, [...past, ledger], { stopAt: state.at }).candidate, 250);
  for (const change of [{ partial: true }, { aligned: false }, { from: '2026-03-02' }, { cutoff: t + 1 }]) {
    assert.equal(issue('everyday', t, [...past, { ...ledger, ...change }], { stopAt: state.at }).candidate, null);
  }
  assert.equal(issue('everyday', t, [...past, ledger], { delayed: true, stopAt: state.at }).candidate, null);
});

test('count all starts, pair identical outcomes once, and stop on sparse or optimistic results', () => {
  const row = { rates: { baseline: 230, comparator: 220, candidate: 200 }, actual: { km: 60, kwh: 12 } };
  const block = Array.from({ length: 10 }, (_, group) => ({ ...row, group }));
  const later = block.map((r) => ({ ...r, group: r.group + 10 }));
  assert.equal(pilot('continuous', [block, later]).passes, true);
  assert.throws(() => pilot('everyday', [block, block]), /disjoint/);
  const absent = { ...row, group: 0, rates: null };
  assert.equal(score('continuous', [absent, ...block]).paired, 9);
  assert.equal(score('continuous', [...block, absent, absent, absent]).verdict, 'insufficient');
  assert.equal(
    score(
      'continuous',
      block.map((r) => ({ ...r, actual: { km: 49, kwh: 10 } })),
    ).paired,
    0,
  );
  const optimistic = block.map((r) => ({ ...r, rates: { ...r.rates, candidate: 199 } }));
  assert.equal(pilot('everyday', [block, optimistic.map((r) => ({ ...r, group: r.group + 10 }))]).passes, false);
  assert.equal(score('everyday', optimistic).candidate.optimistic, 1);
});

test('replay both targets and detect when delayed receipt changes the verdict', () => {
  function block(offset) {
    return Array.from({ length: 10 }, (_, i) => {
      const group = offset + i;
      const at = t + group * hour;
      const observations = [
        { ...state, at, received: at, levelAt: at, lastEnd: at },
        drive(60, 12, at - 4 * hour),
        drive(5, 2, at - 2 * hour),
        {
          kind: 'ledger',
          at,
          received: at,
          from: '2026-03-01',
          cutoff: at,
          aligned: true,
          partial: false,
          batteryPer100: 20,
        },
      ];
      const actual = outcome(
        at,
        at + hour,
        [{ start: at, end: at + hour, km: 60 }],
        new Map([
          [at, 55],
          [at + hour, 43],
        ]),
        false,
      );
      return { at, stopAt: at, group, observations, actual };
    });
  }
  assert.throws(() => replay('continuous', [block(10), block(0)]), /chronological/);
  for (const target of ['continuous', 'everyday']) {
    const result = replay(target, [block(0), block(10)], { minimum: 3 });
    assert.equal(result.primary.passes, true);
    assert.equal(result.sensitivity.results[0].issued, 0);
    assert.equal(result.timingChanged, true);
  }
});
