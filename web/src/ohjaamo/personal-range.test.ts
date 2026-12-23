import { describe, expect, it } from 'vitest';
import type { ConsumptionView, Drive, Signal, VehicleSnapshot } from 'telemetry-web-api-client';
import { batteryLevel, levelReading, personalRange, recentUse } from './data.js';
import { dashboard as t } from './labels.js';

// Synthetic values. 10 mi = 16.09344 km.
const drive: Drive = {
  start: '2026-11-27T10:00:00Z',
  end: '2026-11-27T10:30:00Z',
  duration_seconds: 1800,
  distance: 10,
  energy_used: 3,
  consumption: 186.4,
  mean_outside_temp: null,
  mean_speed: null,
  data_loss: false,
};
function view(drives: Drive[], cut: { drives?: boolean; gaps?: boolean } = {}) {
  return recentUse({
    drives,
    truncated: cut.drives ?? false,
    gaps: { items: [], truncated: cut.gaps ?? false },
  } as unknown as ConsumptionView);
}
const at = '2026-11-27T11:55:00Z';
const signal = (value: number): Signal => ({ created_at: at, received_at: at, value: { kind: 'number', value } });
const snapshot = (signals: Partial<VehicleSnapshot['signals']>) =>
  ({ signals: { BatteryLevel: null, Soc: null, ...signals } }) as unknown as VehicleSnapshot;

describe('the pooled use of recent drives', () => {
  it('divides summed signed energy by summed distance', () => {
    const use = view([drive, { ...drive, distance: 30, energy_used: 7 }, { ...drive, energy_used: -1 }]);
    expect(use).toMatchObject({ count: 3, excluded: 0, used: 9, cut: false });
    expect(use.km).toBeCloseTo(80.4672);
    expect(use.longest).toBeCloseTo(48.28032);
    expect(use.rate).toBeCloseTo(9000 / 80.4672);
  });
  it('excludes open, short, lossy, and unmeasured drives', () => {
    const use = view([
      drive,
      { ...drive, end: null },
      { ...drive, distance: 0.5, consumption: null },
      { ...drive, data_loss: true },
      { ...drive, energy_used: null, consumption: null },
    ]);
    expect(use).toMatchObject({ count: 1, excluded: 4 });
    expect(use.rate).toBeCloseTo(186.411, 2);
  });
  it.each([{ drives: true }, { gaps: true }])('gives no rate for a cut list %o', (cut) => {
    expect(view([drive], cut)).toMatchObject({ count: 1, cut: true, rate: null });
  });
  it.each([0, -1])('gives no rate for a pooled use of %d kWh', (energy_used) => {
    expect(view([{ ...drive, energy_used }]).rate).toBeNull();
  });
});

describe('the personal range', () => {
  const ready = { level: 50, capacity: 75, use: view([drive]), pending: false, refreshFailed: false };
  it('scales the fitted capacity with the battery level and keeps a measured zero', () => {
    const result = personalRange(ready);
    expect(result).toMatchObject({ kwh: 37.5, reason: null });
    expect(result.km).toBeCloseTo(201.168);
    expect(personalRange({ ...ready, level: 0 })).toEqual({ km: 0, kwh: 0, reason: null });
  });
  it.each([
    ['an unread level', { level: undefined }, t.failure],
    ['a missing level', { level: null }, 'Akun varaustaso puuttuu.'],
    ['a missing capacity', { capacity: null }, 'Akun kapasiteettia ei voi arvioida.'],
    ['a failed request', { use: undefined }, t.failure],
    ['a pending request', { use: undefined, pending: true }, t.loading],
    ['no eligible drive', { use: view([]) }, 'Ei kelvollisia ajoja 30 päivältä.'],
    ['a cut loss list', { use: view([drive], { gaps: true }) }, 'Ajotiedot ovat vajaat.'],
    ['a net energy gain', { use: view([{ ...drive, energy_used: -1 }]) }, 'Ajokulutus ei ole positiivinen.'],
  ])('gives a reason for %s', (_name, change, reason) => {
    expect(personalRange({ ...ready, ...change })).toMatchObject({ km: null, reason });
  });
  it('marks a cached estimate when refreshing the inputs fails', () => {
    const cached = personalRange({ ...ready, refreshFailed: true });
    expect(cached.km).toBeCloseTo(201.168);
    expect(cached.reason).toBe('Arvion päivitys epäonnistui.');
  });
  it('uses Soc only for the percentage reading', () => {
    const fallback = snapshot({ Soc: signal(48) });
    expect(levelReading(fallback)).toEqual({ value: 48, at });
    expect(batteryLevel(fallback)).toBeNull();
    const both = snapshot({ BatteryLevel: signal(0), Soc: signal(48) });
    expect(levelReading(both)).toEqual({ value: 0, at });
    expect(batteryLevel(both)).toBe(0);
    expect(batteryLevel(snapshot({ BatteryLevel: signal(101) }))).toBeNull();
  });
});
