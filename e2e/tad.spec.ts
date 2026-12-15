import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await page.clock.setFixedTime('2026-11-27T12:00:00Z');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'tad', url: baseURL ?? '' }]);
  await recordCspViolations(page);
});

for (const width of [1280, 320]) {
  test.describe('TAD at ' + String(width), () => {
    test.use({ viewport: { width, height: 900 } });
    test('separates the current counter pair from selected drive coverage', async ({ page }, info) => {
      await page.goto('/?end=2026-11-25&days=7&kind=drive');
      await page.getByRole('link', { name: 'TAD' }).click();
      const totals = page.getByRole('region', { name: 'Viimeisestä nollauksesta' });
      await expect(totals).toContainText('27.11.2026 klo 10.40');
      await expect(totals.locator('dd')).toHaveText(['25 %', '8 km', '32,2 km']);
      const drives = page.getByRole('region', { name: 'Jakson päättyneet ajot' });
      const entries = drives.locator('summary');
      await expect(entries).toHaveCount(4);
      await expect(entries.nth(0)).toContainText('9,66 km');
      await expect(entries.nth(0)).toContainText('60 %');
      await expect(entries.nth(0)).toContainText('Koko ajo');
      await expect(entries.nth(1)).toContainText('3,22 km');
      await expect(entries.nth(1)).toContainText('Osa ajosta');
      await expect(entries.nth(1)).not.toContainText('%');
      await expect(entries.nth(2)).toContainText('ristiriidassa');
      await expect(entries.nth(3)).toContainText('alle kaksi TAD-lukemaa');
      await entries.nth(1).press('Enter');
      await expect(drives.locator('details[open]')).toContainText('24.11.2026 klo 10.02.00');
      await expect(drives.locator('details[open]')).toContainText('Osuutta ei voi laskea');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await page.screenshot({ fullPage: true, path: info.outputPath('tad-' + colorScheme + '.png') });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
        expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
      }
      await page.getByRole('link', { name: 'Päivä', exact: true }).click();
      await expect(entries).toHaveCount(1);
      await page.getByRole('button', { name: 'Seuraava päivä' }).click();
      await expect(drives).toContainText('Valitulla jaksolla ei havaittu päättyneitä ajoja.');
      await expect(totals).toContainText('27.11.2026 klo 10.40');
      await page.getByRole('link', { name: 'Takaisin yleiskatsaukseen' }).click();
      await expect(page.getByLabel('Jakson viimeinen päivä')).toHaveValue('2026-11-26');
      await expect(page.getByRole('button', { name: 'Ajot', exact: true })).toHaveAttribute('aria-pressed', 'true');
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('distinguishes a missing pair while asleep from a failed read', async ({ page, baseURL }) => {
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 's3-asleep', url: baseURL ?? '' }]);
  await page.goto('/?end=2026-11-27&days=1&view=tad');
  await expect(page.getByText(/ei löytynyt samanaikaisia lukemia/)).toBeVisible();
  await expect(page.locator('.status-line')).toContainText('auto nukkuu tai on verkon ulkopuolella');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 's3-unavailable', url: baseURL ?? '' }]);
  await page.getByRole('button', { name: 'Päivitä' }).click();
  await expect(page.locator('.tad')).toHaveAttribute('data-state', 'unavailable');
  await expect(page.getByText(/ei löytynyt samanaikaisia lukemia/)).toHaveCount(0);
});
