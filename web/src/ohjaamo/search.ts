import { isCalendarDate } from 'telemetry-web-api-client';
import { parseRange } from '../battery/range.js';

export function historySearch(raw: Record<string, unknown>) {
  const month = raw['kuukausi'];
  const blocks = raw['sivu'];
  return {
    ...(typeof month === 'string' && isCalendarDate(month + '-01') && month.length === 7 && month >= '1970-01'
      ? { kuukausi: month }
      : {}),
    ...(typeof blocks === 'number' && Number.isSafeInteger(blocks) && blocks > 1 && blocks <= 120
      ? { sivu: blocks }
      : {}),
    ...(raw['lyhyet'] === true ? { lyhyet: true } : {}),
  };
}
export type HistorySearch = ReturnType<typeof historySearch>;

export function energySearch(raw: Record<string, unknown>) {
  const range = parseRange(raw['jakso']);
  const part = raw['osa'];
  const osa = part === 'drive' || part === 'parked' || part === 'unknown' ? part : null;
  return { ...(range === null ? {} : { jakso: range }), ...(osa ? { osa } : {}) } as const;
}
