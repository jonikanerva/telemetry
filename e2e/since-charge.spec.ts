import AxeBuilder from '@axe-core/playwright';
import { calendarScenario, loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await calendarScenario(page, baseURL ?? '');
  await recordCspViolations(page);
});

for (const width of [1280, 320]) {
  test.describe('energy at ' + String(width), () => {
    test.use({ viewport: { width, height: 900 } });
    test('open the signed breakdown, inspect its readings and return to the same selection', async ({ page }, info) => {
      await page.goto('/?end=2026-11-25&days=7&kind=drive');
      await page.getByRole('link', { name: 'Viime latauksesta' }).click();
      const net = page.getByRole('region', { name: 'Akun nettomuutos' });
      await expect(net.locator('strong')).toHaveText('−8 kWh');
      await expect(net.getByRole('button', { name: /Ajoarviot/ })).toContainText('2 / 3 ajoa');
      await expect(net.getByRole('button').locator('b')).toHaveText(['−7 kWh', '0 kWh', '−1 kWh']);
      const events = page.locator('#energy-events');
      await expect(events).toContainText('56,33 km mukana · 124 Wh/km');
      await expect(events).toContainText('Ei mukana ajosummassa');
      const first = events.locator('summary').first();
      await first.press('Enter');
      await expect(events.locator('details[open]')).toContainText('24.11.2026 klo 08.00.00');
      await expect(events.locator('details[open]')).toContainText('tietohäviö');
      await expect(page.getByRole('region', { name: 'Mittausten rajat' })).toContainText('24.11.2026 klo 00.45.00');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await page.screenshot({ fullPage: true, path: info.outputPath('energy-' + colorScheme + '.png') });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
        expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
      }
      await events.getByRole('button', { name: 'Tutki ajoa' }).click();
      await expect(events.locator('.inspection-stats')).toContainText('207 Wh/km');
      await expect(events.locator('.inspection-stats')).toContainText('30 min');
      await expect(events.getByRole('slider')).toHaveAttribute('aria-valuetext', /^08\.00\.00/);
      await events.getByRole('button', { name: 'Piilota ajon mittaukset' }).click();
      await first.press('Enter');
      await net.getByRole('button', { name: /Pysäköinti/ }).click();
      await expect(events.locator('summary')).toHaveCount(3);
      await events.locator('summary').first().click();
      await expect(events.locator('details[open]')).toContainText('0 kWh');
      await net.getByRole('button', { name: /Kohdistamatta/ }).click();
      await expect(events.locator('summary')).toHaveCount(1);
      await events.locator('summary').click();
      await expect(events.locator('details[open]')).toContainText('49 kWh');
      await expect(events.locator('details[open]')).toContainText('48 kWh');
      await page.getByRole('link', { name: 'Takaisin yleiskatsaukseen' }).click();
      await expect(page.getByLabel('Jakson viimeinen päivä')).toHaveValue('2026-11-25');
      await expect(page.getByRole('link', { name: '7 pv' })).toHaveAttribute('aria-current', 'page');
      await expect(page.getByRole('button', { name: 'Ajot', exact: true })).toHaveAttribute('aria-pressed', 'true');
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('recomputes at midnight without borrowing a later end or reading', async ({ page, baseURL }) => {
  await page.goto('/?end=2026-11-23&days=1&view=energy');
  await expect(page.getByText(/Lataus on kesken/)).toBeVisible();
  const next = page.getByRole('button', { name: 'Seuraava päivä' });
  await next.click();
  await expect(page.locator('.energy-summary strong')).toHaveText('−5 kWh');
  await page.getByLabel('Jakson viimeinen päivä').fill('2026-11-26');
  await expect(page.getByText(/Nettomuutokseen tarvitaan/)).toBeVisible();
  await expect(page.getByText('0 energialukemaa')).toBeVisible();
  await next.click();
  await expect(page.getByText('1 energialukema')).toBeVisible();
  await expect(page.getByText('Ladattu määrä ei ole tiedossa.')).toBeVisible();
  await expect(page.locator('.energy-summary')).toHaveCount(0);
  const scenario = async (value: string) => {
    await page.context().addCookies([{ name: 'telemetry_test_scenario', value, url: baseURL ?? '' }]);
    await page.getByRole('button', { name: 'Päivitä' }).click();
  };
  await scenario('charge-missing-end');
  await expect(page.getByText(/Latauksen loppua ei tiedetä/)).toBeVisible();
  await expect(page.getByText('Loppu tuntematon')).toBeVisible();
  await scenario('s3-asleep');
  await expect(page.getByText(/ei löytynyt latauksen alkua/)).toBeVisible();
  await expect(page.locator('.status-line')).toContainText('auto nukkuu tai on verkon ulkopuolella');
  await scenario('s3-unavailable');
  await expect(page.locator('.energy-page')).toHaveAttribute('data-state', 'unavailable');
  await expect(page.getByText(/ei löytynyt latauksen alkua/)).toHaveCount(0);
});
