import type {
  ActivityItem,
  ActivityPage,
  ActivityDay,
  ChargeDetail,
  Signal,
  TadDrive,
  KnownPlace,
  VehicleSnapshot,
  CalendarQuery,
  CalendarEvent,
  ConsumptionView,
  DriveQuery,
  RouteShape,
} from 'telemetry-web-api-client';
import { api, unwrap } from 'telemetry-web-api-client';
import { queryOptions, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useState, type RefObject } from 'react';
import { MILE_IN_KM as mile } from '../consumption/view-state.js';
import { consumptionQuery } from '../consumption/consumption-query.js';
import { formatClock, formatDayMonth, formatNumber, formatFixed, formatDuration } from '../format/format.js';
import { todayInHelsinki } from '../overview/selection.js';
import { dashboard as t } from './labels.js';
import { snapshotQuery } from './queries.js';
import type { HistorySearch } from './search.js';

export { mile };
export const time = (at: string) => formatClock(Date.parse(at));
export const day = (at: string) => todayInHelsinki(Date.parse(at));
export function numeric(signal: Signal | null | undefined) {
  const v = signal?.value;
  if (v?.kind === 'number' || v?.kind === 'integer') return v.value;
  if (v?.kind === 'text' && !v.truncated && /^-?\d+(\.\d+)?$/.test(v.text)) {
    const value = Number(v.text);
    if (Number.isFinite(value)) return value;
  }
  return null;
}
export function flag(signal: Signal | null | undefined) {
  return signal?.value.kind === 'boolean' ? signal.value.value : null;
}
export function show(n: number | null | undefined, unit = '', digits = 1) {
  return n === null || n === undefined || !Number.isFinite(n)
    ? '–'
    : formatNumber(Number(n.toPrecision(12)), digits) + (unit ? ' ' + unit : '');
}
export function euros(n: number | null) {
  return n === null ? '–' : formatFixed(n, 2) + ' €';
}
export function periodTime(start: string, end: string | null) {
  if (!end) return time(start) + ' alkaen';
  return time(start) + ' – ' + (day(start) === day(end) ? '' : formatDayMonth(Date.parse(end)) + ' ') + time(end);
}
export function duration(start: string, end: string) {
  return formatDuration(Date.parse(end) - Date.parse(start));
}
export function place(p: KnownPlace | null): string | null {
  if (p === 'home') return t.home;
  if (p === 'work') return t.work;
  if (p === 'favorite') return t.favourite;
  return null;
}
/** Home and work of the car come first. A favourite does not say which place it is. */
export function placeName(known: KnownPlace | null, area: string | null | undefined) {
  return known === 'home' || known === 'work' ? place(known) : (area ?? place(known));
}
export type Areas = Pick<RouteShape, 'origin_area' | 'destination_area'>;
export function tripEnds(item: ActivityItem, areas?: Areas) {
  return {
    origin: placeName(item.origin, areas?.origin_area),
    destination: placeName(item.destination, areas?.destination_area),
  };
}
const departure = { home: 'Lähtö kotoa', work: 'Lähtö työpaikalta', favorite: 'Lähtö suosikista' };
const arrival = { home: 'Paluu kotiin', work: 'Matka töihin', favorite: 'Saapuminen suosikkiin' };
/** A label for a trip with one known place. The other one stays unsaid. */
function oneSided(item: ActivityItem, areas?: Areas) {
  const { origin, destination } = tripEnds(item, areas);
  if (origin) return item.origin && origin === place(item.origin) ? departure[item.origin] : 'Lähtöpaikka · ' + origin;
  if (!destination) return null;
  return item.destination && destination === place(item.destination)
    ? arrival[item.destination]
    : 'Määränpää · ' + destination;
}
export function tripName(item: ActivityItem, areas?: Areas) {
  const { origin, destination } = tripEnds(item, areas);
  if (!origin || !destination) return oneSided(item, areas) ?? 'Ajo';
  if (origin === destination) return origin;
  if (item.origin === 'home' && item.destination === 'work') return 'Kotoa töihin';
  if (item.origin === 'work' && item.destination === 'home') return 'Töistä kotiin';
  return origin + ' → ' + destination;
}
export function tripHeading(item: ActivityItem, today?: string, areas?: Areas) {
  const { start, end } = item.event;
  const when = periodTime(start, end);
  const date = today ? clockDate(day(start), today) : null;
  const { origin, destination } = tripEnds(item, areas);
  if (origin && destination) {
    return { title: tripName(item, areas), detail: date ? date + ' ' + when : when };
  }
  return { title: when, detail: [date, oneSided(item, areas)].filter(Boolean).join(' · ') };
}
export function clockDate(date: string, today: string) {
  if (date === today) return t.today;
  if (date === adjust(today, -1)) return t.yesterday;
  return calendarLabel(date);
}
export function calendarLabel(date: string, year = false) {
  return String(Number(date.slice(8))) + '.' + String(Number(date.slice(5, 7))) + '.' + (year ? date.slice(0, 4) : '');
}
// The day key is already a Helsinki calendar date. Use UTC for calendar
// arithmetic so the browser's own timezone cannot move it to yesterday.
const weekday = new Intl.DateTimeFormat('fi-FI', { weekday: 'long', timeZone: 'UTC' });
export function archiveDate(date: string, today?: string, year = false) {
  const name = weekday.format(Date.parse(date + 'T00:00:00Z'));
  const prefix = date === today ? t.today + ' ' : today && date === adjust(today, -1) ? t.yesterday + ' ' : '';
  return prefix + name.charAt(0).toUpperCase() + name.slice(1) + ' ' + calendarLabel(date, year);
}
export function archiveTime(start: string, end: string | null, today?: string, year = false) {
  const first = archiveDate(day(start), today, year) + (year ? ' · ' : ' ') + time(start);
  if (!end) return first + ' alkaen';
  return first + ' – ' + (day(start) === day(end) ? '' : archiveDate(day(end), today) + ' ') + time(end);
}
export function dates(start: string, end: string) {
  return calendarLabel(start, start.slice(0, 4) !== end.slice(0, 4)) + '–' + calendarLabel(end, true);
}
// UTC is only a calendar arithmetic carrier here. The server owns local-day boundaries.
export function adjust(date: string, days: number) {
  const d = new Date(date + 'T00:00:00Z');
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}
export function monthAt(month: string, offset: number) {
  const d = new Date(month + '-01T00:00:00Z');
  d.setUTCMonth(d.getUTCMonth() + offset);
  return d.toISOString().slice(0, 7);
}
export function archiveBounds(today: string, search: HistorySearch) {
  const month = search.kuukausi;
  if (!month || month > today.slice(0, 7)) {
    const days = (search.sivu ?? 1) * 30;
    return { end: today, from: adjust(today, 1 - days), days, month: null };
  }
  const last = adjust(monthAt(month, 1) + '-01', -1);
  const end = last < today ? last : today;
  return { end, from: month + '-01', days: Number(end.slice(8)), month };
}
export const isDrive = (item: ActivityItem) =>
  item.event.kind === 'drive' && item.event.state === 'ended' && item.event.end !== null;
// Missing distance alone is not proof of a short move. An observation
// under one minute without a measured distance can still be revealed.
export const isShort = (item: ActivityItem) =>
  item.event.values.distance_km !== null
    ? item.event.values.distance_km < 1
    : item.event.end !== null && Date.parse(item.event.end) - Date.parse(item.event.start) < 60000;
export const energyUsed = (item: ActivityItem) => {
  const v = item.event.values.energy_change_kwh;
  return v === null ? null : -v;
};
export function driveWh(item: ActivityItem) {
  const energy = energyUsed(item),
    km = item.event.values.distance_km;
  return km !== null && km >= 1 && energy !== null ? (energy * 1000) / km : null;
}
export function hasPreheat(item: ActivityItem) {
  return [item.heater_at, item.hvac_at, item.defrost_at, item.precondition_at].some((x) => x !== null);
}
export function tadFor(tad: readonly TadDrive[], event: ActivityItem) {
  return tad.find((d) => d.start === event.event.start && d.end === event.event.end)?.evidence;
}
const percent = (n: number | null) => (n !== null && n >= 0 && n <= 100 ? n : null);
/** The level that the capacity fit uses. `Soc` has another scale. */
export function batteryLevel(snapshot: VehicleSnapshot) {
  return percent(numeric(snapshot.signals.BatteryLevel));
}
/** The percentage reading and its source. `Soc` is only a fallback. */
export function levelReading(snapshot: VehicleSnapshot | undefined) {
  const { BatteryLevel = null, Soc = null } = snapshot?.signals ?? {};
  const signal = numeric(BatteryLevel) !== null ? BatteryLevel : Soc;
  const value = percent(numeric(signal));
  return value === null || signal === null ? null : { value, at: signal.created_at };
}
export function rated(snapshot: VehicleSnapshot | undefined) {
  const miles = numeric(snapshot?.signals.RatedRange);
  return miles !== null && miles >= 0 ? miles * mile : null;
}
/**
 * The pooled use of the measured, completed drives without a recorded loss.
 * The server gives a consumption only from 1 km. A cut drive list or a cut
 * loss list gives no rate, because an unseen loss can affect any drive.
 */
export function recentUse(view: ConsumptionView) {
  let count = 0,
    km = 0,
    longest = 0,
    used = 0;
  for (const d of view.drives) {
    if (d.end === null || d.consumption === null || d.data_loss || d.distance === null || d.energy_used === null)
      continue;
    const length = d.distance * mile;
    count++;
    km += length;
    longest = Math.max(longest, length);
    used += d.energy_used;
  }
  const cut = view.truncated || view.gaps.truncated;
  const rate = !cut && km > 0 && used > 0 ? (used * 1000) / km : null;
  return { count, excluded: view.drives.length - count, km, longest, used, cut, rate };
}
export type RecentUse = ReturnType<typeof recentUse>;
export function useRange() {
  const snapshot = useQuery(snapshotQuery);
  const recent = useQuery(consumptionQuery('30d'));
  const use = useMemo(() => (recent.data ? recentUse(recent.data) : undefined), [recent.data]);
  const reading = levelReading(snapshot.data);
  return {
    snapshot,
    recent,
    use,
    rate: use?.rate ?? null,
    tesla: rated(snapshot.data),
    level: reading?.value ?? null,
    levelAt: reading?.at ?? null,
  };
}
export function reach(kwh: number | null | undefined, wh: number | null) {
  return kwh !== null && kwh !== undefined && kwh >= 0 && wh !== null && wh > 0 ? (1000 * kwh) / wh : null;
}
/**
 * The personal estimate of Auto and Akku, or the reason that it is missing.
 * An undefined input has no response. A null input has no usable measurement.
 */
export function personalRange({
  level,
  capacity,
  use,
  pending,
  refreshFailed,
}: {
  readonly level: number | null | undefined;
  readonly capacity: number | null | undefined;
  readonly use: RecentUse | undefined;
  readonly pending: boolean;
  readonly refreshFailed: boolean;
}): { readonly km: number | null; readonly kwh: number | null; readonly reason: string | null } {
  const kwh = level == null || capacity == null ? null : (capacity * level) / 100;
  const km = reach(kwh, use?.rate ?? null);
  if (km !== null) return { km, kwh, reason: refreshFailed ? 'Arvion päivitys epäonnistui.' : null };
  const missing = (reason: string) => ({ km: null, kwh, reason });
  if (level === undefined || capacity === undefined || use === undefined)
    return missing(pending ? t.loading : t.failure);
  if (use.cut) return missing('Ajotiedot ovat vajaat.');
  if (use.count === 0) return missing('Ei kelvollisia ajoja 30 päivältä.');
  if (use.rate === null) return missing('Ajokulutus ei ole positiivinen.');
  if (level === null) return missing('Akun varaustaso puuttuu.');
  return missing('Akun kapasiteettia ei voi arvioida.');
}
/** Call with the 30-day journal that the page already reads. */
export function usePersonalRange(journal: ReturnType<typeof useJournal>) {
  const range = useRange();
  const { snapshot, recent, use } = range;
  const personal = personalRange({
    level: snapshot.data && batteryLevel(snapshot.data),
    capacity: journal.data?.capacity,
    use,
    pending: snapshot.isPending || recent.isPending || journal.pending,
    refreshFailed: recent.isError || journal.failed,
  });
  return { ...range, personal };
}

export const activityQuery = (end: string, prices = false) =>
  queryOptions({
    queryKey: ['activity', end, prices] as const,
    queryFn: async ({ signal }) => unwrap(await api.getActivity({ end, days: '30', prices }, { signal })),
  });
/** Reads start shortly before the first row of a group scrolls into view. */
export function useNearby(first: RefObject<HTMLElement | null>, always = false) {
  const [visible, setVisible] = useState(always);
  useEffect(() => {
    const target = first.current;
    if (always || !target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        setVisible(entries.some((e) => e.isIntersecting));
      },
      { rootMargin: '660px 0px' },
    );
    observer.observe(target);
    return () => {
      observer.disconnect();
    };
  }, [first, always]);
  return visible;
}
/** Silhouettes and area names of at most eight completed drives. */
export const previewQuery = (drives: DriveQuery[], visible = true) =>
  queryOptions({
    queryKey: ['shapes', drives] as const,
    enabled: visible && drives.length > 0,
    gcTime: 0,
    queryFn: async ({ signal }) => unwrap(await api.getRoutePreviews({ drives }, { signal })),
  });
export const completed = ({ event: { start, end } }: ActivityItem): DriveQuery[] => (end ? [{ start, end }] : []);
export const tadQuery = (query: CalendarQuery) =>
  queryOptions({
    queryKey: ['tad', query] as const,
    queryFn: async ({ signal }) => unwrap(await api.getTad(query, { signal })),
  });
export const chargeQuery = (query: CalendarQuery) =>
  queryOptions({
    queryKey: ['charges', query] as const,
    queryFn: async ({ signal }) => unwrap(await api.getCharges(query, { signal })),
  });
export const calendarQuery = (query: CalendarQuery) =>
  queryOptions({
    queryKey: ['calendar', query.end, query.days] as const,
    queryFn: async ({ signal }) => unwrap(await api.getCalendar(query, { signal })),
  });
export function useToday() {
  // Use the same Helsinki date throughout an active visit.
  const snapshot = useQuery(snapshotQuery);
  const [start] = useState(Date.now);
  return todayInHelsinki(snapshot.data ? Date.parse(snapshot.data.generated_at) : start);
}
export interface Journal {
  readonly days: readonly ActivityDay[];
  readonly items: readonly ActivityItem[];
  readonly stayItems?: readonly ActivityItem[];
  readonly latest: string;
  readonly capacity: number | null;
  readonly cut: boolean;
  readonly truncated: boolean;
  readonly earlier: boolean;
  readonly from: string;
  readonly end: string;
}
export function collect(
  pages: readonly ActivityPage[],
  from: string,
  end: string,
  context: readonly ActivityPage[] = [],
): Journal | null {
  const latest = pages[0],
    oldest = pages.at(-1);
  if (!latest || !oldest) return null;
  const unique = new Map<string, ActivityItem>();
  const days: ActivityDay[] = [];
  for (const page of pages) for (const d of page.days) if (d.date >= from && d.date <= end) days.push(d);
  for (const page of [...pages, ...context]) {
    for (const item of page.items) {
      const key = item.event.kind + ':' + item.event.start;
      const prev = unique.get(key);
      if (!prev) unique.set(key, item);
      else
        unique.set(key, {
          ...prev,
          origin: item.origin ?? prev.origin,
          destination: prev.destination ?? item.destination,
          parking_before: item.parking_before ?? prev.parking_before,
          parking_after: prev.parking_after ?? item.parking_after,
          heater_at: prev.heater_at ?? item.heater_at,
          hvac_at: prev.hvac_at ?? item.hvac_at,
          defrost_at: prev.defrost_at ?? item.defrost_at,
          sentry_at: prev.sentry_at ?? item.sentry_at,
          precondition_at: prev.precondition_at ?? item.precondition_at,
        });
    }
  }
  days.sort((a, b) => a.date.localeCompare(b.date));
  // Group complete stationary runs before filtering them by the requested
  // dates. Only the original pages contribute to energy or archive totals.
  const stayItems = [...unique.values()].sort((a, b) => Date.parse(b.event.start) - Date.parse(a.event.start));
  const items = stayItems.filter((i) => day(i.event.start) <= end && (!i.event.end || day(i.event.end) >= from));
  return {
    days,
    items,
    stayItems,
    latest: context.reduce(
      (now, p) => (Date.parse(p.generated_at) > Date.parse(now) ? p.generated_at : now),
      latest.generated_at,
    ),
    capacity: latest.usable_kwh,
    truncated: pages.some((p) => p.truncated || p.gaps.truncated),
    cut: [...pages, ...context].some((p) => p.truncated || p.gaps.truncated || p.gaps.items.length > 0),
    earlier: oldest.earlier || oldest.items.some((i) => day(i.event.start) < from),
    from,
    end,
  };
}
// Never start a year's worth of requests in parallel. Reuse 30-day pages
// across visits. A missing earlier observation ends the archive naturally.
async function older(client: QueryClient, end: string, days: number, prices: boolean, signal: AbortSignal) {
  const pages: ActivityPage[] = [];
  for (let ago = 30; ago < days; ago += 30) {
    signal.throwIfAborted();
    const part = await client.query(activityQuery(adjust(end, -ago), prices));
    pages.push(part);
    if (!part.earlier) break;
  }
  return pages;
}
// A stationary event touching a page edge can be just one piece of a
// stay. Fetch adjoining context only there, using the event's actual edge
// even if it extends beyond the calendar page. Never fetch future dates.
export function stayEdges(pages: readonly ActivityPage[]) {
  const oldest = pages.at(-1),
    latest = pages[0];
  const previous = oldest?.items[0]?.event,
    next = latest?.items.at(-1)?.event;
  const before = oldest?.days[0]?.from,
    after = latest?.days.at(-1)?.to;
  const dates: string[] = [];
  if (
    previous &&
    before &&
    previous.kind !== 'drive' &&
    oldest.earlier &&
    Date.parse(previous.start) <= Date.parse(before)
  ) {
    dates.push(todayInHelsinki(Date.parse(previous.start) - 1));
  }
  if (next?.end && after && Date.parse(after) < Date.parse(latest.generated_at)) {
    const today = day(latest.generated_at);
    if (Date.parse(next.end) >= Date.parse(after)) {
      if (next.kind !== 'drive') {
        const right = adjust(day(next.end), 29);
        dates.push(right > today ? today : right);
      }
    } else if (next.kind !== 'parked') {
      // An arrival or charge end can precede midnight with no subsequent
      // departure. Only the current page can establish an open idle tail.
      dates.push(today);
    }
  }
  return dates;
}
export function useJournal(end: string, days: number, mode: 'normal' | 'prices' | 'stays' = 'normal') {
  const prices = mode === 'prices';
  const client = useQueryClient();
  const first = useQuery(activityQuery(end, prices));
  const more = days > 30 && first.data?.earlier === true;
  const rest = useQuery({
    queryKey: ['older', end, days, prices],
    enabled: more,
    // The individual page requests already use the configured retry policy.
    retry: false,
    queryFn: ({ signal }) => older(client, end, days, prices, signal),
  });
  const from = adjust(end, 1 - days);
  const pages = useMemo(
    () => (first.data ? [first.data, ...(more ? (rest.data ?? []) : [])] : []),
    [first.data, more, rest.data],
  );
  const needOlder = more && rest.isPending;
  const edges = mode === 'stays' && !needOlder ? stayEdges(pages) : [];
  const context = useQuery({
    queryKey: ['stay-edges', edges],
    enabled: edges.length > 0,
    retry: false,
    queryFn: async ({ signal }) => {
      const result: ActivityPage[] = [];
      for (const date of edges) {
        signal.throwIfAborted();
        result.push(await client.query(activityQuery(date)));
      }
      return result;
    },
  });
  const data = useMemo(() => collect(pages, from, end, context.data), [pages, from, end, context.data]);
  return {
    data,
    pending: first.isPending,
    loadingMore: needOlder || (edges.length > 0 && context.isPending),
    failed: first.isError || (more && rest.isError) || (edges.length > 0 && context.isError),
    retry: () => {
      void (first.isError ? first.refetch() : context.isError ? context.refetch() : rest.refetch());
    },
  };
}

export function chargePages(end: string, span: number, events: readonly CalendarEvent[]) {
  const dates = Array.from({ length: Math.ceil(span / 30) }, (_, i) => adjust(end, -30 * i));
  for (const e of events) {
    const from = day(e.start),
      to = day(e.end ?? e.start);
    if (!dates.some((date) => from <= date && to >= adjust(date, -29))) dates.push(to);
  }
  return dates;
}
export function useExtras(
  end: string,
  days: number,
  kind: 'tad' | 'charges',
  history?: Journal | null,
  events: readonly CalendarEvent[] = [],
) {
  // Limit expensive auxiliary reads to pages with observations. An edited
  // archive URL must not trigger years of charge curves on a new account.
  const available = history?.days.length;
  const span = available ? Math.min(days, available) : Math.min(30, days);
  const client = useQueryClient();
  const dates = chargePages(end, span, events);
  return useQuery({
    queryKey: ['extras', kind, dates],
    retry: false,
    queryFn: async ({ signal }) => {
      const tad: TadDrive[] = [],
        charges: ChargeDetail[] = [];
      let softwareVersion: string | null = null;
      let latest = null as import('telemetry-web-api-client').TadView['latest'];
      let cut = false;
      for (const date of dates) {
        signal.throwIfAborted();
        const query = { end: date, days: '30' } as const;
        if (kind === 'tad') {
          const data = await client.query(tadQuery(query));
          if (date === end) {
            latest = data.latest;
            softwareVersion = data.software_version;
          }
          cut ||= data.truncated;
          tad.push(...data.drives);
        } else {
          const data = await client.query(chargeQuery(query));
          cut ||= data.truncated;
          charges.push(...data.sessions);
        }
      }
      return { tad, charges, latest, softwareVersion, cut };
    },
  });
}
