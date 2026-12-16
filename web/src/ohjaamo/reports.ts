import type { ActivityDay } from 'telemetry-web-api-client';
import { useNavigate, useSearch } from '@tanstack/react-router';
import { dayRanges, keys, type Days } from './Shared.js';
import { adjust, calendarLabel, day, dates, driveWh, isDrive, type Journal } from './data.js';

export function usePeriod(fallback: Days | 0 | 1, allowToday = false) {
  const search = useSearch({ strict: false });
  const navigate = useNavigate();
  const selected = dayRanges.find((n) => keys[n] === search.jakso);
  const period = selected ?? (search.jakso === '24h' && allowToday ? 1 : fallback);
  function choose(n: number) {
    const key = dayRanges.find((d) => d === n);
    const jakso = key ? keys[key] : n === 1 ? '24h' : null;
    void navigate({ to: '.', search: jakso ? { jakso } : {}, replace: true, resetScroll: false });
  }
  return { period, choose };
}
export const sum = (rows: readonly ActivityDay[], get: (d: ActivityDay) => number) =>
  rows.reduce((n, r) => n + get(r), 0);

export function windowSummary(data: Journal, count: number) {
  const start = adjust(data.end, 1 - count);
  const rows = data.days.filter((d) => d.date >= start);
  const drives = data.items.filter(
    (t) => isDrive(t) && day(t.event.start) >= start && !t.event.data_loss && driveWh(t) !== null,
  );
  const km = drives.reduce((n, r) => n + (r.event.values.distance_km ?? 0), 0);
  const first = Date.parse(rows[0]?.from ?? data.latest);
  // A sleeping car can have a pair of readings weeks apart. Use that
  // change once, and only if both observations fall inside the selection.
  const incoming = (r: ActivityDay) => (r.overnight && Date.parse(r.overnight.from) >= first ? r.overnight : null);
  const moving = sum(rows, (r) => r.driving_kwh + (incoming(r)?.driving_kwh ?? 0));
  const idle = sum(rows, (r) => r.parked_kwh + (incoming(r)?.parked_kwh ?? 0));
  const other = sum(rows, (r) => r.unassigned_kwh + (incoming(r)?.unassigned_kwh ?? 0));
  const total = moving + idle + other;
  const measured = rows.some((d) => d.measured || incoming(d) !== null);
  const interrupted = rows.some((d) => d.incomplete);
  const partial =
    interrupted ||
    rows.length < count ||
    (!rows[0]?.measured &&
      !rows[0]?.overnight &&
      !data.earlier &&
      !data.days.some((d) => d.date < start && d.measured));
  const charge = costOf(rows);
  const per100 =
    measured &&
    km > 0 &&
    charge.rate !== null &&
    charge.efficiency !== null &&
    total >= 0 &&
    !interrupted &&
    !data.truncated
      ? ((total / charge.efficiency) * charge.rate) / km
      : null;
  return { rows, km, moving, idle, other, total, measured, partial, charge, per100, drives, start };
}
export function costOf(rows: readonly ActivityDay[]) {
  const grid = sum(rows, (d) => d.home?.grid_kwh ?? 0);
  const priced = sum(rows, (d) => d.home?.priced_kwh ?? 0);
  const partial = rows.some((d) => d.home === null || d.home.incomplete);
  const amount =
    (partial && priced === 0) || (!grid && !rows.some((d) => d.measured || d.overnight))
      ? null
      : sum(rows, (d) => d.home?.euros ?? 0);
  const rate = !partial && priced > 0 && amount !== null ? (100 * amount) / priced : null;
  const gain = sum(rows, (d) => d.home?.matched_gain_kwh ?? 0);
  const matched = sum(rows, (d) => d.home?.matched_grid_kwh ?? 0);
  const efficiency = matched > 0 && gain > 0 ? gain / matched : null;
  return { grid, amount, rate, efficiency, partial };
}
export function grouping(date: string, period: number) {
  if (period === 365) return date.slice(0, 7);
  if (period >= 90) return adjust(date, -((new Date(date + 'T00:00:00Z').getUTCDay() + 6) % 7));
  return date;
}
const months = [
  'tammi',
  'helmi',
  'maalis',
  'huhti',
  'touko',
  'kesä',
  'heinä',
  'elo',
  'syys',
  'loka',
  'marras',
  'joulu',
];
export function tickDate(date: string, period: number, boundary = false) {
  if (period !== 365) return calendarLabel(date);
  return boundary ? date.slice(5, 7) + '/' + date.slice(2, 4) : (months[Number(date.slice(5, 7)) - 1] ?? '');
}
export function costGroups(rows: readonly ActivityDay[], period: number) {
  return Array.from(
    Map.groupBy(rows, (d) => grouping(d.date, period)),
    ([key, group]) => {
      const first = group[0]?.date ?? key,
        last = group.at(-1)?.date ?? key;
      const cut =
        period === 365
          ? first.slice(8) !== '01' || adjust(last, 1).slice(8) !== '01'
          : period === 90 && group.length < 7;
      return {
        key,
        first,
        last,
        label: first === last ? calendarLabel(first) : dates(first, last),
        ...costOf(group),
        cut,
      };
    },
  );
}
