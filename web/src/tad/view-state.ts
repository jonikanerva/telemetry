import type { TadDrive } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { formatNumber } from '../format/format.js';

export type Manual = Extract<TadDrive['evidence'], { kind: 'observed' }>['manual'][number];

export function tadShare(evidence: TadDrive['evidence'] | undefined) {
  return evidence?.kind === 'observed' ? formatNumber(evidence.share_percent, 0) + ' %' : null;
}

export function manualReading({ stage, km, brake, accelerator }: Manual) {
  const distance = km < 1 ? formatNumber(Math.round(km * 100) * 10, 0) + ' m' : formatNumber(km, 1) + ' km';
  const pedals = [brake && fi.tad.brake, accelerator && fi.tad.accelerator].filter(Boolean).join(' ja ');
  return { label: fi.tad.stages[stage], distance, pedals };
}
