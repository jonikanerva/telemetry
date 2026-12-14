import type { CalendarDay, CalendarTotals, CalendarView, EventPortion, CalendarEvent } from 'telemetry-web-api-client';
import { failureReason } from '../battery/view-state.js';
import type { FailureReason } from '../battery/view-state.js';
import { DISPLAY_TIME_ZONE, formatClock, formatNumber, formatSigned, zonedParts } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import type { QuerySnapshot } from '../view-state.js';

type OverviewState =
  | { kind: 'loading' }
  | { kind: 'unavailable'; reason: FailureReason }
  | { kind: 'stale_usable'; view: CalendarView; reason: FailureReason }
  | { kind: 'empty' | 'data'; view: CalendarView };

export function hasHistory(view: CalendarView): boolean {
  return view.journal.items.length > 0 || Object.values(view.signals).some((series) => series.history.length > 0);
}

export function overviewState(query: QuerySnapshot<CalendarView>): OverviewState {
  if (query.status === 'pending') return { kind: 'loading' };
  if (query.status === 'error') {
    const reason = failureReason(query.error);
    return query.data === undefined || reason === 'unauthenticated'
      ? { kind: 'unavailable', reason }
      : { kind: 'stale_usable', view: query.data, reason };
  }
  if (query.data === undefined) return { kind: 'unavailable', reason: 'invalid_response' };
  return { kind: hasHistory(query.data) ? 'data' : 'empty', view: query.data };
}

export function refreshStatus(state: OverviewState, fetching: boolean): string {
  if (state.kind === 'loading') return fi.overviewLoading;
  if (fetching) return fi.refreshing;
  if (state.kind === 'unavailable') return fi.loadFailed;
  const time = formatClock(Date.parse(state.view.generated_at));
  if (state.kind === 'stale_usable') return fi.refreshFailed(time);
  return state.view.vehicle.freshness === 'overdue' ? fi.fetchedAtOverdue(time) : fi.fetchedAt(time);
}

export function measured(value: number | null, unit: string, signed = false): string {
  if (value === null) return fi.notYet;
  return (signed ? formatSigned(value, 2) : formatNumber(value, 2)) + ' ' + unit;
}

export function batteryRange(t: CalendarTotals): string {
  if (t.first_soc_percent === null) return fi.notYet;
  const start = formatNumber(t.first_soc_percent);
  return t.last_soc_percent === null ? fi.singleSoc(start) : fi.socChange(start, formatNumber(t.last_soc_percent));
}

export type DayEvent = { event: CalendarEvent; part: EventPortion };

// Portions already have the server's Helsinki bounds. Associate a cut
// with its own calendar row, including a partial day, never by event start.
export function dayEvents(day: CalendarDay, events: CalendarEvent[]): DayEvent[] {
  return events.flatMap((event) => {
    const part = event.portions.find(
      (p) => Date.parse(p.from) >= Date.parse(day.from) && Date.parse(p.to) <= Date.parse(day.to),
    );
    return part === undefined ? [] : [{ event, part }];
  });
}

// The week compares wall clocks, not elapsed fractions of a 23/25-hour day.
// The day chart uses the actual instants and can show both autumn hours.
export function clockMinute(at: string, day: CalendarDay): number {
  if (at === day.to && !day.partial) return 24 * 60;
  const { hour, minute } = zonedParts(Date.parse(at));
  return hour * 60 + minute;
}

export const preciseClock = new Intl.DateTimeFormat('fi-FI', {
  timeZone: DISPLAY_TIME_ZONE,
  hourCycle: 'h23',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
});

export function partTime({ event, part }: DayEvent, day: CalendarDay): string {
  const start = formatClock(Date.parse(part.from));
  if (event.state === 'end_unknown') return fi.unknownEnd(start);
  if (event.state === 'in_progress' && day.partial) return fi.inProgress(start);
  const end = part.to === day.to && !day.partial ? '24.00' : formatClock(Date.parse(part.to));
  if (end === start) {
    return preciseClock.format(Date.parse(part.from)) + '–' + preciseClock.format(Date.parse(part.to));
  }
  return start + '–' + end;
}
