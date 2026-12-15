import { expect, it } from 'vitest';
import type { TadDrive } from 'telemetry-web-api-client';
import { driveReading } from './view-state.js';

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
} as const;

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
