import { describe, expect, it } from 'vitest';
import type { CalendarTotals, CalendarView } from 'telemetry-web-api-client';
import { ApiRequestError } from 'telemetry-web-api-client';

import { todayInHelsinki, validateSelection } from './selection.js';
import { batteryRange, clockMinute, overviewState, refreshStatus } from './view-state.js';

const totals: CalendarTotals = {
  first_soc_percent: null,
  last_soc_percent: null,
  odometer_change_km: null,
  drives: 0,
  driving_seconds: null,
  eligible_drives: 0,
  drive_km: null,
  drive_kwh: null,
  wh_per_km: null,
  charges: 0,
  measured_charges: 0,
  charge_kwh: null,
};
const day = { from: '2026-03-28T22:00:00Z', to: '2026-03-29T21:00:00Z', date: '2026-03-29', partial: false, totals };
const empty = { latest: null, as_of: null, history: [], truncated: false };
const latest = { created_at: day.to, received_at: day.to, value: 80 };
const view: CalendarView = {
  generated_at: '2026-03-30T09:00:00Z',
  from: day.from,
  to: day.to,
  days: [day],
  totals,
  vehicle: { connection: { state: 'none' }, last_received_at: day.to, freshness: 'not_expected' },
  signals: {
    soc_percent: { ...empty, latest },
    energy_remaining_kwh: empty,
    charge_limit_percent: empty,
    locked: empty,
    inside_temp_c: empty,
    outside_temp_c: empty,
    odometer_km: empty,
  },
  gaps: { items: [], truncated: false },
  journal: { items: [], truncated: false },
};

describe('overview', () => {
  it('validates the URL and follows Helsinki midnight across summer time', () => {
    expect(validateSelection({ days: 30, end: day.date })).toEqual({ days: 30, end: day.date });
    expect(validateSelection({ days: 12, end: '2026-02-29' })).toEqual({});
    expect(validateSelection({ days: 1, kind: 'drive' })).toEqual({ days: 1, kind: 'drive' });
    expect(validateSelection({ kind: 'charge' })).toEqual({ kind: 'charge' });
    expect(validateSelection({ kind: 'parked' })).toEqual({ kind: 'parked' });
    expect(validateSelection({ kind: 'unknown' })).toEqual({});
    expect(todayInHelsinki(Date.parse(day.from))).toBe(day.date);
    expect(todayInHelsinki(Date.parse(day.to))).toBe('2026-03-30');
    expect(clockMinute('2026-03-29T09:00:00Z', day)).toBe(720);
    expect(clockMinute(day.to, day)).toBe(1440);
    const partial = { ...day, to: '2026-03-29T09:00:00Z', partial: true };
    expect(clockMinute(partial.to, partial)).toBe(720);
  });

  it('distinguishes no reading, one reading, and two measured zeroes', () => {
    expect(batteryRange(totals)).toBe('–');
    expect(batteryRange({ ...totals, first_soc_percent: 0 })).toBe('0 % · yksi havainto');
    expect(batteryRange({ ...totals, first_soc_percent: 0, last_soc_percent: 0 })).toBe('0 → 0 %');
  });

  it('keeps new vehicle readings separate from an empty past day', () => {
    expect(overviewState({ status: 'pending', data: undefined, error: null }).kind).toBe('loading');
    expect(overviewState({ status: 'success', data: view, error: null }).kind).toBe('empty');
    const history = [{ created_at: day.from, received_at: day.from, value: 0 }];
    const data = { ...view, signals: { ...view.signals, soc_percent: { ...empty, history } } };
    expect(overviewState({ status: 'success', data, error: null }).kind).toBe('data');
  });

  it('announces a failed refresh and hides cached readings when the session ends', () => {
    const error = new ApiRequestError({ kind: 'network' });
    expect(overviewState({ status: 'error', data: undefined, error }).kind).toBe('unavailable');
    const failed = overviewState({ status: 'error', data: view, error });
    expect(failed.kind).toBe('stale_usable');
    expect(refreshStatus(failed, false)).toContain('Päivitys epäonnistui');
    const expired = new ApiRequestError({
      kind: 'problem',
      problem: { type: 'about:blank', title: 'Unauthorized', detail: 'Expired', status: 401, code: 'unauthenticated' },
    });
    expect(overviewState({ status: 'error', data: view, error: expired })).toEqual({
      kind: 'unavailable',
      reason: 'unauthenticated',
    });
  });
});
