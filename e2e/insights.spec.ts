import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'en-US' });

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await recordCspViolations(page);
});

async function checkLayout(page: Page) {
  for (const width of [1280, 320]) {
    await page.setViewportSize({ width, height: 820 });
    // ResizeObserver commits the SVG widths on the next render.
    await expect.poll(async () => page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
    for (const colorScheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme });
      expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
    }
  }
  expect(await cspViolations(page)).toEqual([]);
}

test('technical observations keep each report time and distinguish missing states', async ({ page, baseURL }) => {
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'technical', url: baseURL ?? '' }]);
  await page.goto('/battery?range=30d');
  await page.getByRole('link', { name: 'Auton tiedot' }).press('Enter');
  const tyres = page.getByRole('region', { name: 'Rengaspaineet' });
  await expect(tyres).toContainText('2,83 bar');
  const accessible = await tyres.ariaSnapshot();
  expect(accessible).toContain('Vasen eturengas');
  expect(accessible).toContain('tänään klo 13.55');
  expect(accessible).toContain('eilen klo 09.25');
  await expect(tyres).toContainText('Virheellinen arvo');
  await expect(tyres).toContainText('Ei havaintoa');
  await expect(tyres).toContainText('Ei varoituksia');
  await expect(tyres.locator('dd').last()).toContainText('Oikea eturengas');
  const software = page.getByRole('region', { name: 'Ohjelmisto' });
  await expect(software).toContainText('Tyhjä teksti');
  await expect(software).toContainText('38 min');
  await expect(software).toContainText('2026.40.1');
  await expect(page.getByRole('region', { name: 'Asetukset ja lukitus' })).toContainText('Tuntematon tila (77)');
  await checkLayout(page);
  await page.getByRole('main').getByRole('link', { name: 'Akku' }).click();
  await expect(page).toHaveURL(/battery\?range=30d$/);
  // No extrema are present in this snapshot.
  await expect(page.getByText(/Kennoryhmien jännite-eroa ei näytetä/)).toBeVisible();
  await expect(page.getByText(/\d\s*m?V\b/u)).toHaveCount(0);
});

test('cold parking, a reconnect, a loss and sparse, independent battery series', async ({ page, baseURL }) => {
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'battery-history', url: baseURL ?? '' }]);
  await page.goto('/battery?range=24h');
  const parking = page.getByRole('region', { name: 'Varaus pysäköinnin aikana' });
  const stays = parking.locator('summary');
  await expect(stays).toHaveCount(1);
  await expect(stays).toContainText('−1,25 %-yks.');
  await expect(stays).toContainText('2 mittausta · mittausväli 25 min');
  await stays.press('Enter');
  await expect(parking).toContainText('−11 °C');
  await expect(parking).toContainText('27.11.2026 klo 08.14.00');
  await expect(parking).toContainText('27.11.2026 klo 08.39.00');
  await expect(parking.getByText('Havaittu', { exact: false })).toHaveCount(3);
  const capacity = page.getByRole('figure', { name: 'Kapasiteetti' });
  await expect(capacity).toContainText('Jaksolla 1 mittaus');
  await expect(capacity).toContainText('−0,25 kWh');
  await expect(capacity).toContainText('ennen jaksoa, 17.11.2026');
  await expect(page.getByText(/Kennoryhmien jännite-eroa ei näytetä/)).toBeVisible();
  // The two brick voltages in this scenario come from different times.
  await expect(page.getByText(/\d\s*m?V\b/u)).toHaveCount(0);
  for (const [name, time] of [
    ['Akussa jäljellä oleva energia', '13.25'],
    ['Akkumoduulien alin lämpötila', '13.47'],
    ['Akkumoduulien ylin lämpötila', '13.43'],
  ] as const) {
    const figure = page.getByRole('figure', { name });
    await expect(figure.getByTestId('chart-gap')).toHaveCount(1);
    const cursor = figure.getByRole('slider');
    await cursor.press('End');
    await expect(cursor).toHaveAttribute('aria-valuetext', new RegExp(time, 'u'));
    await figure.getByText('Näytä taulukkona').press('Enter');
    await expect(figure.getByRole('table')).toContainText(time);
  }
  await checkLayout(page);
});
