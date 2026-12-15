import type { TadDrive } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { measured } from '../overview/view-state.js';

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
