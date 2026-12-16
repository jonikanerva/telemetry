// Helpers of the journeys that need a session (S2, and S4 for the battery
// view).
//
// The test server has one session store and one login throttle for all
// tests (playwright.config.ts runs one worker). Call `resetAuth` before a
// test that logs in, so the test starts with no session, a full throttle
// bucket, and the real clock.
import type { APIRequestContext, CDPSession, Page } from '@playwright/test';

import { expect } from './support.js';

/**
 * The agent token of the test server (ADR 0020). It is a test-only value:
 * playwright.config.ts gives the server its SHA-256 digest. It is never a
 * real token.
 */
export const AGENT_TOKEN = '5a'.repeat(32);

/** The name of the session cookie (ADR 0012). */
export const SESSION_COOKIE = '__Host-telemetry_session';

/** Ends every session, fills the throttle bucket, and resets the clock. */
export async function resetAuth(request: APIRequestContext): Promise<void> {
  const response = await request.post('/test-only/auth/reset');
  expect(response.status()).toBe(204);
}

/** Moves the clock of the session rules forward by `seconds`. */
export async function advanceClock(request: APIRequestContext, seconds: number): Promise<void> {
  const response = await request.post(`/test-only/auth/advance?seconds=${String(seconds)}`);
  expect(response.status()).toBe(204);
}

export async function authenticator(cdp: CDPSession) {
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  return authenticatorId;
}

export async function device(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  return { cdp, id: await authenticator(cdp) };
}

export async function operator(page: Page) {
  const issued = await page.request.post('/test-only/auth/recovery');
  expect(issued.status()).toBe(200);
  const code: unknown = await issued.json();
  if (typeof code !== 'string') throw new Error('Missing test code');
  return code;
}

export async function recovery(page: Page, name: string) {
  const code = await operator(page);
  await page.goto('/palautus');
  await page.getByLabel('Avaimen nimi').fill(name);
  await page.getByLabel('Palautuskoodi').fill(code);
  await page.getByRole('button', { name: 'Jatka' }).click();
  await page.getByRole('button', { name: 'Luo pääsyavain' }).click();
  await page.getByRole('button', { name: 'Vahvista uusi pääsyavain' }).click();
  await expect(page.getByRole('button', { name: 'Kirjaudu tällä laitteella' })).toBeVisible();
  return code;
}

export async function enroll(page: Page) {
  await device(page);
  await recovery(page, 'Owner');
}

/** Use the same WebAuthn login as the owner. Keep the page under test
 * free of setup history and dashboard requests. */
export async function openSession(page: Page) {
  const tab = await page.context().newPage();
  try {
    await enroll(tab);
    await tab.goto('/turvallisuus');
    await tab.getByRole('button', { name: 'Kirjaudu tällä laitteella' }).click();
    await expect(tab).toHaveURL(/\/turvallisuus$/u);
    await expect(tab.getByText('Owner', { exact: true })).toBeVisible();
  } finally {
    await tab.close();
  }
}

/** The counts of the test server since the last reset. */
export type AuthStats = { readonly refused_origin: number };

export async function authStats(request: APIRequestContext): Promise<AuthStats> {
  const response = await request.get('/test-only/auth/stats');
  expect(response.status()).toBe(200);
  return (await response.json()) as AuthStats;
}

// Keep the dashboard's Helsinki date in step with the synthetic source.
export async function calendarScenario(page: Page, baseURL: string): Promise<void> {
  await page.clock.setFixedTime('2026-11-27T12:00:00Z');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'calendar', url: baseURL }]);
}
