import { describe, expect, it } from 'vitest';
import { fi } from '../i18n/fi.js';
import { coverage, headline, observation, savings, timeRange } from './view-state.js';
import type { Offer } from './view-state.js';

const offer: Offer = {
  state: 'offer',
  from: '2026-03-28T21:45:00Z',
  to: '2026-03-28T22:30:00Z',
  start_tomorrow: false,
  end_tomorrow: true,
  average_cents_kwh: 6.999,
  band: 'very_cheap',
  euros: 0.45,
  window_euros: 0.47,
  saving_euros: 0.11,
  start_now: false,
};
const reading = { at: '2026-03-28T21:34:00Z', fresh: true, age_seconds: 180, percent: 80 };
const target = { car_limit: true, percent: 80, grid_kwh: 6.4, minutes: 41, now_euros: 0.56, recommendation: offer };
const plan = { battery: { ...reading, percent: 70 }, limit: reading, targets: [target] };

describe('next home charge', () => {
  it('uses the service window and distinguishes tomorrow on the Helsinki clock', () => {
    expect(timeRange(offer)).toBe('tänään 23.45–huomenna 00.30');
    expect(headline(plan)).toBe('Aloita tänään klo 23.45');
    expect(observation(reading)).toContain('3 min sitten');
    expect(savings(offer)).toBe('Säästö 0,11 €');
    expect(savings({ ...offer, saving_euros: null })).toBe(fi.planNoNow);
    expect(savings({ ...offer, start_now: true, saving_euros: -0.02 })).toBe('Nyt 0,02 € edullisempi');
    expect(headline({ ...plan, targets: [{ ...target, recommendation: { ...offer, start_now: true } }] })).toBe(
      fi.planNow,
    );
  });
  it('does not present a different target as the vehicle limit', () => {
    expect(headline({ ...plan, limit: null })).toBe(fi.planNoLimit);
    expect(headline({ ...plan, limit: { ...reading, fresh: false } })).toBe(fi.planOldLimit);
    expect(headline({ ...plan, battery: null })).toBe(fi.planNoBattery);
    expect(headline({ ...plan, battery: { ...reading, fresh: false } })).toBe(fi.planOldBattery);
    expect(
      headline({
        ...plan,
        targets: [
          { ...target, recommendation: { state: 'reached' } },
          { ...target, car_limit: false },
        ],
      }),
    ).toBe(fi.planStates.reached);
    expect(coverage({ state: 'disabled' })).toBe(fi.planStates.disabled);
    expect(coverage({ state: 'missing' })).toBe(fi.planNoPrices);
    expect(coverage({ state: 'unavailable' })).toBe(fi.planStates.unavailable);
    expect(coverage({ state: 'coverage', from: offer.from, to: offer.to, gaps: true })).toContain(fi.planPriceGaps);
  });
});
