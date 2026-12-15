import { describe, it, expect } from 'vitest';
import type { DriveRoute } from 'telemetry-web-api-client';
import { badge, endpoints, fit, lines, marker, track } from './geometry.js';

const at = (seconds: number) => new Date(seconds * 1000).toISOString();
const fix = (seconds: number) => ({ at: at(seconds), position: { latitude: 0, longitude: seconds } });
const route: DriveRoute = {
  truncated: false,
  samples: [fix(0), fix(6), fix(12), { at: at(15), position: null }, fix(19), fix(50), fix(56)],
  gaps: {
    items: [{ from: at(7), to: at(9), count: { of: 'messages', value: 1 }, kind: 'zmq_shortfall' }],
    truncated: false,
  },
};

describe('route evidence', () => {
  it('keeps loop badges apart and inside the plot even at the corners', () => {
    const width = 218,
      height = 256;
    for (const x of [1, width / 2, width - 1]) {
      for (const y of [0, 20.8, 32, 34, height / 2, height - 33, height - 1]) {
        const first = { x, y };
        for (const last of [first, { x: x + 0.5, y: y + 0.5 }, { x, y: y < height / 2 ? y + 42 : y - 42 }]) {
          const { start, end } = endpoints([first, last], width, height);
          if (!start || !end) throw new Error('Missing visible endpoint');
          expect(start.point).toEqual(first);
          expect(end.point).toEqual(last);
          expect(Math.abs(start.label.y - end.label.y)).toBeGreaterThan(badge.height);
          for (const { label } of [start, end]) {
            expect(Math.min(label.y, height - label.y)).toBeGreaterThan(badge.height / 2);
            expect(Math.min(label.x, width - label.x)).toBeGreaterThan(badge.width / 2);
          }
        }
      }
    }
  });

  it('does not reserve space for an offscreen point', () => {
    const first = { x: 1, y: 1 };
    const hidden = { x: -1, y: 1 };
    const { start, end } = endpoints([first, hidden], 218, 256);
    expect(end).toBeUndefined();
    expect(start?.point).toEqual(first);
    expect(endpoints([hidden, first], 218, 256).end?.label).toEqual(start?.label);
  });

  it('breaks at losses, invalid positions and intervals over 30 seconds', () => {
    const fixes = track(route);
    expect(fixes.map((f) => f.join)).toEqual([false, true, false, false, false, true]);
    const path = lines(fixes, fit(fixes, 600, 300)).join('');
    expect(path.match(/M/g)).toHaveLength(4);
    expect(path.match(/L/g)).toHaveLength(2);
  });
  it('does not pin a missing location or carry a sample over a loss', () => {
    expect(marker(route, 8000)).toBeNull();
    expect(marker(route, 14500)).toBeNull();
    expect(marker(route, 24000)?.at).toBe(at(19));
    expect(marker(route, 24001)).toBeNull();
    expect(marker({ ...route, samples: [] }, 0)).toBeNull();
    expect(marker({ ...route, samples: [fix(0)] }, 0)?.at).toBe(at(0));
  });
});
