import type { EnergyEvent, SinceChargeView } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';

export const groups = ['drives', 'parking', 'unassigned'] as const;
export type Group = (typeof groups)[number];

export function periodNote(view: SinceChargeView): string | null {
  if (view.charge === null) return fi.noCharge;
  if (view.charge.state === 'in_progress') return fi.chargingNow;
  if (view.charge.state === 'end_unknown') return fi.unknownChargeEnd;
  return view.net_kwh === null ? fi.waitingEnergy : null;
}

export function coverage(view: SinceChargeView, group: Group): string {
  const events = view[group];
  const count = events.filter((event) => event.included).length;
  switch (group) {
    case 'drives':
      return fi.driveCoverage(count, events.length);
    case 'parking':
      return fi.energyCoverage(count, events.length);
    case 'unassigned':
      return fi.energyIntervals(count);
  }
}

export function driveNote(event: EnergyEvent): string | null {
  if (event.end === null) return fi.journalOpen;
  if (event.distance_km === null) return fi.energyMissingDistance;
  if (event.change_kwh === null) return fi.journalMissingPair;
  if (!event.included) return fi.energyShort;
  if (event.first !== null && Date.parse(event.first.at) > Date.parse(event.start)) return fi.energyDuring;
  return null;
}
