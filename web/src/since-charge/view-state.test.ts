import { describe, expect, it } from 'vitest';
import type { EnergyEvent, SinceChargeView } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { validateSelection } from '../overview/selection.js';
import { coverage, driveNote, periodNote } from './view-state.js';

const start = '2026-03-29T04:00:00Z';
const end = '2026-03-29T05:00:00Z';
const charge = { state: 'ended', start, end, added_kwh: null, data_loss: false } as const;
const drive: EnergyEvent = {
  start: end,
  end: '2026-03-29T06:00:00Z',
  distance_km: null,
  first: null,
  last: null,
  change_kwh: null,
  before_departure: false,
  data_loss: false,
  included: false,
};
const view: SinceChargeView = {
  generated_at: '2026-03-30T06:00:00Z',
  to: '2026-03-29T21:00:00Z',
  status: null,
  charge,
  first: null,
  last: null,
  net_kwh: null,
  reading_count: 0,
  covered_km: null,
  wh_per_km: null,
  drive_kwh: null,
  parking_kwh: null,
  unassigned_kwh: null,
  drives: [drive],
  parking: [],
  unassigned: [],
  truncated: false,
  gaps: { items: [], truncated: false },
};

describe('since charge', () => {
  it('only accepts the energy view and keeps the overview selection', () => {
    const selection = { end: '2026-03-29', days: 7, kind: 'drive' };
    expect(validateSelection({ ...selection, view: 'energy' })).toEqual({ ...selection, view: 'energy' });
    expect(validateSelection({ ...selection, view: 'bad' })).toEqual(selection);
  });

  it('distinguishes uncertain boundaries, missing readings, and a measured zero', () => {
    expect(periodNote({ ...view, charge: null })).toBe(fi.noCharge);
    expect(periodNote({ ...view, charge: { ...charge, state: 'in_progress', end: null } })).toBe(fi.chargingNow);
    expect(periodNote({ ...view, charge: { ...charge, state: 'end_unknown', end: null } })).toBe(fi.unknownChargeEnd);
    expect(periodNote(view)).toBe(fi.waitingEnergy);
    expect(periodNote({ ...view, net_kwh: 0 })).toBeNull();
  });

  it('counts included drives only and explains incomplete pairs', () => {
    expect(coverage(view, 'drives')).toBe('0 / 1 ajoa');
    expect(coverage({ ...view, drives: [drive, { ...drive, included: true }] }, 'drives')).toBe('1 / 2 ajoa');
    expect(driveNote(drive)).toBe(fi.energyMissingDistance);
    expect(driveNote({ ...drive, distance_km: 2 })).toBe(fi.journalMissingPair);
    expect(driveNote({ ...drive, change_kwh: 0, distance_km: 0.1 })).toBe(fi.energyShort);
  });
});
