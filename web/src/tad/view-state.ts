import type { TadDrive } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { formatNumber } from '../format/format.js';
import { measured } from '../overview/view-state.js';

// A lower bound must not round up or resemble an exact counter ratio.
export function tadShare(evidence: TadDrive['evidence'] | undefined) {
  if (evidence?.kind !== 'observed') return null;
  if (evidence.share_percent !== null) return formatNumber(evidence.share_percent, 0) + ' %';
  const minimum = evidence.minimum_share_percent;
  if (minimum === null) return null;
  return minimum < 1 ? '> 0 %' : '≥ ' + formatNumber(Math.floor(minimum), 0) + ' %';
}

export function driveReading({ evidence }: TadDrive) {
  if (evidence.kind !== 'observed') {
    return { label: fi.tad.unknown, detail: fi.tad.reasons[evidence.kind], share: null };
  }
  return {
    label: measured(evidence.assisted_km, 'km'),
    detail: evidence.partial ? fi.tad.partial : fi.tad.complete,
    share: evidence.share_percent === null ? null : measured(evidence.share_percent, '%'),
  };
}
