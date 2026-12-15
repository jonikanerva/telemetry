import AxeBuilder from '@axe-core/playwright';
import { TEST_PASSWORD, loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await page.clock.setFixedTime('2026-11-27T21:37:00Z');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charge-plan', url: baseURL ?? '' }]);
  await recordCspViolations(page);
});

for (const [size, width, height] of [
  ['phone', 320, 840],
  ['landscape', 1024, 600],
  ['desktop', 1440, 900],
] as const) {
  test.describe(size, () => {
    test.use({ viewport: { width, height }, hasTouch: size !== 'desktop' });
    test('a bookmark returns through login to the Finnish price comparison', async ({ page, baseURL }, info) => {
      const origins = new Set<string>();
      page.on('request', (r) => {
        origins.add(new URL(r.url()).origin);
      });
      const reply = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/v1/next-charge');
      await page.goto('/next-charge');
      await expect(page).toHaveURL(/\/login\?redirect=%2Fnext-charge$/);
      await page.getByLabel('Salasana', { exact: true }).fill(TEST_PASSWORD);
      await page.getByRole('button', { name: 'Kirjaudu sisään' }).press('Enter');
      await expect(page).toHaveURL(/\/next-charge$/);
      const response = await reply;
      expect(response.status()).toBe(200);
      expect(await response.text()).not.toMatch(/latitude|longitude|vehicle_id|vin"|locatedathome|bearer|spot_price/i);
      const answer = page.locator('.plan-answer');
      await expect(answer).toContainText('Aloita huomenna klo 00.00');
      await expect(answer).toContainText('Erittäin edullinen');
      const cards = page.locator('.plan-target');
      await expect(cards).toHaveCount(3);
      await expect(cards.first()).toContainText('70 % Auton raja');
      await expect(cards.first()).toContainText('0,49 €');
      await expect(cards.first()).toContainText('6,50 c/kWh');
      await expect(cards.first()).toContainText('Nyt alkaen 1,27 €');
      await expect(cards.first()).toContainText('Säästö 0,78 €');
      await expect(cards.nth(1)).toContainText('1 h 22 min');
      await expect(cards.nth(1)).toContainText('Jakson keskihinnalla 1,35 €');
      await expect(cards.last()).toContainText('Jakson keskihinnalla 4,50 €');
      await expect(cards.last()).toContainText('4,14 €');
      await expect(page.locator('.plan-notes')).toContainText('28.11.2026 klo 07.00');
      await expect(page.locator('.plan-notes')).toContainText('Haussa 15 min lisäaikaa');
      await expect(page.locator('.plan-notes')).toContainText('häviölisä 0 %');
      await expect(cards.last()).toContainText('Kallis');
      await expect(page.locator('.plan-observations')).toContainText('6 min sitten');
      await expect(page.locator('.plan-notes')).toContainText('Julkaistut kokonaishinnat');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await page.screenshot({ fullPage: true, path: info.outputPath(size + '-' + colorScheme + '.png') });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
        if (size !== 'phone')
          expect(await page.locator('.plan').evaluate((e) => e.getBoundingClientRect().bottom)).toBeLessThanOrEqual(
            height,
          );
        expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
      }
      expect([...origins]).toEqual([new URL(baseURL ?? '').origin]);
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('reached limit, insufficient coverage, stale input and a failed read have no bargain indicator', async ({
  page,
  baseURL,
}) => {
  const scenario = async (value: string) => {
    await page.context().addCookies([{ name: 'telemetry_test_scenario', value, url: baseURL ?? '' }]);
  };
  await loginByApi(page, baseURL ?? '');
  await scenario('charge-limit');
  await page.goto('/next-charge');
  const cards = page.locator('.plan-target');
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText('80 % Auton raja');
  await expect(cards.first()).toContainText('Latausta ei tarvita');
  await expect(cards.last()).toContainText('Julkaistut hinnat eivät riitä');
  await expect(page.locator('.plan-rating')).toHaveCount(0);
  const refresh = page.getByRole('button', { name: 'Päivitä' });
  await scenario('charge-old-limit');
  await refresh.press('Enter');
  const answer = page.locator('.plan-answer');
  await expect(answer).toContainText('Latausrajasta on vain vanha tieto');
  await expect(answer).toContainText('Vertailu 80 % · huomenna klo 00.00 · 1,18 €');
  await expect(answer.locator('.plan-rating')).toHaveCount(0);
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText('80 %');
  await expect(page.locator('.plan-target[data-limit="true"]')).toHaveCount(0);
  await scenario('charge-stale');
  await refresh.press('Enter');
  await expect(page.locator('.plan-answer')).toContainText('Akun lukema on vanhentunut');
  await expect(cards).toHaveCount(0);
  await expect(answer).not.toContainText('Vertailu');
  await scenario('s3-no-data-yet');
  await refresh.press('Enter');
  await expect(page.locator('.plan-answer')).toContainText('Akun varaustaso puuttuu');
  await scenario('fault-database-unavailable');
  await refresh.press('Enter');
  await expect(page.getByTestId('failure')).toContainText('Tietoja ei saatu');
  await expect(page.locator('.plan-answer')).toHaveCount(0);
});
