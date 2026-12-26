import type { DriveRoute, RouteSample } from 'telemetry-web-api-client';
import { nearestIndex } from '../chart/geometry.js';
import { crosses } from '../inspection/trace.js';

export type Fix = { at: string; ms: number; lng: number; lat: number; join: boolean };
export type XY = { x: number; y: number };
export type Endpoint = { point: XY; label: XY };
export const badge = { width: 52, height: 20 };
// Room for the longest name in the 12 px label font. Both badges share it.
export const badgeWidth = (names: readonly string[]) =>
  Math.max(badge.width, ...names.map((name) => 16 + 7.4 * name.length));
export const toleranceMs = 5000;
const maxGapMs = 30000;

// Keep each badge near its own point. On a loop both may need the same
// side of the points, so reserve the first badge before placing the last.
export function endpoints(points: readonly XY[], width: number, height: number, labelWidth = badge.width) {
  const visible = (p: XY | undefined) => (p && p.x >= 0 && p.x < width && p.y >= 0 && p.y < height ? p : undefined);
  const first = visible(points[0]);
  const last = visible(points.at(-1));
  const inset = 4;
  const pointSpace = 12;
  function place(point: XY | undefined, other: XY | undefined, side: -1 | 1, taken?: XY): Endpoint | undefined {
    if (!point) return undefined;
    const margin = labelWidth / 2 + inset;
    // The zoom column and expand control occupy the right-hand edge.
    const x = Math.min(Math.max(margin, width - margin - 64), Math.max(margin, point.x));
    for (let offset = badge.height / 2 + pointSpace; offset < height; offset += badge.height + inset) {
      for (const y of [point.y + side * offset, point.y - side * offset]) {
        if (Math.min(y, height - y) < badge.height / 2 + inset) continue;
        if (
          other &&
          Math.abs(x - other.x) < labelWidth / 2 + pointSpace &&
          Math.abs(y - other.y) < badge.height / 2 + pointSpace
        )
          continue;
        if (taken && Math.abs(x - taken.x) < labelWidth + inset && Math.abs(y - taken.y) < badge.height + inset)
          continue;
        return { point, label: { x, y } };
      }
    }
    return undefined;
  }
  const start = place(first, last, -1);
  return { start, end: place(last, first, 1, start?.label) };
}

export function track(route: DriveRoute): Fix[] {
  const fixes: Fix[] = [];
  let previous: number | null = null;
  for (const p of route.samples) {
    const time = Date.parse(p.at);
    if (p.position === null) {
      previous = null;
      continue;
    }
    const join = previous !== null && time - previous <= maxGapMs && !crosses(route.gaps, previous, time);
    fixes.push({ at: p.at, ms: time, lng: p.position.longitude, lat: p.position.latitude, join });
    previous = time;
  }
  return fixes;
}

export function marker(route: DriveRoute, t: number): RouteSample | null {
  const p = route.samples[nearestIndex(route.samples, t)];
  if (p === undefined || p.position === null) return null;
  const ms = Date.parse(p.at);
  if (Math.abs(ms - t) > toleranceMs || (ms !== t && crosses(route.gaps, t, ms))) return null;
  return p;
}

// North-up local plane for the network-free view. The online basemap
// supplies its own projection. Neither path snaps to roads.
export function fit(fixes: readonly Fix[], width: number, height: number): XY[] {
  if (!fixes.length) return [];
  const lat = fixes.map((p) => p.lat);
  const lng = fixes.map((p) => p.lng);
  const south = Math.min(...lat),
    north = Math.max(...lat);
  const west = Math.min(...lng),
    east = Math.max(...lng);
  const middle = (north + south) / 2;
  const factor = Math.cos((middle * Math.PI) / 180);
  const scale = Math.min(
    (width - 76) / Math.max(1e-6, (east - west) * factor),
    (height - 112) / Math.max(1e-6, north - south),
  );
  return fixes.map((p) => ({
    x: width / 2 + (p.lng - (east + west) / 2) * factor * scale,
    y: height / 2 + (middle - p.lat) * scale,
  }));
}

export function closest(points: readonly XY[], target: XY) {
  let limit = 30,
    index = -1;
  for (const [i, p] of points.entries()) {
    const d = Math.hypot(p.x - target.x, p.y - target.y);
    if (d < limit) {
      index = i;
      limit = d;
    }
  }
  return index;
}

export function lines(fixes: readonly Fix[], points: readonly XY[]) {
  return points.map((p, i) => (fixes[i]?.join ? 'L' : 'M') + p.x.toFixed(1) + ' ' + p.y.toFixed(1));
}

// The part of the line between two instants, without its gaps.
export function stretch(fixes: readonly Fix[], points: readonly XY[], { from, to }: { from: string; to: string }) {
  const start = Date.parse(from),
    end = Date.parse(to);
  return fixes
    .flatMap((fix, i) => {
      const prior = fixes[i - 1],
        a = points[i - 1],
        b = points[i];
      if (!fix.join || !prior || !a || !b || fix.ms <= start || prior.ms >= end) return [];
      return ['M' + a.x.toFixed(1) + ' ' + a.y.toFixed(1) + 'L' + b.x.toFixed(1) + ' ' + b.y.toFixed(1)];
    })
    .join(' ');
}
