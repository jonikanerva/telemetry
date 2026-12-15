import { expect, it } from 'vitest';
import { fi } from '../i18n/fi.js';
import { comparisonNote, span } from './view-state.js';

it('keeps the Helsinki dates of an overnight drive', () => {
  expect(span('2026-11-24T21:59:30Z', '2026-11-24T22:04:00Z')).toBe('24.11.2026 klo 23.59.30–25.11.2026 00.04.00');
});

it('distinguishes no usable trips, one trip, and a measured zero', () => {
  expect(comparisonNote({ included: 0, wh_per_km: null })).toBe(fi.compareZero);
  expect(comparisonNote({ included: 1, wh_per_km: null })).toBe(fi.compareOne);
  expect(comparisonNote({ included: 2, wh_per_km: 0 })).toBeNull();
});
