import { expect, it } from 'vitest';
import { manualReading, tadShare } from './view-state.js';

const observed = {
  kind: 'observed',
  from: '2026-11-25T10:00:00Z',
  to: '2026-11-25T10:30:00Z',
  partial: false,
  assisted_km: 0,
  total_km: 8,
  share_percent: 0,
  manual: [],
} as const;

it('distinguishes a measured zero from a missing share', () => {
  expect(tadShare({ ...observed, manual: [] })).toBe('0 %');
  expect(tadShare({ ...observed, manual: [], share_percent: 96.6 })).toBe('97 %');
  expect(tadShare({ kind: 'missing' })).toBeNull();
  expect(tadShare(undefined)).toBeNull();
});

it('describes where and how the driver was in control', () => {
  const manual = { from: observed.from, to: observed.to, brake: true, accelerator: true };
  expect(manualReading({ ...manual, stage: 'takeover', km: 0.106 })).toEqual({
    label: 'TAD keskeytyi',
    distance: '110 m',
    pedals: 'jarru ja kaasu',
  });
  expect(manualReading({ ...manual, stage: 'arrival', km: 1.42, brake: false })).toEqual({
    label: 'Loppu itse',
    distance: '1,4 km',
    pedals: 'kaasu',
  });
});
