import { describe, expect, it } from 'vitest';
import type { ActivityDay, ActivityItem, ActivityPage, ChargeDetail } from 'telemetry-web-api-client';
import { stops, selectedIndex } from '../next-charge/goal.js';
import { archiveBounds, collect, reach, day, show, periodTime, isShort, type Journal } from './data.js';
import { costGroups, costOf, windowSummary } from './reports.js';
import { energySearch, historySearch } from './search.js';
import { buildStays, chargeText, power, powerDrop } from './stays.js';

const at = (minute: number) => new Date(Date.parse('2026-11-24T04:30:00Z') + minute * 60000).toISOString();
function item(
  kind: ActivityItem['event']['kind'],
  begin: number,
  finish: number | null,
  a: number | null,
  b: number | null,
  kwh: number | null,
): ActivityItem {
  const start = at(begin),
    end = finish === null ? null : at(finish);
  return {
    origin: null,
    destination: null,
    defrost_at: null,
    heater_at: null,
    hvac_at: null,
    precondition_at: null,
    sentry_at: null,
    mean_outside_c: null,
    event: {
      kind,
      start,
      end,
      state: end ? 'ended' : 'in_progress',
      data_loss: false,
      portions: [],
      values: {
        distance_km: kind === 'drive' ? 25 : null,
        energy_change_kwh: kwh,
        soc_start_percent: a === null ? null : { at: start, value: a },
        soc_end_percent: b !== null && end ? { at: end, value: b } : null,
        temperature_start_c: null,
        temperature_end_c: null,
      },
    },
  };
}
function charge(rates: number[], minutes = 5): ChargeDetail {
  const intervals = rates.map((v, i) => ({
    from: at(minutes * i),
    to: at(minutes * (i + 1)),
    kwh: (v * minutes) / 60,
  }));
  return {
    intervals,
    event: item('charge', 0, minutes * rates.length, 50, 80, 22).event,
    grid_complete: true,
    grid_decreased: false,
    pauses: 0,
    place: 'home',
    mode: 'ac',
    dc_kw: [],
    ac_power: [],
    energy_start: null,
    energy_end: null,
    efficiency_percent: null,
    grid_kwh: null,
    soc_percent: [],
    module_min: null,
    module_max: null,
    peak: null,
    cost: { state: 'missing' },
  };
}
function dateRow(date: string): ActivityDay {
  return {
    date,
    from: date + 'T00:00:00Z',
    to: date + 'T23:59:59Z',
    driving_kwh: 0,
    parked_kwh: 0,
    unassigned_kwh: 0,
    measured: false,
    incomplete: false,
    overnight: null,
    home: { grid_kwh: 0, euros: 0, priced_kwh: 0, incomplete: false, matched_gain_kwh: 0, matched_grid_kwh: 0 },
  };
}
function report(items: ActivityItem[], days: ActivityDay[] = []): Journal {
  return {
    items: items.slice().reverse(),
    days,
    from: '2026-11-01',
    end: '2026-11-27',
    earlier: true,
    latest: at(300),
    capacity: 75,
    cut: false,
    truncated: false,
  };
}

describe('local archive and meaningful direct links', () => {
  it('uses the Helsinki day across both time changes and midnight', () => {
    expect(day('2026-03-28T22:00:00Z')).toBe('2026-03-29');
    expect(day('2026-10-25T01:00:00Z')).toBe('2026-10-25');
    expect(periodTime('2026-11-23T23:15:00Z', '2026-11-24T00:53:00Z')).toBe('1:15 – 2:53');
    expect(archiveBounds('2026-11-27', { kuukausi: '2026-10' })).toMatchObject({ days: 31, end: '2026-10-31' });
    expect(archiveBounds('2026-11-27', { kuukausi: '2024-02' }).days).toBe(29);
    expect(archiveBounds('2026-11-27', { kuukausi: '2026-11' }).days).toBe(27);
    expect(archiveBounds('2026-11-27', { kuukausi: '2027-01' }).days).toBe(30);
    expect(archiveBounds('2026-11-27', { sivu: 2 }).from).toBe('2026-09-29');
  });
  it('drops invalid filters and calendar inputs', () => {
    expect(historySearch({ kuukausi: '2026-13', lyhyet: '1', sivu: -1 })).toEqual({});
    expect(historySearch({ kuukausi: '2026-07', sivu: 2, lyhyet: true, extra: 'x' })).toEqual({
      kuukausi: '2026-07',
      sivu: 2,
      lyhyet: true,
    });
    expect(energySearch({ jakso: '90d', osa: 'drive', extra: 'ignored' })).toEqual({ jakso: '90d', osa: 'drive' });
    expect(energySearch({ jakso: '7', osa: 'unknown-event' })).toEqual({});
  });
  it('merges evidence on the same drive across page boundaries', () => {
    const drive = item('drive', 0, 30, 50, 40, -7.5);
    const page: ActivityPage = {
      generated_at: at(150),
      earlier: false,
      truncated: false,
      days: [],
      gaps: { items: [], truncated: false },
      items: [{ ...drive, destination: 'work' }],
      usable_kwh: 75,
    };
    const earlier = { ...page, items: [{ ...drive, origin: 'home' as const }], truncated: true };
    const result = collect([page, earlier], '2026-11-24', '2026-11-27');
    expect(result?.items).toHaveLength(1);
    expect(result?.items[0]).toMatchObject({ origin: 'home', destination: 'work' });
    expect(result?.cut).toBe(true);
    expect(isShort(drive)).toBe(false);
    drive.event.values.distance_km = 0.99;
    expect(isShort(drive)).toBe(true);
  });
});

describe('battery and charging', () => {
  it('keeps the existing value as a detent and avoids phantom kilometres', () => {
    const levels = stops(56.5);
    expect(levels).toEqual([56.5, 60, 70, 80, 90, 100]);
    expect(selectedIndex(levels, null)).toBe(3);
    expect(selectedIndex(stops(85), null)).toBe(0);
    expect(stops(100)).toEqual([100]);
    expect(stops(0)).toHaveLength(11);
    expect(reach(null, 200)).toBeNull();
    expect(reach(45, -1)).toBeNull();
    expect(reach(45, 0)).toBeNull();
    expect(reach(45, 200)).toBe(225);
    expect(show(59.095 - 55, 'kWh', 2)).toBe('4,1 kWh');
  });
  it('excludes the charging gain and keeps incomplete drain unknown', () => {
    const before = item('parked', 0, 30, 41, 40, -0.75);
    const boost = item('charge', 30, 120, 40, 80, 30);
    const after = item('parked', 120, 150, 80, 79, -0.75);
    const [s] = buildStays(report([before, boost, after]), true);
    expect(s).toMatchObject({ points: 2, kwh: 1.5, start: at(0), end: at(150) });
    expect(s?.charges).toHaveLength(1);
    after.event.values.energy_change_kwh = null;
    expect(buildStays(report([before, boost, after]), true)[0]?.kwh).toBeNull();
  });
  it('filters only completed stays shorter than fifteen minutes', () => {
    expect(buildStays(report([item('parked', 0, 14, 55, 54, -0.7)]), true)).toHaveLength(0);
    expect(buildStays(report([item('parked', 0, 15, 55, 54, -0.7)]), true)).toHaveLength(1);
    const open = item('parked', 295, null, null, null, null);
    expect(buildStays(report([open]), true)[0]).toMatchObject({ end: null, points: null, kwh: null });
    expect(buildStays(report([open]), false)).toHaveLength(0);
  });
  it('recognises sustained power loss from actual meter intervals, tolerating short noise', () => {
    const c = charge([11, 10.8, 10.9, 7.4, 7.3, 7.2]);
    expect(power(c.intervals)).toBeCloseTo(9.1);
    expect(chargeText(c)).toBe('10,9 → 7,3 kW');
    expect(powerDrop(c)?.at).toBe(Date.parse(at(15)));
    expect(powerDrop(charge([10.8, 11, 11, 11, 11, 7.3]))).toBeNull();
    expect(powerDrop(charge([11, 11, 11, 10.4, 10.3, 10.5]))).toBeNull();
    expect(powerDrop({ ...c, pauses: 1 })).toBeNull();
    expect(powerDrop({ ...c, grid_decreased: true })).toBeNull();
    expect(powerDrop({ ...c, place: 'work' })).toBeNull();
    expect(powerDrop({ ...c, grid_complete: false })).toBeNull();
    expect(powerDrop({ ...c, mode: 'dc' })).toBeNull();
    expect(power([])).toBeNull();
  });
});

describe('rolling measurements', () => {
  it('respects signed prices and never prices uncovered electricity', () => {
    const a = dateRow('2026-11-23'),
      b = dateRow('2026-11-24');
    if (!a.home || !b.home) throw new Error('test data');
    expect(costOf([a]).amount).toBeNull();
    a.home.grid_kwh = 1;
    a.home.priced_kwh = 1;
    a.home.euros = -0.09;
    b.home.grid_kwh = 3;
    b.home.priced_kwh = 3;
    b.home.euros = 0.45;
    const priced = costOf([a, b]);
    expect(priced.rate).toBeCloseTo(9);
    expect(priced.amount).toBeCloseTo(0.36);
    b.home.incomplete = true;
    expect(costOf([a, b]).rate).toBeNull();
    expect(costOf([a, b]).partial).toBe(true);
    expect(costGroups([a, b], 90)).toHaveLength(1);
  });
  it('only includes overnight pairs fully within the range', () => {
    const d = dateRow('2026-11-25');
    d.overnight = { from: '2026-11-16T21:59:00Z', driving_kwh: 0, parked_kwh: 1.25, unassigned_kwh: 0 };
    d.measured = true;
    d.driving_kwh = 5;
    const journal = report([], [dateRow('2026-11-01'), d]);
    expect(windowSummary(journal, 7).total).toBe(5);
    expect(windowSummary(journal, 30).total).toBe(6.25);
    expect(windowSummary(journal, 7).per100).toBeNull();
  });
});
