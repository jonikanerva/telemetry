import type { DrivePair, DrivePoint, DriveSignals, Gaps } from 'telemetry-web-api-client';
import { linearScale, nearestIndex } from '../chart/geometry.js';
import { fi } from '../i18n/fi.js';

export const channels = {
  speed_kmh: { label: fi.inspectSpeed, unit: 'km/h', near: 2, join: 15 },
  soc_percent: { label: fi.inspectSoc, unit: '%', near: 30, join: 90 },
  energy_kwh: { label: fi.energyRemaining, unit: 'kWh', near: 30, join: 90 },
  inside_c: { label: fi.inspectCabin, unit: '°C', near: 150, join: 0 },
  outside_c: { label: fi.outdoors, unit: '°C', near: 150, join: 0 },
  module_max_c: { label: fi.inspectHot, unit: '°C', near: 60, join: 240 },
  module_min_c: { label: fi.inspectCold, unit: '°C', near: 60, join: 240 },
} satisfies Record<keyof DriveSignals, { label: string; unit: string; near: number; join: number }>;

export type Field = keyof typeof channels;

export function delta(pair: DrivePair): number | null {
  return pair.start === null || pair.end === null ? null : pair.end.value - pair.start.value;
}

export function valid(points: readonly DrivePoint[]) {
  return points.filter((p): p is { at: string; value: number } => p.value !== null);
}

export function span(points: readonly DrivePoint[]): DrivePair {
  const usable = valid(points);
  return { start: usable[0] ?? null, end: usable.length > 1 ? (usable.at(-1) ?? null) : null };
}

function crosses(gaps: Gaps, a: number, b: number) {
  return (
    gaps.truncated || gaps.items.some((g) => Date.parse(g.from) <= Math.max(a, b) && Date.parse(g.to) >= Math.min(a, b))
  );
}

// Inspect the nearest row, including invalid markers. Never substitute
// a more distant value across a marker or a recorded loss.
export function nearby(rows: readonly DrivePoint[], t: number, field: Field, gaps: Gaps) {
  const p = rows[nearestIndex(rows, t)];
  if (p === undefined || p.value === null) return null;
  const time = Date.parse(p.at);
  if (Math.abs(time - t) > channels[field].near * 1000 || (time !== t && crosses(gaps, time, t))) return null;
  return { time, value: p.value };
}

export function trace(rows: readonly DrivePoint[], field: Field, gaps: Gaps, from: number, to: number) {
  const values = valid(rows).map((p) => p.value);
  const x = linearScale([from, to], [0, 1000]).at;
  if (values.length === 0) return null;
  const min = Math.min(...values);
  const max = Math.max(...values);
  const y = linearScale([field === 'speed_kmh' ? Math.min(min, 0) : min, max], [91, 9]).at;
  let previous: number | null = null;
  const path = rows
    .map((p) => {
      if (p.value === null) {
        previous = null;
        return '';
      }
      const time = Date.parse(p.at);
      const join =
        previous !== null && time - previous <= channels[field].join * 1000 && !crosses(gaps, previous, time);
      previous = time;
      // A round zero-length stroke makes an isolated observation visible.
      return (join ? 'L' : 'M') + x(time).toFixed(2) + ' ' + y(p.value).toFixed(2) + (join ? '' : 'h0');
    })
    .join('');
  return { path, min, max, x, y, count: values.length };
}
