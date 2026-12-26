import { describe, it, expect } from 'vitest';
import type { Gaps } from 'telemetry-web-api-client';
import { nearby, reading, trace } from './trace.js';

const clear: Gaps = { items: [], truncated: false };
const at = (ms: number) => new Date(ms).toISOString();
const row = (ms: number, value: number | null) => ({ at: at(ms), value });
const loss: Gaps = {
  items: [{ from: at(3000), to: at(3500), kind: 'queue_full', count: { of: 'records', value: 1 } }],
  truncated: false,
};

describe('shared drive cursor', () => {
  it('uses the closest observation per channel, including the tolerance boundary', () => {
    const speed = [row(1000, 15), row(5000, 17)];
    expect(nearby(speed, 3000, 'speed_kmh', clear)).toEqual({ time: 1000, value: 15 });
    expect(nearby(speed, 3001, 'speed_kmh', clear)).toEqual({ time: 5000, value: 17 });
    expect(nearby(speed, 7001, 'speed_kmh', clear)).toBeNull();
    expect(nearby([row(33000, 54)], 3000, 'energy_kwh', clear)).toEqual({ time: 33000, value: 54 });
    expect(nearby([], 3000, 'soc_percent', clear)).toBeNull();
  });
  it('leaves invalid, sparse, and lost intervals open', () => {
    const speed = [row(1000, 15), row(5000, 17), row(6000, null), row(7000, 0), row(30000, 19)];
    expect(nearby(speed, 5900, 'speed_kmh', clear)).toBeNull();
    expect(nearby(speed, 3200, 'speed_kmh', loss)).toBeNull();
    expect(trace(speed, 'speed_kmh', clear, 0, 30000)?.path.match(/L/g)).toHaveLength(1);
    expect(trace(speed, 'speed_kmh', loss, 0, 30000)?.path).not.toContain('L');
    expect(trace(speed, 'speed_kmh', { ...clear, truncated: true }, 0, 30000)?.path).not.toContain('L');
    expect(trace([row(3000, null)], 'outside_c', clear, 0, 30000)).toBeNull();
  });
  it('holds the last observation until the next row, an invalid marker, or a loss', () => {
    const cabin = [row(200000, 21), row(900000, 22), row(960000, null), row(990000, 0)];
    const read = (t: number, gaps = clear) => reading(cabin, t, 'inside_c', gaps);
    expect(read(49999)).toBeNull();
    expect(read(50000)).toBe(21);
    expect(read(899999)).toBe(21);
    expect(read(900000)).toBe(22);
    expect(read(970000)).toBeNull();
    expect(read(995000)).toBe(0);
    const lost: Gaps = { ...loss, items: loss.items.map((g) => ({ ...g, from: at(300000), to: at(310000) })) };
    expect(read(299999, lost)).toBe(21);
    expect(read(400000, lost)).toBeNull();
    expect(read(900000, lost)).toBe(22);
    expect(reading([], 3000, 'inside_c', clear)).toBeNull();
  });
  it('plots measured zero while keeping an absent series empty', () => {
    expect(trace([], 'energy_kwh', clear, 0, 30000)).toBeNull();
    expect(nearby([row(1, 0)], 1, 'energy_kwh', clear)).toEqual({ time: 1, value: 0 });
  });
});
