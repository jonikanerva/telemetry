import { expect, it } from 'vitest';
import type { TadDrive } from 'telemetry-web-api-client';
import { driveReading, tadShare } from './view-state.js';

const start = '2026-11-25T10:00:00Z';
const end = '2026-11-25T10:30:00Z';
const drive = { start, end, distance_km: 8 };
const measurement = {
  kind: 'observed',
  from: start,
  to: end,
  partial: false,
  assisted_km: 0,
  total_km: 8,
  share_percent: 0,
  minimum_share_percent: null,
} as const;

it('distinguishes a partial observation, a lower bound and a missing percentage', () => {
  const partial = { ...measurement, partial: true, share_percent: null };
  expect(tadShare(measurement)).toBe('0 %');
  expect(tadShare({ ...partial, share_percent: 99.999 })).toBe('100 %');
  expect(tadShare({ ...partial, minimum_share_percent: 83.97 })).toBe('≥ 83 %');
  expect(tadShare({ ...partial, minimum_share_percent: 0.8 })).toBe('> 0 %');
  expect(tadShare(partial)).toBeNull();
  expect(tadShare({ kind: 'loss' })).toBeNull();
});

it('distinguishes measured zero from missing or inconsistent evidence', () => {
  const zero = driveReading({ ...drive, evidence: measurement });
  expect(zero).toEqual({ label: '0 km', share: '0 %', detail: 'Koko ajo' });
  for (const kind of ['missing', 'loss', 'inconsistent', 'missing_distance', 'truncated'] as const) {
    const unavailable = driveReading({ ...drive, evidence: { kind } });
    expect(unavailable.label).toBe('Ei tietoa');
    expect(unavailable.share).toBeNull();
    expect(unavailable.detail).not.toBe('');
  }
});

it('keeps the observed distance with partial boundaries and no synchronized total', () => {
  const partial: TadDrive = {
    ...drive,
    evidence: {
      ...measurement,
      from: '2026-11-25T10:03:00Z',
      assisted_km: 3.25,
      total_km: null,
      share_percent: null,
      partial: true,
    },
  };
  expect(driveReading(partial)).toEqual({ label: '3,25 km', share: null, detail: 'Osa ajosta' });
});
