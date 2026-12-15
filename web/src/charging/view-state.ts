import type { ChargeCost, ChargeDetail, DcComparison } from 'telemetry-web-api-client';
import { formatDate, formatDuration, formatFixed, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { preciseClock } from '../overview/view-state.js';

export function stamp(at: string): string {
  const ms = Date.parse(at);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

export function duration(detail: ChargeDetail): string {
  const { start, end, state } = detail.event;
  if (end === null) return state === 'in_progress' ? fi.journalOpen : fi.journalMissing;
  const ms = Date.parse(end) - Date.parse(start);
  return ms < 60000 ? fi.journalSeconds(Math.round(ms / 1000)) : formatDuration(ms);
}

export function peak(detail: Pick<ChargeDetail, 'mode' | 'peak'>): string {
  if (detail.peak === null) return fi.notYet;
  return formatNumber(detail.peak) + (detail.mode === 'dc' ? ' kW' : '');
}

export function comparisonNote(pair: DcComparison | null): string | null {
  if (pair === null) return fi.compareStale;
  if (pair.first.length < 2 || pair.second.length < 2) return fi.compareUnpaired;
  return pair.shared === null ? fi.compareDisjoint : null;
}

export function elapsed(seconds: number): string {
  const rounded = Math.round(seconds);
  return fi.compareSeconds(Math.floor(rounded / 60), rounded % 60);
}

export function costLabel(cost: ChargeCost): string {
  if (cost.state !== 'estimate') return fi.chargeCost[cost.state];
  return (cost.complete ? fi.costTotal : fi.costSubtotal) + ' · ' + formatFixed(cost.euros, 2) + ' €';
}
