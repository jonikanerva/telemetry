import type {
  ActivityItem,
  CalendarEvent,
  ChargeDetail,
  CalendarSeries,
  EventReading,
  DriveQuery,
  KnownPlace,
  RoutePreviews,
  Gaps,
} from 'telemetry-web-api-client';
import { crosses } from '../inspection/trace.js';
import { completed, day, energyUsed, isDrive, placeName, show } from './data.js';
import type { Journal } from './data.js';
import type { Dot } from './Plot.js';

type Meter = ChargeDetail['intervals'][number];
export type Stay = {
  readonly start: string;
  readonly end: string | null;
  readonly until: string;
  readonly items: readonly ActivityItem[];
  readonly charges: readonly CalendarEvent[];
  readonly place: KnownPlace | null;
  /** The completed drives next to the stay, for its area name. */
  readonly arrival: ActivityItem | null;
  readonly departure: ActivityItem | null;
  readonly points: number | null;
  readonly kwh: number | null;
  readonly cut: boolean;
};

export function readingChange(a: EventReading | null, b: EventReading | null) {
  return a && b && b.at !== a.at ? b.value - a.value : null;
}

function sumMeasured(rows: readonly ActivityItem[], read: (e: ActivityItem) => number | null) {
  let total = 0;
  if (!rows.length) return null;
  for (const row of rows) {
    const n = read(row);
    if (n === null || row.event.data_loss) return null;
    total += n;
  }
  return total;
}

const atKnown = (s: Stay) => s.place === 'home' || s.place === 'work';
/** Drives that can name the area. Four stays never need more than eight. */
export function stayDrives(stays: readonly Stay[]) {
  const items = stays.flatMap((s) => (atKnown(s) ? [] : [s.arrival, s.departure])).filter((d) => d !== null);
  return [...new Set(items)].flatMap(completed);
}
export function stayArea(s: Stay, drives: readonly DriveQuery[], previews: RoutePreviews | undefined) {
  const read = (d: ActivityItem | null) => previews?.shapes[drives.findIndex((q) => q.start === d?.event.start)];
  return read(s.arrival)?.destination_area ?? read(s.departure)?.origin_area ?? null;
}
export function stayName(s: Stay, charges: readonly ChargeDetail[] = [], area: string | null = null) {
  const place = preferredPlace([s.place, ...charges.map((charge) => charge.place)]);
  return placeName(place, area) ?? 'Pysäköinti';
}
function preferredPlace(labels: readonly (KnownPlace | ChargeDetail['place'] | null | undefined)[]): KnownPlace | null {
  return labels.find((p) => p === 'home' || p === 'work') ?? (labels.includes('favorite') ? 'favorite' : null);
}

// The calendar stores disjoint parked and charging events; a drive or
// evidence gap closes the visible stay. A live tail has no assumed drain.
export function buildStays(journal: Journal, allowLive: boolean): Stay[] {
  const list: Stay[] = [];
  const items = (journal.stayItems ?? journal.items).slice().reverse();
  let parts: ActivityItem[] = [];
  let lastArrival: ActivityItem | undefined;
  function finish(next: ActivityItem | undefined, live: boolean) {
    const first = parts[0],
      last = parts.at(-1);
    const start = first?.event.start;
    const lastEnd = last?.event.end;
    const until = live
      ? journal.latest
      : (lastEnd ?? (last?.event.state === 'end_unknown' ? last.event.portions.at(-1)?.to : undefined));
    if (!start || !until || Date.parse(start) > Date.parse(until)) return;
    if (!live && Date.parse(until) - Date.parse(start) < 15 * 60000) return;
    if (day(start) > journal.end || day(new Date(Date.parse(until) - 1).toISOString()) < journal.from) return;
    const idle = parts.filter((p) => p.event.kind === 'parked' && p.event.state === 'ended');
    const charges = parts.filter((p) => p.event.kind === 'charge').map((p) => p.event);
    const cut = parts.some((p) => p.event.data_loss || p.event.state === 'end_unknown');
    const named = preferredPlace([
      ...parts.flatMap((p) => [p.origin, p.destination]),
      lastArrival?.parking_after,
      next?.parking_before,
    ]);
    list.push({
      start,
      end: live ? null : until,
      until,
      items: parts,
      charges,
      place: named,
      arrival: lastArrival && isDrive(lastArrival) ? lastArrival : null,
      departure: next && isDrive(next) && next.event.start === until ? next : null,
      points: sumMeasured(idle, (p) => {
        const v = p.event.values;
        return readingChange(v.soc_end_percent, v.soc_start_percent);
      }),
      kwh: sumMeasured(idle, energyUsed),
      cut,
    });
  }
  for (const item of items) {
    const e = item.event;
    if (e.kind === 'drive') {
      finish(item, false);
      parts = [];
      lastArrival = item;
      continue;
    }
    const last = parts.at(-1);
    if (last && last.event.end !== e.start) {
      finish(undefined, false);
      parts = [];
      lastArrival = undefined;
    }
    if (lastArrival && lastArrival.event.end !== e.start && !parts.length) lastArrival = undefined;
    parts.push(item);
  }
  const tail = parts.at(-1);
  const live = allowLive && tail?.event.state === 'in_progress';
  finish(undefined, live);
  return list.reverse();
}

export function chargeMatches(stay: Stay, charges: readonly ChargeDetail[]) {
  return stay.charges.flatMap((event) => {
    const match = charges.find((c) => c.event.start === event.start);
    return match ? [match] : [];
  });
}
export function parkingDots(stay: Stay, charges: readonly ChargeDetail[], series?: CalendarSeries, gaps?: Gaps) {
  const map = new Map<number, Dot>();
  const start = Date.parse(stay.start),
    end = Date.parse(stay.until);
  // A second source can add a value, but cannot undo a break in the
  // measurement stream, even if it supplies the same timestamp.
  function add(at: string, value: number | null, join = true) {
    const t = Date.parse(at);
    if (t < start || t > end) return;
    const prev = map.get(t);
    map.set(t, { at: t, value: prev?.value === null ? null : value, join: join && prev?.join !== false });
  }
  for (const item of stay.items) {
    const v = item.event.values;
    for (const sample of [v.soc_start_percent, v.soc_end_percent]) {
      if (sample) add(sample.at, sample.value, !item.event.data_loss);
    }
  }
  for (const c of charges) {
    for (const p of c.soc_percent) add(p.at, p.value, p.join);
  }
  for (const p of series?.history ?? []) add(p.created_at, p.value);
  const interrupted = stay.items.filter((i) => i.event.data_loss || i.event.state === 'end_unknown');
  return Array.from(map.values())
    .sort((a, b) => a.at - b.at)
    .map((dot, i, dots) => {
      const prior = dots[i - 1];
      if (!prior || prior.value === null || dot.value === null) return { ...dot, join: false };
      const overlaps = (c: CalendarEvent) => Date.parse(c.start) < dot.at && Date.parse(c.end ?? stay.until) > prior.at;
      const join =
        dot.join !== false &&
        !series?.truncated &&
        !(gaps && crosses(gaps, prior.at, dot.at)) &&
        !interrupted.some((i) => overlaps(i.event));
      return { ...dot, join, charging: join && stay.charges.some(overlaps) };
    });
}

export function seriesChange(series: CalendarSeries | undefined, start: number, end: number, gaps?: Gaps) {
  if (!series || series.truncated || (gaps && crosses(gaps, start, end))) return null;
  const rows = series.history.filter((p) => Date.parse(p.created_at) >= start && Date.parse(p.created_at) <= end);
  if (rows.some((r) => r.value === null)) return null;
  const a = rows[0],
    b = rows.at(-1);
  return a?.value != null && b?.value != null && a.created_at !== b.created_at ? b.value - a.value : null;
}

export function liveUse(stay: Stay, series: CalendarSeries | undefined, prior: number | null, gaps?: Gaps) {
  const last = stay.charges.at(-1);
  if (stay.end || last?.state === 'in_progress') return prior;
  if (stay.cut || last?.state === 'end_unknown') return null;
  const previousIdle = stay.items.some((item) => item.event.kind === 'parked' && item.event.state === 'ended');
  if (previousIdle && prior === null) return null;
  const delta = seriesChange(series, Date.parse(last?.end ?? stay.start), Date.parse(stay.until), gaps);
  if (delta === null) return null;
  return prior === null ? -delta : prior - delta;
}

export function power(input: readonly Meter[]) {
  let milliseconds = 0,
    energy = 0;
  for (const row of input) {
    const ms = Date.parse(row.to) - Date.parse(row.from);
    if (!(ms > 0 && row.kwh >= 0)) return null;
    milliseconds += ms;
    energy += row.kwh;
  }
  return milliseconds > 0 ? (energy * 3600000) / milliseconds : null;
}
export function powerPoints(c: ChargeDetail) {
  if (c.mode === 'dc') return c.dc_kw.map((p) => ({ at: Date.parse(p.at), value: p.value, join: p.join }));
  return c.mode === 'ac'
    ? c.intervals.map((r, i) => ({
        at: Date.parse(r.from),
        end: Date.parse(r.to),
        value: power([r]),
        join: r.from === c.intervals[i - 1]?.to,
      }))
    : [];
}
// Compare sustained, contiguous plateaus, never individual peaks or a
// pause. The profile alone does not establish a hardware fault.
export function powerDrop(c: ChargeDetail) {
  const rows = c.intervals;
  if (
    c.mode !== 'ac' ||
    c.place !== 'home' ||
    c.event.data_loss ||
    c.grid_decreased ||
    c.pauses ||
    !c.grid_complete ||
    rows.length < 4
  )
    return null;
  const first = rows[0],
    last = rows.at(-1);
  if (!first || !last) return null;
  const start = Date.parse(first.from),
    end = Date.parse(last.to);
  // Fit two constant levels, weighted by elapsed time. A one-minute
  // fluctuation should not hide a change lasting several hours.
  const segments = [];
  let energy = 0,
    secondMoment = 0,
    hours = 0;
  for (const [index, row] of rows.entries()) {
    const kw = power([row]);
    if (kw === null || kw <= 0 || (index > 0 && rows[index - 1]?.to !== row.from)) return null;
    const elapsed = (Date.parse(row.to) - Date.parse(row.from)) / 3600000;
    energy += row.kwh;
    hours += elapsed;
    secondMoment += elapsed * kw * kw;
    if (index >= 1 && index < rows.length - 2)
      segments.push({ at: Date.parse(row.to), energy, hours, squares: secondMoment });
  }
  let best = null,
    noise = Infinity;
  for (const s of segments) {
    const remaining = hours - s.hours;
    if (Math.min(s.hours, remaining) < 0.25 - 1e-8) continue;
    const before = s.energy / s.hours,
      after = (energy - s.energy) / remaining;
    if (before - after < 2 || after > before * 0.8) continue;
    const left = Math.max(0, s.squares / s.hours - before * before);
    const right = Math.max(0, (secondMoment - s.squares) / remaining - after * after);
    if (Math.max(left, right) > 0.9 ** 2 || left + right >= noise) continue;
    noise = left + right;
    best = { before, after, at: s.at, start, end };
  }
  return best;
}
export function chargeText(c: ChargeDetail) {
  if (c.mode === 'dc') return 'DC-lataus';
  if (c.mode !== 'ac') return 'Lataus';
  const drop = powerDrop(c);
  if (drop) return show(drop.before) + ' → ' + show(drop.after, 'kW');
  const average = power(c.intervals);
  return average === null ? 'AC-lataus' : (c.grid_complete ? '' : '≈ ') + show(average, 'kW');
}

export function outsideDuring(stay: Stay, series: CalendarSeries | undefined) {
  const from = Date.parse(stay.start),
    to = Date.parse(stay.until);
  const readings = stay.items.flatMap(({ event: { values } }) =>
    [values.temperature_start_c, values.temperature_end_c].flatMap((r) => (r ? [r] : [])),
  );
  for (const point of series?.history ?? []) {
    if (point.value !== null) readings.push({ at: point.created_at, value: point.value });
  }
  const inside = readings
    .filter((r) => Date.parse(r.at) >= from && Date.parse(r.at) <= to)
    .sort((a, b) => Date.parse(a.at) - Date.parse(b.at));
  const first = inside[0]?.value,
    last = inside.at(-1)?.value;
  if (first === undefined) return null;
  return first === last ? show(first, '°C') : show(first) + ' → ' + show(last, '°C');
}
