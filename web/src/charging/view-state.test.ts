import { describe, expect, it } from 'vitest';
import { fi } from '../i18n/fi.js';
import { validateSelection } from '../overview/selection.js';
import { comparisonNote, costLabel, elapsed, peak } from './view-state.js';

describe('charging', () => {
  it('keeps the selected period and view in the URL', () => {
    const selected = { end: '2026-03-29', days: 7, view: 'charges' };
    expect(validateSelection(selected)).toEqual(selected);
    expect(validateSelection({ view: 'invalid' })).toEqual({});
  });
  it('distinguishes an unspecified unit from documented kW and missing power', () => {
    expect(peak({ mode: 'ac', peak: 10.4 })).toBe('10,4');
    expect(peak({ mode: 'dc', peak: 130 })).toBe('130 kW');
    expect(peak({ mode: 'unknown', peak: null })).toBe(fi.notYet);
  });
  it('explains unavailable DC comparisons and formats equal-range elapsed time', () => {
    const first = [
      { at: '2026-03-29T10:00:00Z', percent: 30, kw: 150, join: false },
      { at: '2026-03-29T10:01:00Z', percent: 32, kw: 140, join: true },
    ];
    expect(comparisonNote(null)).toBe(fi.compareStale);
    expect(comparisonNote({ first, second: [], shared: null })).toBe(fi.compareUnpaired);
    expect(comparisonNote({ first, second: first, shared: null })).toBe(fi.compareDisjoint);
    expect(elapsed(119.9)).toBe('2 min 0 s');
  });
});

it('keeps an unknown price distinct from a zero estimate and a negative subtotal', () => {
  expect(costLabel({ state: 'missing' })).toBe(fi.chargeCost.missing);
  expect(costLabel({ state: 'disabled' })).toBe(fi.chargeCost.disabled);
  expect(costLabel({ state: 'unconfirmed_home' })).toBe(fi.chargeCost.unconfirmed_home);
  expect(costLabel({ state: 'estimate', complete: false, euros: -0.1, priced_kwh: 2 })).toBe('Osasumma · −0,10 €');
  expect(costLabel({ state: 'estimate', complete: true, euros: 0, priced_kwh: 1 })).toBe('Hinta-arvio · 0,00 €');
});
