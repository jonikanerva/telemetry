import type { CalendarKind } from 'telemetry-web-api-client';
import { isCalendarDate } from 'telemetry-web-api-client';
import { zonedParts } from '../format/format.js';

export type Selection = {
  readonly end: string;
  readonly days: 1 | 7 | 30;
  readonly kind?: CalendarKind;
  readonly view?: 'energy' | 'charges' | 'tad';
};

export function todayInHelsinki(now: number): string {
  const { year, month, day } = zonedParts(now);
  return [String(year), String(month).padStart(2, '0'), String(day).padStart(2, '0')].join('-');
}

// Router parses numeric search parameters as numbers. The API accepts
// the three corresponding strings. Only the server resolves midnights.
export function validateSelection(raw: Record<string, unknown>): Partial<Selection> {
  const end = raw['end'];
  const days = raw['days'];
  const kind = raw['kind'];
  return {
    ...(raw['view'] === 'energy' || raw['view'] === 'charges' || raw['view'] === 'tad' ? { view: raw['view'] } : {}),
    ...(kind === 'drive' || kind === 'charge' || kind === 'parked' ? { kind } : {}),
    ...(isCalendarDate(end) ? { end } : {}),
    ...(days === 1 || days === 7 || days === 30 ? { days } : {}),
  };
}
