import AxeBuilder from '@axe-core/playwright';
import { TEST_PASSWORD, loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await page.clock.install({ time: '2026-11-27T21:37:00Z' });
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charge-plan', url: baseURL ?? '' }]);
  await recordCspViolations(page);
});

for (const [scenario, minutes] of [
  ['charge-aging', 0],
  ['charge-midnight', 22],
] as const) {
  test(scenario + ' expires an open recommendation before the cache lifetime', async ({ page, baseURL }) => {
    await loginByApi(page, baseURL ?? '');
    if (minutes > 0) await page.clock.fastForward(minutes * 60000);
    await page.context().addCookies([{ name: 'telemetry_test_scenario', value: scenario, url: baseURL ?? '' }]);
    await page.goto('/next-charge');
    const answer = page.locator('.plan-answer');
    await expect(answer).toContainText('Aloita huomenna klo 00.00');
    await expect(answer).toContainText('Erittäin edullinen');
    await page.clock.fastForward(30_000);
    await expect(answer).toBeVisible();
    await page.clock.fastForward(90_000);
    await expect(page.getByText('Vertailu on vanhentunut.', { exact: false })).toBeVisible();
    await expect(answer).toHaveCount(0);
    await expect(page.locator('.plan-rating')).toHaveCount(0);
    // A new estimate can replace the expired one. A late reply for the
    // previous day must not revive its badges.
    if (scenario === 'charge-aging') {
      await page
        .context()
        .addCookies([{ name: 'telemetry_test_scenario', value: 'charge-old-limit', url: baseURL ?? '' }]);
    }
    const refreshed = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/v1/next-charge');
    await page.getByRole('button', { name: 'Päivitä' }).click();
    expect((await refreshed).status()).toBe(200);
    await expect(page.getByRole('button', { name: 'Päivitä' })).toBeEnabled();
    if (scenario === 'charge-aging') {
      await expect(answer).toContainText('Arvio 70 %:iin · 0,49 €');
      await expect(answer.locator('.plan-rating')).toHaveCount(0);
    } else {
      await expect(page.locator('.plan-rating')).toHaveCount(0);
      await expect(page.getByText('Vertailu on vanhentunut.', { exact: false })).toBeVisible();
    }
  });
}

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

test('a sleeping car gets new prices for the last readings and the prices still expire', async ({
  page,
  baseURL,
}, info) => {
  await page.setViewportSize({ width: 1024, height: 600 });
  await loginByApi(page, baseURL ?? '');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charge-stale', url: baseURL ?? '' }]);
  await page.goto('/next-charge');
  const answer = page.locator('.plan-answer');
  await expect(answer).toContainText('Arvio 80 %:iin · 1,18 €');
  await expect(answer).toContainText('Auto nukkuu');
  await expect(answer.locator('.plan-rating')).toHaveCount(0);
  await expect(page.locator('.plan-level')).toContainText('Viimeisin lukema');
  const ages = page.locator('.plan-observations');
  await expect(ages).toContainText('Akku 60 % · 1 h 37 min sitten');
  await expect(ages).toContainText('Viimeisin raja 80 % · 2 h 6 min sitten');
  const cards = page.locator('.plan-target');
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText('80 % Viimeisin raja');
  await expect(cards.first()).toContainText('huomenna 00.00');
  await expect(cards.first()).toContainText('1,18 €');
  await expect(cards.last()).toContainText('4,14 €');
  expect(await page.locator('.plan').evaluate((e) => e.getBoundingClientRect().bottom)).toBeLessThanOrEqual(600);
  await page.screenshot({ path: info.outputPath('sleeping.png') });
  await page.clock.fastForward(301_000);
  await expect(page.getByText('Vertailu on vanhentunut.', { exact: false })).toBeVisible();
  await expect(cards).toHaveCount(0);
  await expect(answer).toHaveCount(0);
});

test('a previous limit can be priced but missing inputs and errors cannot create a bargain', async ({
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
  await expect(answer).toContainText('Arvio 70 %:iin · 0,49 €');
  await expect(answer.locator('.plan-rating')).toHaveCount(0);
  await expect(cards).toHaveCount(3);
  await expect(cards.first()).toContainText('70 % Viimeisin raja');
  await expect(page.locator('.plan-observations')).toContainText('Viimeisin raja 70 % · 20 min sitten');
  await expect(cards.nth(1)).toContainText('80 %');
  await expect(cards.nth(1)).toContainText('1,18 €');
  await scenario('s3-no-data-yet');
  await refresh.press('Enter');
  await expect(page.locator('.plan-answer')).toContainText('Akun varaustaso puuttuu');
  await expect(cards).toHaveCount(0);
  await scenario('fault-database-unavailable');
  await refresh.press('Enter');
  await expect(page.getByTestId('failure')).toContainText('Tietoja ei saatu');
  await expect(page.locator('.plan-answer')).toHaveCount(0);
});
