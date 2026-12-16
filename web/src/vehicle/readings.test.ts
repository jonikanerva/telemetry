import { expect, test } from 'vitest';
import { pressurePsi, readingText } from './readings.js';

test('preserves the absence, type and precision of a technical observation', () => {
  expect(readingText(undefined, 'PSI')).toBe('Ei havaintoa');
  expect(readingText({ kind: 'number', value: 2.87 }, 'PSI')).toBe('42 PSI');
  expect(readingText({ kind: 'invalid' }, 'PSI')).toBe('Virheellinen arvo');
  expect(pressurePsi(1)).toBeCloseTo(14.50377, 5);
  expect(pressurePsi(0)).toBe(0);
  expect(readingText({ kind: 'integer', value: 0 }, '%')).toBe('0 %');
  expect(readingText({ kind: 'text', text: ' ', truncated: false }, 'version')).toBe('Tyhjä teksti');
  expect(readingText({ kind: 'boolean', value: false }, 'yesNo')).toBe('Ei');
  expect(readingText({ kind: 'enum', label: null, number: 45 }, 'state')).toBe('Tuntematon tila (45)');
  expect(readingText({ kind: 'enum', label: 'SentryModeStateOff', number: 1 }, 'state')).toBe('Pois');
  expect(readingText({ kind: 'flags', flags: { front_left: false } }, 'flags')).toBe('Puutteelliset tiedot');
});

test('boolean Sentry reports indicate on or off without assuming an enum state', () => {
  expect(readingText({ kind: 'boolean', value: true }, 'sentry')).toBe('Päällä');
  expect(readingText({ kind: 'boolean', value: false }, 'sentry')).toBe('Pois');
  expect(readingText({ kind: 'enum', label: 'SentryModeStateArmed', number: 3 }, 'sentry')).toBe('Valvoo');
  expect(readingText({ kind: 'enum', label: null, number: 99 }, 'sentry')).toBe('Tuntematon tila (99)');
});
