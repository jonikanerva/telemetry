import type { ActivityDay } from 'telemetry-web-api-client';
import { useNavigate, useSearch } from '@tanstack/react-router';
import { dayRanges, keys, type Days } from './Shared.js';
import { adjust, calendarLabel, dates, driveWh, energyUsed, isDrive, show, type Journal } from './data.js';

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
  const first = Date.parse(rows[0]?.from ?? data.latest);
  // The drive's first reading may precede the gear change. Retain the
  // evidence of an excluded interval even if it measured exactly zero.
  const clippedDrives = new Set<string>();
  let total = 0,
    measured = false;
  const byEvent = new Map<string, number>();
  const drivingStarts = new Set<string>();
  let moving: number | null = null,
    idle: number | null = null,
    other: number | null = null;
  for (const { allocation, kwh, from } of rows.flatMap((d) => d.usage)) {
    if (Date.parse(from) < first) {
      if (allocation.kind === 'drive') clippedDrives.add(allocation.start);
      continue;
    }
    measured = true;
    total += kwh;
    if (allocation.kind === 'unknown') {
      other = (other ?? 0) + kwh;
    } else {
      byEvent.set(allocation.start, (byEvent.get(allocation.start) ?? 0) + kwh);
      if (allocation.kind === 'parked') idle = (idle ?? 0) + kwh;
      else {
        drivingStarts.add(allocation.start);
        moving = (moving ?? 0) + kwh;
      }
    }
  }
  // The range limits energy pairs, not the drive that owns each pair.
  // Never divide a partial drive's measured use by whole-trip kilometres.
  const drives = data.items.filter((t) => isDrive(t) && drivingStarts.has(t.event.start));
  const until = Date.parse(rows.at(-1)?.to ?? data.latest);
  for (const drive of drives) {
    const e = drive.event;
    const observed = byEvent.get(e.start);
    const whole = energyUsed(drive);
    if (
      Date.parse(e.start) < first ||
      e.end === null ||
      Date.parse(e.end) > until ||
      e.data_loss ||
      driveWh(drive) === null ||
      whole === null ||
      observed === undefined ||
      Math.abs(whole - observed) > 0.00001
    ) {
      clippedDrives.add(e.start);
    }
  }
  const matched = drives.length === drivingStarts.size && drives.every((d) => !clippedDrives.has(d.event.start));
  const km = matched && drives.length > 0 ? drives.reduce((n, r) => n + (r.event.values.distance_km ?? 0), 0) : null;
  const incomplete = rows.some((d) => d.incomplete) || data.truncated;
  const partial =
    incomplete ||
    rows.length < count ||
    (!rows[0]?.usage.length && !data.earlier && !data.days.some((d) => d.date < start && d.usage.length > 0));
  const charge = costOf(rows);
  // A drive with a gap can leave energy in the unassigned subtotal
  // without contributing kilometres. Keep that subtotal out of the ratio.
  const unmatchedDrive =
    data.truncated ||
    data.items.some(
      ({ event }) =>
        event.kind === 'drive' &&
        Date.parse(event.start) < until &&
        (event.end === null || Date.parse(event.end) > first) &&
        !drivingStarts.has(event.start),
    );
  const driveOnly = km === null || (other !== null && other !== 0 && unmatchedDrive);
  const whole = drives.filter((d) => !clippedDrives.has(d.event.start));
  const estimateKm = km ?? whole.reduce((n, d) => n + (d.event.values.distance_km ?? 0), 0);
  const estimateKwh = driveOnly ? whole.reduce((n, d) => n + (byEvent.get(d.event.start) ?? 0), 0) : total;
  const batteryPer100 = measured && estimateKm > 0 && estimateKwh >= 0 ? (100 * estimateKwh) / estimateKm : null;
  const gridPer100 = batteryPer100 !== null && charge.efficiency !== null ? batteryPer100 / charge.efficiency : null;
  const per100 = gridPer100 !== null && charge.rate !== null ? (gridPer100 * charge.rate) / 100 : null;
  return {
    rows,
    km,
    moving,
    idle,
    other,
    total,
    measured,
    partial,
    charge,
    driveOnly,
    estimateKm,
    batteryPer100,
    gridPer100,
    per100,
    drives,
    start,
    byEvent,
    clippedDrives,
  };
}
export function costOf(rows: readonly ActivityDay[]) {
  const grid = sum(rows, (d) => d.home?.grid_kwh ?? 0);
  const priced = sum(rows, (d) => d.home?.priced_kwh ?? 0);
  const meterPartial = rows.some((d) => d.home === null || d.home.incomplete);
  const pricePartial = priced < grid - 0.00001;
  const partial = meterPartial || pricePartial;
  const amount =
    (partial && priced === 0) || (!grid && !rows.some((d) => d.usage.length > 0))
      ? null
      : sum(rows, (d) => d.home?.euros ?? 0);
  const rate = priced > 0 && amount !== null ? (100 * amount) / priced : null;
  const gain = sum(rows, (d) => d.home?.matched_gain_kwh ?? 0);
  const matched = sum(rows, (d) => d.home?.matched_grid_kwh ?? 0);
  const efficiency = matched > 0 && gain > 0 ? gain / matched : null;
  const partialLoss = efficiency !== null && matched < grid - 0.00001;
  return { grid, priced, amount, rate, efficiency, partial, meterPartial, pricePartial, partialLoss };
}
/** The reasons that a home charging total is a subtotal. */
export function costGaps(c: ReturnType<typeof costOf>) {
  return [
    c.pricePartial
      ? c.priced > 0
        ? 'Hinnoiteltu ' + show(c.priced, 'kWh', 2) + ' / ' + show(c.grid, 'kWh', 2) + '.'
        : 'Latauksen hinta puuttuu.'
      : null,
    c.meterPartial && c.grid > 0 ? 'Verkosta ladatun energian mittaus on vajaa.' : null,
  ].filter((gap) => gap !== null);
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
