import { describe, expect, it } from 'vitest';
import type {
  ActivityDay,
  ActivityItem,
  ActivityPage,
  ChargeDetail,
  CalendarSeries,
  SinceChargeView,
} from 'telemetry-web-api-client';
import { stops, selectedIndex } from '../next-charge/goal.js';
import {
  archiveBounds,
  archiveDate,
  archiveTime,
  collect,
  reach,
  day,
  show,
  periodTime,
  tripHeading,
  tripName,
  isShort,
  type Journal,
} from './data.js';
import { costGaps, costGroups, costOf, windowSummary } from './reports.js';
import { energySearch, historySearch } from './search.js';
import { usageValues } from './Usage.js';
import { probeTime } from './Plot.js';
import {
  buildStays,
  chargeText,
  stayArea,
  stayDrives,
  stayName,
  power,
  powerDrop,
  parkingDots,
  liveUse,
  outsideDuring,
} from './stays.js';

const at = (minute: number) => new Date(Date.parse('2026-11-24T04:30:00Z') + minute * 60000).toISOString();
it('prefixes Helsinki dates with a weekday and keeps relative terms across midnight', () => {
  const today = '2026-12-16';
  expect(archiveDate(today, today)).toBe('Tänään Keskiviikko 16.12.');
  expect(archiveDate('2026-12-15', today)).toBe('Eilen Tiistai 15.12.');
  expect(archiveDate('2026-12-14', today)).toBe('Maanantai 14.12.');
  expect(archiveTime('2026-12-15T21:40:00Z', '2026-12-15T22:32:00Z', today)).toBe(
    'Eilen Tiistai 15.12. 23:40 – Tänään Keskiviikko 16.12. 0:32',
  );
  expect(archiveTime('2026-12-15T22:00:00Z', null, today)).toBe('Tänään Keskiviikko 16.12. 0:00 alkaen');
});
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
    parking_before: null,
    parking_after: null,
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
    usage: [],
    incomplete: false,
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
  it('reads the outside temperature inside a stay even when event boundaries have none', () => {
    const [stay] = buildStays(report([item('parked', 10, 45, 50, 49, -0.7)]), true);
    if (!stay) throw new Error('test data');
    expect(outsideDuring(stay, samples([9, null, 8], [0, 30, 50]))).toBeNull();
    expect(outsideDuring(stay, samples([9, 0, 8], [0, 30, 50]))).toBe('0 °C');
    expect(outsideDuring(stay, samples([9, 3, 1, 8], [0, 20, 35, 50]))).toBe('3 → 1 °C');
  });
  it('uses only parking-side readings from the adjacent drives to name a stay', () => {
    const arrival = item('drive', 0, 25, 65, 60, -3);
    const parked = item('parked', 25, 90, 60, 60, 0);
    const departure = item('drive', 90, 115, 60, 55, -3);
    arrival.destination = 'home';
    departure.origin = 'home';
    const stay = () => buildStays(report([arrival, parked, departure]), false)[0]?.place;
    expect(stay()).toBeNull();
    departure.parking_before = 'work';
    expect(stay()).toBe('work');
    arrival.parking_after = 'favorite';
    expect(stay()).toBe('work');
    departure.parking_before = null;
    expect(stay()).toBe('favorite');
    parked.origin = 'home';
    expect(stay()).toBe('home');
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
    expect(priced.partial).toBe(false);
    expect(costGaps(priced)).toEqual([]);
    b.home.priced_kwh = 2;
    expect(costOf([a, b]).rate).toBeCloseTo(12);
    expect(costOf([a, b]).partial).toBe(true);
    expect(costGroups([a, b], 90)).toHaveLength(1);
  });
  it('names a measurement gap and a missing price separately', () => {
    const d = dateRow('2026-11-24');
    if (!d.home) throw new Error('test data');
    const meter = 'Verkosta ladatun energian mittaus on vajaa.';
    Object.assign(d.home, { grid_kwh: 3, priced_kwh: 3, euros: 0.3, incomplete: true });
    expect(costOf([d])).toMatchObject({ amount: 0.3, partial: true, meterPartial: true, pricePartial: false });
    expect(costGaps(costOf([d]))).toEqual([meter]);
    d.home.priced_kwh = 1;
    expect(costGaps(costOf([d]))).toEqual(['Hinnoiteltu 1 kWh / 3 kWh.', meter]);
    Object.assign(d.home, { priced_kwh: 0, euros: 0, incomplete: false });
    expect(costOf([d])).toMatchObject({ amount: null, meterPartial: false, pricePartial: true });
    expect(costGaps(costOf([d]))).toEqual(['Latauksen hinta puuttuu.']);
  });
  it('prices measured use with matching losses and the rate of the priced share', () => {
    const d = dateRow('2026-11-24');
    d.incomplete = true;
    d.home = { grid_kwh: 10, priced_kwh: 5, euros: 0.5, matched_grid_kwh: 10, matched_gain_kwh: 8, incomplete: true };
    d.usage = [
      { from: at(0), allocation: { kind: 'drive', start: at(0) }, kwh: 4 },
      { from: at(60), allocation: { kind: 'parked', start: at(60) }, kwh: 1 },
    ];
    const journal = report([item('drive', 0, 60, 78, 72, -4)], [d]);
    expect(windowSummary(journal, 30)).toMatchObject({ partial: true, driveOnly: false, per100: 2.5 });
    d.home.priced_kwh = 0;
    expect(windowSummary(journal, 30).per100).toBeNull();
  });
  it('keeps interrupted drive energy in the subtotal but out of the whole-drive rate', () => {
    const d = dateRow('2026-11-24');
    const interrupted = item('drive', 70, 90, 72, 68, -3);
    interrupted.event.data_loss = true;
    d.home = { grid_kwh: 10, priced_kwh: 10, euros: 1, matched_grid_kwh: 10, matched_gain_kwh: 8, incomplete: false };
    d.usage = [
      { from: at(0), allocation: { kind: 'drive', start: at(0) }, kwh: 4 },
      { from: at(70), allocation: { kind: 'unknown' }, kwh: 3 },
    ];
    const journal = report([item('drive', 0, 60, 78, 72, -4), interrupted], [d]);
    expect(windowSummary(journal, 7)).toMatchObject({ total: 7, other: 3, estimateKm: 25, driveOnly: true, per100: 2 });
  });
  it('marks partial loss evidence independently of complete pricing', () => {
    const days = Array.from({ length: 7 }, (_, i) => dateRow('2026-11-' + String(21 + i)));
    const [first, second] = days;
    if (!first || !second) throw new Error('test data');
    first.home = {
      grid_kwh: 10,
      priced_kwh: 10,
      euros: 1,
      matched_grid_kwh: 10,
      matched_gain_kwh: 8,
      incomplete: false,
    };
    second.home = {
      grid_kwh: 30,
      priced_kwh: 30,
      euros: 3,
      matched_grid_kwh: 0,
      matched_gain_kwh: 0,
      incomplete: false,
    };
    first.usage = [{ from: first.from, allocation: { kind: 'parked', start: first.from }, kwh: 1 }];
    const summary = windowSummary(report([], days), 7);
    expect(summary.partial).toBe(false);
    expect(summary.charge).toMatchObject({ amount: 4, rate: 10, efficiency: 0.8, partial: false, partialLoss: true });
    expect(costOf([first]).partialLoss).toBe(false);
  });
  it('only includes overnight pairs fully within the range', () => {
    const d = dateRow('2026-11-25');
    d.usage = [
      { from: '2026-11-16T21:59:00Z', allocation: { kind: 'parked', start: '2026-11-16T21:59:00Z' }, kwh: 1.25 },
      { from: d.from, allocation: { kind: 'drive', start: d.from }, kwh: 5 },
    ];
    const journal = report([], [dateRow('2026-11-01'), d]);
    expect(windowSummary(journal, 7).total).toBe(5);
    expect(windowSummary(journal, 30).total).toBe(6.25);
    expect(windowSummary(journal, 7).per100).toBeNull();
  });
});

function samples(values: readonly (number | null)[], times: readonly number[]): CalendarSeries {
  return {
    as_of: null,
    latest: null,
    truncated: false,
    history: values.map((value, i) => ({ created_at: at(times[i] ?? 0), received_at: at(times[i] ?? 0), value })),
  };
}

describe('reviewed measurement boundaries', () => {
  it('distinguishes a missing component from a genuinely measured zero in an interrupted window', () => {
    const date = dateRow('2026-11-24');
    const movement = item('drive', 0, 60, 78, 72, -4);
    date.usage = [{ allocation: { kind: 'drive', start: at(0) }, from: at(0), kwh: 4 }];
    date.incomplete = true;
    const journal = report([movement], [date]);
    const summary = usageValues(journal, 7, undefined);
    expect(summary.all.parked).toBeNull();
    expect(summary.all.drive).toBe(4);
    expect(summary.pct('drive')).toBe(100);
    expect(summary.pct('parked')).toBeNull();
    expect(summary.distance).toBeNull();
    expect(summary.partial).toBe(true);
    date.usage.push({ allocation: { kind: 'parked', start: at(60) }, from: at(60), kwh: 0 });
    const observed = usageValues(journal, 7, undefined);
    expect(observed.all.parked).toBe(0);
    expect(observed.pct('drive')).toBe(100);
    expect(observed.pct('parked')).toBe(0);
    expect(observed.distance).toBeNull();
  });
  it.each([7, 30, 90, 365])('uses measured kWh as the denominator on a partial %i-day report', (n) => {
    const d = dateRow('2026-11-24');
    d.incomplete = true;
    d.usage = [
      { from: at(0), allocation: { kind: 'drive', start: at(0) }, kwh: 5 },
      { from: at(60), allocation: { kind: 'parked', start: at(60) }, kwh: 3 },
      { from: at(90), allocation: { kind: 'unknown' }, kwh: 2 },
    ];
    const v = usageValues(report([], [d]), n, undefined);
    expect(v.partial).toBe(true);
    expect([v.pct('drive'), v.pct('parked'), v.pct('unknown')]).toEqual([50, 30, 20]);
    expect(usageValues(report([], []), n, undefined).pct('drive')).toBeNull();
  });
  it('shows measured shares on a partial since-charge report without extrapolating distance', () => {
    const since: SinceChargeView = {
      charge: { start: at(-60), end: at(0), state: 'ended', added_kwh: 8, data_loss: false },
      first: { at: at(0), value: 30 },
      last: { at: at(600), value: 25 },
      reading_count: 8,
      covered_km: 20,
      drive_kwh: -4,
      parking_kwh: -1,
      net_kwh: -5,
      unassigned_kwh: null,
      wh_per_km: 200,
      generated_at: at(600),
      to: at(600),
      drives: [],
      parking: [],
      unassigned: [],
      status: null,
      truncated: true,
      gaps: { truncated: false, items: [] },
    };
    const partial = usageValues(report([]), 0, since);
    expect(partial.partial).toBe(true);
    expect(partial.pct('drive')).toBe(80);
    expect(partial.distance).toBeNull();
    const complete = usageValues(report([]), 0, { ...since, truncated: false });
    expect(complete.pct('parked')).toBe(20);
    expect(complete.distance).toBe(5);
    const broken = usageValues(report([]), 0, { ...since, truncated: false, gaps: { items: [], truncated: true } });
    expect(broken.pct('parked')).toBe(20);
    expect(usageValues(report([]), 0, { ...since, net_kwh: -7 }).pct('drive')).toBeNull();
    expect(usageValues(report([]), 0, { ...since, parking_kwh: 1, net_kwh: -3 }).pct('drive')).toBeNull();
    expect(broken.distance).toBeNull();
  });
  it('retains breaks even when a calendar sample has exactly the same timestamp as a charge sample', () => {
    const c = charge([11, 11, 11]);
    c.soc_percent = [
      { at: at(0), value: 50, join: false },
      { at: at(15), value: 54, join: false },
    ];
    const [s] = buildStays(report([{ ...item('charge', 0, 15, 50, 54, 3), event: c.event }]), false);
    if (!s) throw new Error('test stay');
    const rows = samples([50, 54], [0, 15]);
    const dots = parkingDots(s, [c], rows);
    expect(dots.map((dot) => dot.join)).toEqual([false, false]);
    expect(dots[1]?.charging).toBe(false);
    const knownGap = parkingDots(s, [], rows, {
      truncated: false,
      items: [{ from: at(4), to: at(6), kind: 'zmq_shortfall', count: { of: 'messages', value: 1 } }],
    });
    expect(knownGap[1]?.join).toBe(false);
  });
  it('never counts an unmeasured earlier segment or a missing live tail as zero', () => {
    const pre = item('parked', 0, 15, 45, 44, -0.75);
    const boost = item('charge', 15, 60, 44, 80, 27);
    const tail = item('parked', 60, null, null, null, null);
    for (const hasPair of [true, false]) {
      const first = hasPair ? pre : item('parked', 0, 15, null, null, null);
      const [s] = buildStays(report([first, boost, tail]), true);
      if (!s) throw new Error('test stay');
      expect(liveUse(s, samples([80], [60]), s.points)).toBeNull();
      expect(liveUse(s, samples([45], [60]), s.kwh)).toBeNull();
      expect(liveUse(s, samples([80, 79], [60, 90]), s.points)).toBe(hasPair ? 2 : null);
      expect(liveUse(s, samples([45, 44], [60, 90]), s.kwh)).toBe(hasPair ? 1.75 : null);
      expect(liveUse(s, samples([45, null, 44], [60, 70, 90]), s.kwh)).toBeNull();
    }
    const [justTail] = buildStays(report([boost, tail]), true);
    if (!justTail) throw new Error('test stay');
    expect(liveUse(justTail, samples([45, 44], [60, 90]), justTail.kwh)).toBe(1);
  });
  it('uses the containing power and energy interval while gaps have no cursor reading', () => {
    const intervals = [
      { at: 0, end: 15, value: 10.9 },
      { at: 15, end: 30, value: 7.3 },
      { at: 35, end: 45, value: 7.2 },
    ];
    const times = [0, 15, 35];
    expect(probeTime(times, intervals, 14)).toBe(0);
    expect(probeTime(times, intervals, 15)).toBe(15);
    expect(probeTime(times, intervals, 30)).toBeNull();
    expect(probeTime(times, intervals, 34)).toBeNull();
    expect(probeTime(times, intervals, 45)).toBe(35);
    expect(probeTime(times, [], 14)).toBe(15);
  });
});

it('ranks an opening-midnight drive by its in-range energy but withholds unmatched distance ratios', () => {
  const first = '2026-11-30T22:00:00Z';
  const crossing = item('drive', 0, 45, 79, 69, -7.5);
  crossing.event.start = '2026-11-30T21:40:00Z';
  crossing.event.end = '2026-11-30T22:25:00Z';
  const later = item('drive', 55, 70, 69, 63, -4);
  later.event.start = '2026-12-01T05:30:00Z';
  later.event.end = '2026-12-01T05:45:00Z';
  later.event.values.distance_km = 20;
  const dates = Array.from({ length: 7 }, (_, i) => dateRow('2026-12-0' + String(i + 1)));
  const opening = dates[0];
  if (!opening?.home) throw new Error('test data');
  opening.from = first;
  opening.home = {
    grid_kwh: 10,
    matched_grid_kwh: 10,
    matched_gain_kwh: 9,
    priced_kwh: 10,
    euros: 1,
    incomplete: false,
  };
  opening.usage = [
    { allocation: { kind: 'drive', start: crossing.event.start }, from: '2026-11-30T21:55:00Z', kwh: 2.5 },
    { allocation: { kind: 'drive', start: crossing.event.start }, from: first, kwh: 5 },
    { allocation: { kind: 'parked', start: crossing.event.end }, from: crossing.event.end, kwh: 1 },
    { allocation: { kind: 'drive', start: later.event.start }, from: later.event.start, kwh: 4 },
  ];
  const journal = {
    ...report([crossing, later], dates),
    from: '2026-12-01',
    end: '2026-12-07',
    latest: '2026-12-07T06:00:00Z',
  };
  const current = usageValues(journal, 7, undefined);
  expect(current.count).toBe(2);
  expect(current.all.drive).toBe(9);
  expect(current.total).toBe(10);
  expect(current.trips.map(current.rideAmount)).toEqual([4, 5]);
  expect(current.km).toBeNull();
  expect(current.distance).toBeNull();
  const estimate = windowSummary(journal, 7);
  expect(estimate).toMatchObject({ driveOnly: true, estimateKm: 20, batteryPer100: 20 });
  expect(estimate.per100).toBeCloseTo(2 / 0.9);
});

describe('energy measured before the rolling window opens', () => {
  function earlyDrive(firstPair: string, initialKwh = 1) {
    const first = '2026-11-30T22:00:00Z'; // 1 December, midnight in Helsinki
    const early = item('drive', 0, 24, 78, 71, -(initialKwh + 4));
    early.event.start = '2026-11-30T22:01:00Z';
    early.event.end = '2026-11-30T22:25:00Z';
    const later = item('drive', 55, 70, 69, 63, -4);
    later.event.start = '2026-12-01T05:30:00Z';
    later.event.end = '2026-12-01T05:45:00Z';
    later.event.values.distance_km = 20;
    const days = Array.from({ length: 7 }, (_, i) => dateRow('2026-12-0' + String(i + 1)));
    const opening = days[0];
    if (!opening) throw new Error('test data');
    opening.from = first;
    opening.home = {
      grid_kwh: 10,
      matched_grid_kwh: 10,
      matched_gain_kwh: 9,
      priced_kwh: 10,
      euros: 1,
      incomplete: false,
    };
    opening.usage = [
      { allocation: { kind: 'drive', start: early.event.start }, from: firstPair, kwh: initialKwh },
      { allocation: { kind: 'drive', start: early.event.start }, from: '2026-11-30T22:03:00Z', kwh: 4 },
      { allocation: { kind: 'parked', start: early.event.end }, from: early.event.end, kwh: 1 },
      { allocation: { kind: 'drive', start: later.event.start }, from: later.event.start, kwh: 4 },
    ];
    const journal = {
      ...report([early, later], days),
      from: '2026-12-01',
      end: '2026-12-07',
      latest: '2026-12-07T06:00:00Z',
    };
    return { usage: usageValues(journal, 7, undefined), summary: windowSummary(journal, 7) };
  }

  it.each([1, 0])(
    'retains the in-range energy but withholds distance if the first pair (%s kWh) is excluded',
    (initialKwh) => {
      const { usage, summary } = earlyDrive('2026-11-30T21:59:00Z', initialKwh);
      expect(usage.count).toBe(2);
      expect(usage.trips.map(usage.rideAmount)).toEqual([4, 4]);
      expect(usage.trips.map(usage.hasPartialDrive)).toEqual([false, true]);
      expect(usage.all.drive).toBe(8);
      expect(usage.total).toBe(9);
      expect(usage.km).toBeNull();
      expect(usage.distance).toBeNull();
      expect(summary).toMatchObject({ driveOnly: true, estimateKm: 20, batteryPer100: 20 });
      expect(summary.per100).toBeCloseTo(2 / 0.9);
    },
  );

  it('keeps both whole distances when even the pre-departure pair is in range', () => {
    const { usage, summary } = earlyDrive('2026-11-30T22:00:00Z');
    expect(usage.trips.map(usage.rideAmount)).toEqual([4, 5]);
    expect(usage.trips.map(usage.hasPartialDrive)).toEqual([false, false]);
    expect(usage.km).toBe(45);
    expect(usage.distance).toBeCloseTo(5);
    expect(summary.batteryPer100).toBeCloseTo((10 * 100) / 45);
    expect(summary.gridPer100).toBeCloseTo((10 * 100) / 45 / 0.9);
    expect(summary.per100).toBeCloseTo(((10 * 100) / 45 / 0.9) * 0.1);
  });
});

it('only names a route with both places, keeping one known place as context', () => {
  const trip = item('drive', 0, 20, 70, 68, -1);
  expect(tripHeading(trip)).toEqual({ title: '6:30 – 6:50', detail: '' });
  expect(tripHeading({ ...trip, origin: 'home' })).toEqual({ title: '6:30 – 6:50', detail: 'Lähtö kotoa' });
  expect(tripHeading({ ...trip, destination: 'home' }, '2026-11-25')).toEqual({
    title: '6:30 – 6:50',
    detail: 'Eilen · Paluu kotiin',
  });
  expect(tripHeading({ ...trip, origin: 'work', destination: 'home' })).toEqual({
    title: 'Töistä kotiin',
    detail: '6:30 – 6:50',
  });
  expect(tripHeading({ ...trip, origin: 'favorite', destination: 'home' }).title).toBe('Suosikki → Koti');
});

it('names a trip with one known place without a placeholder for the other', () => {
  const trip = item('drive', 0, 20, 70, 68, -1);
  expect(tripName(trip)).toBe('Ajo');
  const oneSided = (['home', 'work', 'favorite'] as const).flatMap((known) => [
    { ...trip, origin: known },
    { ...trip, destination: known },
  ]);
  const labels = [
    'Lähtö kotoa',
    'Paluu kotiin',
    'Lähtö työpaikalta',
    'Matka töihin',
    'Lähtö suosikista',
    'Saapuminen suosikkiin',
  ];
  expect(oneSided.map((t) => tripName(t))).toEqual(labels);
  expect(oneSided.map((t) => tripHeading(t).detail)).toEqual(labels);
  expect(tripName({ ...trip, origin: 'favorite', destination: 'home' })).toBe('Suosikki → Koti');
});

it.each([
  [null, null, 'Kamppi', 'Turku', 'Kamppi → Turku'],
  [null, null, 'Kamppi', 'Kamppi', 'Kamppi'],
  [null, null, 'Kamppi', null, 'Lähtöpaikka · Kamppi'],
  [null, null, null, 'Turku', 'Määränpää · Turku'],
  [null, null, null, null, 'Ajo'],
  ['home', null, 'Pasila', 'Kamppi', 'Koti → Kamppi'],
  [null, 'work', 'Kamppi', 'Pasila', 'Kamppi → Työpaikka'],
  ['home', 'work', 'Pasila', 'Kamppi', 'Kotoa töihin'],
  ['work', 'home', null, null, 'Töistä kotiin'],
  ['home', 'home', null, null, 'Koti'],
  [null, 'favorite', null, 'Turku', 'Määränpää · Turku'],
  ['favorite', 'favorite', 'Kamppi', null, 'Kamppi → Suosikki'],
] as const)('names %s and %s with the areas %s and %s as %s', (origin, destination, from, to, name) => {
  const trip = { ...item('drive', 0, 20, 70, 68, -1), origin, destination };
  expect(tripName(trip, { origin_area: from, destination_area: to })).toBe(name);
});

it('names a stay from its arrival, then its departure, and keeps home and work', () => {
  const [before, parked, after] = [
    item('drive', 0, 20, 70, 68, -1),
    item('parked', 20, 80, 68, 68, 0),
    item('drive', 80, 100, 68, 66, -1),
  ];
  const [stay] = buildStays(report([before, parked, after]), false);
  if (!stay) throw new Error('No stay');
  const drives = stayDrives([stay]);
  expect(drives.map((d) => d.start)).toEqual([before.event.start, after.event.start]);
  const read = (arrival: string | null, departure: string | null) =>
    stayArea(stay, drives, {
      shapes: [
        { segments: [], origin_area: 'Espoo', destination_area: arrival },
        { segments: [], origin_area: departure, destination_area: 'Espoo' },
      ],
    });
  expect(read('Kamppi', 'Kluuvi')).toBe('Kamppi');
  expect(read(null, 'Kluuvi')).toBe('Kluuvi');
  expect(read(null, null)).toBeNull();
  expect(stayName(stay, [], 'Kamppi')).toBe('Kamppi');
  expect(stayName({ ...stay, place: 'favorite' }, [], 'Kamppi')).toBe('Kamppi');
  expect(stayName({ ...stay, place: 'home' }, [], 'Kamppi')).toBe('Koti');
  const favorite = { ...charge([]), place: 'favorite' as const };
  expect(stayName(stay, [favorite, charge([])], 'Kamppi')).toBe('Koti');
  expect(stayName(stay, [favorite], 'Kamppi')).toBe('Kamppi');
  expect(stayName({ ...stay, place: 'work' }, [favorite], 'Kamppi')).toBe('Työpaikka');
  expect(stayDrives([{ ...stay, place: 'home' }])).toEqual([]);
});
