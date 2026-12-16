import type { BatteryHistory } from 'telemetry-web-api-client';
import { show } from './data.js';
export function moduleRange(history: BatteryHistory | undefined) {
  const low = history?.module_min.segments.at(-1)?.at(-1)?.last,
    high = history?.module_max.segments.at(-1)?.at(-1)?.last;
  return low !== undefined && high !== undefined ? show(low, '', 0) + '–' + show(high, '°C', 0) : '–';
}
