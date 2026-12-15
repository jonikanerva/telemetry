import { describe, expect, it } from 'vitest';
import { fi } from '../i18n/fi.js';
import { coverage, headline, observation, planLifetime, reference, savings, timeRange } from './view-state.js';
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
  it('caps the plan at the earlier of the server boundary and the usual cache lifetime', () => {
    const time = { generated_at: '2026-03-28T21:59:00Z', valid_until: '2026-03-28T22:00:00Z' };
    const start = Date.parse(time.generated_at);
    expect(planLifetime(undefined, start)).toBe(0);
    expect(planLifetime(time, start - 15000)).toBe(60000);
    expect(planLifetime(time, start + 15000)).toBe(45000);
    expect(planLifetime(time, start + 60000)).toBe(0);
    expect(planLifetime(time, start + 90000)).toBe(0);
    expect(planLifetime({ ...time, valid_until: '2026-03-29T04:00:00Z' }, start)).toBe(300000);
  });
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
  it('keeps the fixed 80% comparison separate from a missing limit even while asleep', () => {
    const fixed = { ...target, car_limit: false };
    const previous = { ...plan, limit: null, targets: [fixed] };
    expect(reference(previous)).toBe('Vertailu 80 % · tänään klo 23.45 · 0,45 €');
    expect(reference(plan)).toBeNull();
    expect(reference({ ...previous, battery: { ...plan.battery, fresh: false } })).toBe(reference(previous));
    expect(reference({ ...previous, battery: null })).toBeNull();
    expect(reference({ ...previous, targets: [{ ...fixed, percent: 100 }] })).toBeNull();
    expect(
      reference({ ...previous, limit: null, targets: [{ ...fixed, recommendation: { ...offer, start_now: true } }] }),
    ).toBe('Vertailu 80 % · nyt · 0,56 €');
    expect(reference({ ...previous, targets: [{ ...fixed, recommendation: { state: 'reached' } }] })).toBe(
      fi.planReferenceReached,
    );
    expect(reference({ ...previous, targets: [{ ...fixed, recommendation: { state: 'insufficient' } }] })).toBeNull();
  });
  it('quotes the last known target without claiming a live recommendation', () => {
    const previous = { ...plan, battery: { ...plan.battery, fresh: false } };
    expect(headline(previous)).toBe('Arvio 80 %:iin · 0,45 €');
    expect(headline({ ...plan, limit: { ...reading, fresh: false } })).toBe(headline(previous));
    expect(headline({ ...previous, targets: [{ ...target, recommendation: { ...offer, start_now: true } }] })).toBe(
      'Arvio 80 %:iin · 0,56 €',
    );
    expect(headline({ ...previous, targets: [{ ...target, recommendation: { state: 'reached' } }] })).toBe(
      fi.planLastReached,
    );
    expect(headline({ ...previous, targets: [{ ...target, recommendation: { state: 'insufficient' } }] })).toBe(
      fi.planStates.insufficient,
    );
  });
  it('does not present a different target as the vehicle limit', () => {
    expect(headline({ ...plan, limit: null })).toBe(fi.planNoLimit);
    expect(headline({ ...plan, battery: null })).toBe(fi.planNoBattery);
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
