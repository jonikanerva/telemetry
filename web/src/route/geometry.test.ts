import { describe, it, expect } from 'vitest';
import type { DriveRoute } from 'telemetry-web-api-client';
import { fit, lines, marker, track } from './geometry.js';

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
