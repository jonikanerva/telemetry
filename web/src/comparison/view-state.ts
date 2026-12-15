import type { DriveComparison } from 'telemetry-web-api-client';
import { formatDate } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { preciseClock } from '../overview/view-state.js';

export function span(start: string, end: string) {
  const first = Date.parse(start);
  const last = Date.parse(end);
  const day = formatDate(first);
  const until = day === formatDate(last) ? '' : formatDate(last) + ' ';
  return fi.journalTime(day, preciseClock.format(first)) + '–' + until + preciseClock.format(last);
}

export function comparisonNote(view: Pick<DriveComparison, 'included' | 'wh_per_km'>) {
  if (view.wh_per_km !== null) return null;
  return view.included === 1 ? fi.compareOne : fi.compareZero;
}
