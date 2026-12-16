import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { loginByApi, resetAuth } from './auth-support.js';
import { expect, recordCspViolations, cspViolations, WCAG_AA_TAGS } from './support.js';

export async function scenario(page: Page, baseURL: string | undefined, value: string) {
  const url = baseURL ?? '';
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value, url }]);
}
export async function dashboard(
  page: Page,
  baseURL: string | undefined,
  value = 'calendar',
  now = '2026-11-27T12:00:00Z',
) {
  await resetAuth(page.request);
  await scenario(page, baseURL, value);
  await page.clock.setFixedTime(now);
  await recordCspViolations(page);
  await page.context().route('https://tiles.openfreemap.org/**', async (route) => {
    await route.abort();
  });
  await loginByApi(page, baseURL ?? '');
}
export async function accessible(page: Page) {
  expect(await cspViolations(page)).toEqual([]);
  const issues = (await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations;
  expect(issues.map((i) => [i.id, i.nodes.map((n) => [n.target, n.failureSummary])])).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
}
export const sizes = [
  { name: 'desktop', width: 1280, height: 720 },
  { name: 'phone', width: 320, height: 820 },
] as const;
