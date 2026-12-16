import type { SignalValue } from 'telemetry-web-api-client';

import { formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';

const { wheels } = fi.technical;
const states: Readonly<Record<string, string>> = fi.technical.states;
export const tyres = [
  ['TpmsPressureFl', wheels.front_left],
  ['TpmsPressureFr', wheels.front_right],
  ['TpmsPressureRl', wheels.rear_left],
  ['TpmsPressureRr', wheels.rear_right],
] as const;

// Tesla reports tyre pressure in bar. Round only for the display.
export function pressurePsi(bar: number) {
  return bar * 14.503773773;
}

type Format = 'PSI' | '%' | 'min' | 'version' | 'flags' | 'state' | 'sentry' | 'yesNo';

function warning(flags: Record<string, boolean>): string {
  const affected: string[] = Object.entries(wheels).flatMap(([key, name]) => (flags[key] === true ? [name] : []));
  if (Object.keys(wheels).some((key) => flags[key] === undefined)) affected.push(fi.technical.incomplete);
  return affected.length === 0 ? fi.technical.noWarnings : affected.join(' · ');
}

// The snapshot preserves the vehicle's value type, including unknown enum codes.
// Only an expected value gets a unit or a translated state.
export function readingText(value: SignalValue | undefined, format: Format): string {
  if (value === undefined) return fi.technical.absent;
  switch (value.kind) {
    case 'invalid':
      return fi.technical.invalid;
    case 'not_shown':
      return fi.technical.notShown;
    case 'enum':
      return (
        ((format === 'state' || format === 'sentry') && value.label !== null ? states[value.label] : undefined) ??
        fi.technical.unknownState(value.number)
      );
    case 'flags':
      if (format === 'flags') return warning(value.flags);
      break;
    case 'text':
      if (!value.text.trim() && !value.truncated) return fi.technical.blank;
      if (format === 'version') return value.truncated ? fi.technical.shortVersion(value.text) : value.text;
      break;
    case 'boolean':
      if (format === 'sentry') return value.value ? fi.technical.sentryOn : fi.technical.sentryOff;
      if (format === 'yesNo') return value.value ? fi.technical.yes : fi.technical.no;
      break;
    case 'integer':
    case 'number':
      if (format === 'PSI') return `${formatNumber(pressurePsi(value.value), 0)} PSI`;
      if (format === '%' || format === 'min') return `${formatNumber(value.value, 2)} ${format}`;
      break;
  }
  return fi.technical.unknown;
}
