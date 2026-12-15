import type { ChargeWindow, NextCharge } from 'telemetry-web-api-client';
import { formatClock, formatDateTime, formatDuration, formatFixed, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { STALE_TIME_MS } from '../query-client.js';

export type Offer = Extract<ChargeWindow, { state: 'offer' }>;

// Query schedules its stale timer from receipt. A slow reply must not
// extend the server's deadline. A clock behind the server cannot add time.
export function planLifetime(plan: Pick<NextCharge, 'generated_at' | 'valid_until'> | undefined, received: number) {
  if (!plan) return 0;
  const remaining = Date.parse(plan.valid_until) - Math.max(received, Date.parse(plan.generated_at));
  return Math.max(0, Math.min(STALE_TIME_MS, remaining));
}

export function euros(value: number) {
  return formatFixed(value, 2) + ' €';
}

export function observation(value: NextCharge['battery']) {
  if (value === null) return fi.planMissing;
  return fi.planObserved(formatNumber(value.percent) + ' %', formatDuration(value.age_seconds * 1000));
}

function day(tomorrow: boolean) {
  return tomorrow ? fi.planTomorrow : fi.today;
}

export function timeRange(offer: Offer) {
  const endDay = offer.start_tomorrow === offer.end_tomorrow ? '' : day(offer.end_tomorrow) + ' ';
  return (
    day(offer.start_tomorrow) +
    ' ' +
    formatClock(Date.parse(offer.from)) +
    '–' +
    endDay +
    formatClock(Date.parse(offer.to))
  );
}

type Inputs = Pick<NextCharge, 'battery' | 'limit' | 'targets'>;

function startLabel(offer: Offer) {
  return day(offer.start_tomorrow) + ' ' + fi.timeWord + ' ' + formatClock(Date.parse(offer.from));
}

export function reference(plan: Inputs) {
  if (plan.battery === null || plan.limit !== null) return null;
  const target = plan.targets.find((t) => !t.car_limit && t.percent === 80);
  const window = target?.recommendation;
  if (window?.state === 'reached') return fi.planReferenceReached;
  if (window?.state !== 'offer') return null;
  if (window.start_now && target?.now_euros != null) {
    return fi.planReference(fi.planReferenceNow, euros(target.now_euros));
  }
  return fi.planReference(startLabel(window), euros(window.euros));
}

export function headline(plan: Inputs) {
  if (plan.battery === null) return fi.planNoBattery;
  if (plan.limit === null) return fi.planNoLimit;
  const target = plan.targets.find((t) => t.car_limit);
  if (target === undefined) return fi.planStates.unavailable;
  const window = target.recommendation;
  if (!plan.battery.fresh || !plan.limit.fresh) {
    if (window.state === 'reached') return fi.planLastReached;
    if (window.state === 'offer') {
      const cost = window.start_now && target.now_euros !== null ? target.now_euros : window.euros;
      return fi.planEstimate(formatNumber(target.percent), euros(cost));
    }
  }
  if (window.state !== 'offer') return fi.planStates[window.state];
  if (window.start_now) return fi.planNow;
  return fi.planWait(startLabel(window));
}

export function coverage(published: NextCharge['published']) {
  if (published.state === 'missing') return fi.planNoPrices;
  if (published.state !== 'coverage') return fi.planStates[published.state];
  return (
    fi.planPrices(formatDateTime(Date.parse(published.from)), formatDateTime(Date.parse(published.to))) +
    (published.gaps ? ' · ' + fi.planPriceGaps : '')
  );
}

export function savings(offer: Offer) {
  if (offer.saving_euros === null) return fi.planNoNow;
  if (offer.saving_euros === 0) return fi.planSamePrice;
  return offer.start_now ? fi.planNowLess(euros(Math.abs(offer.saving_euros))) : fi.planSave(euros(offer.saving_euros));
}
