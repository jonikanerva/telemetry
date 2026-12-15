// The same server calendar, history and login boundary as the application.
// Fixture times are UTC. The browser's zone deliberately differs from Helsinki.
import AxeBuilder from '@axe-core/playwright';
import type { Locator, Page, TestInfo } from '@playwright/test';

import { calendarScenario, loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await calendarScenario(page, baseURL ?? '');
  await recordCspViolations(page);
});

async function layouts(page: Page, info: TestInfo, name: string) {
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme });
    await page.screenshot({ fullPage: true, path: info.outputPath(`${name}-${colorScheme}.png`) });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
    const result = await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze();
    expect(result.violations, colorScheme).toEqual([]);
  }
}

for (const phone of [false, true]) {
  const size = phone ? 'phone' : 'desktop';
  test.describe(size, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 900 }, hasTouch: phone });
    test('open a day, inspect the curve and return to the same week', async ({ page }, info) => {
      await page.goto('/');
      await expect(page).toHaveURL(/\/\?end=2026-11-27&days=7$/);
      await expect(page.getByRole('link', { name: 'Yleiskatsaus' })).toHaveAttribute('aria-current', 'page');
      await expect(page.getByRole('link', { name: '7 pv' })).toHaveAttribute('aria-current', 'page');
      await expect(page.locator('.day-link')).toHaveCount(7);
      const car = page.getByRole('region', { name: 'Viimeisimmät havainnot' });
      for (const value of ['57,5 %', '43,3 kWh', '−2,5 °C', '18,5 °C', 'Lukittu', 'Latausraja 85 %', 'ei arviota']) {
        await expect(car).toContainText(value);
      }
      // Odometer +40.5 miles. Three measured drives, 40 miles and 8 kWh,
      // and one unmeasured 22-second movement. The charge crosses midnight.
      const totals = page.locator('.overview-totals');
      await expect(totals.getByRole('definition').locator('b')).toHaveText([
        '65,18 km',
        '1 h 25 min',
        '124 Wh/km',
        '8 kWh',
      ]);
      await expect(totals).toContainText('64,37 km mukana');
      await expect(totals).toContainText('3 / 4 ajoa');
      await expect(page.locator('[data-day="2026-11-27"]')).toContainText('klo 14.00 asti');
      await expect(page.locator('[data-day="2026-11-26"]')).toContainText('0 kWh');
      await expect(page.locator('[data-day="2026-11-26"]')).toContainText('Vajaa · 1 / 2');
      await expect(page.locator('[data-day="2026-11-23"]')).toContainText('+6 kWh');
      const mixed = page.locator('[data-day="2026-11-24"]');
      await expect(mixed).toContainText('+4 kWh');
      await expect(mixed).toContainText('68 → 64 %');
      await expect(mixed.locator('line.drive')).toHaveCount(2);
      await expect(mixed.locator('line.charge')).toHaveCount(1);
      await layouts(page, info, size + '-week');
      if (phone) {
        await mixed.tap();
      } else {
        await mixed.focus();
        await mixed.press('Enter');
      }
      await expect(page).toHaveURL(/\/\?end=2026-11-24&days=1$/);
      await expect(car).toContainText('57,5 %');
      await expect(page.getByText(/Viimeisin varaus ennen jakson päättymistä/)).toContainText('64 %');
      const chart = page.getByRole('figure', { name: 'Varaustaso' });
      await expect(chart.getByTestId('chart-gap')).toHaveCount(1);
      await expect(chart.getByTestId('chart-line')).toHaveCount(2);
      await expect(page.locator('.daily-events')).toContainText('+4 kWh');
      await expect(page.locator('.daily-events')).not.toContainText('+10 kWh');
      await expect(page.locator('.daily-events')).toContainText('Vajaa mittaus');
      await expect(page.locator('.daily-events')).toContainText('13.30.00–13.30.22');
      await layouts(page, info, size + '-day');
      if (phone) {
        await chart.getByRole('img').tap();
      } else {
        await chart.getByRole('slider').press('Home');
      }
      await expect(chart.getByTestId('chart-readout')).toContainText('%');
      await chart.getByText('Näytä taulukkona').click();
      await expect(chart.getByRole('table')).toContainText('68');
      await page.reload();
      await expect(page.getByRole('heading', { name: 'Päivän tapahtumat' })).toBeVisible();
      await page.goBack();
      await expect(page).toHaveURL(/\/\?end=2026-11-27&days=7$/);
      await expect(mixed).toBeVisible();
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('date selection, previous, next and month keep their calendar bounds', async ({ page }) => {
  await page.goto('/?end=2026-02-29&days=2');
  await expect(page.getByRole('button', { name: 'Seuraava päivä' })).toBeDisabled();
  await page.getByRole('button', { name: 'Edellinen päivä' }).click();
  await expect(page).toHaveURL(/end=2026-11-26&days=7$/);
  await page.getByRole('button', { name: 'Seuraava päivä' }).click();
  await expect(page).toHaveURL(/end=2026-11-27&days=7$/);
  await page.getByLabel('Jakson viimeinen päivä').fill('2026-11-24');
  await page.getByRole('link', { name: '30 pv' }).click();
  await expect(page).toHaveURL(/end=2026-11-24&days=30$/);
  await expect(page.locator('.day-link')).toHaveCount(30);
  await expect(page.locator('.day-link').first()).toHaveAttribute('data-day', '2026-10-26');
  await page.getByRole('link', { name: 'Päivä', exact: true }).click();
  await expect(page).toHaveURL(/end=2026-11-24&days=1$/);
  await page.goBack();
  await expect(page.locator('.day-link')).toHaveCount(30);
  await page.getByRole('link', { name: 'Akku' }).click();
  await expect(page).toHaveURL(/battery\?range=7d$/);
  await page.getByRole('link', { name: 'Kulutus' }).click();
  await expect(page).toHaveURL(/consumption\?range=7d$/);
  await page.getByRole('link', { name: 'Yleiskatsaus' }).click();
  await expect(page).toHaveURL(/end=2026-11-27&days=7$/);
});

test('quiet week, stale reading, and failed refresh stay distinct', async ({ page, baseURL }) => {
  const scenario = async (value: string) =>
    page.context().addCookies([{ name: 'telemetry_test_scenario', value, url: baseURL ?? '' }]);
  await scenario('s3-asleep');
  await page.goto('/');
  const overview = page.locator('section.overview');
  await expect(overview).toHaveAttribute('data-state', 'empty');
  await expect(overview).toContainText('auto nukkuu tai on verkon ulkopuolella');
  await expect(overview).toContainText('Valitulta jaksolta ei ole havaintoja.');
  await expect(overview.locator('.day-link')).toHaveCount(7);
  await scenario('s3-stale');
  const refresh = page.getByRole('button', { name: 'Päivitä' });
  await refresh.click();
  await expect(overview).toHaveAttribute('data-state', 'data');
  await expect(overview.getByRole('status')).toContainText('Data on myöhässä.');
  await expect(overview).toContainText('Ei havaittuja ajoja');
  await expect(overview).toContainText('Ei arviota');
  await expect(overview.locator('.metrics dd b')).toHaveText(['–', '–', '–', '–']);
  await scenario('s3-unavailable');
  await refresh.click();
  await expect(overview).toHaveAttribute('data-state', 'stale_usable');
  await expect(overview.getByRole('status')).toContainText('Päivitys epäonnistui');
  await expect(overview).toContainText('70 %');
  await page.reload();
  await expect(overview).toHaveAttribute('data-state', 'unavailable');
  await expect(overview.locator('.day-link')).toHaveCount(0);
  await scenario('calendar');
  await refresh.click();
  await expect(overview).toHaveAttribute('data-state', 'data');
});

for (const phone of [false, true]) {
  const size = phone ? 'phone' : 'desktop';
  test.describe(`journal ${size}`, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 900 }, hasTouch: phone });
    test('filter, inspect a crossing and a short drive and close without losing the selection', async ({
      page,
    }, info) => {
      await page.goto('/?end=2026-11-27&days=7');
      const journal = page.locator('.daily-events');
      const filter = (name: string) => journal.getByRole('button', { name, exact: true });
      const rows = journal.locator('.journal-row');
      const details = journal.locator('.journal-detail');
      const activate = async (control: Locator) => {
        if (phone) await control.tap();
        else await control.press('Enter');
      };
      await activate(filter('Lataukset'));
      await expect(filter('Lataukset')).toHaveAttribute('aria-pressed', 'true');
      await expect(rows).toHaveCount(3);
      await activate(rows.first());
      await expect(details).toContainText('+10 kWh');
      await expect(details.locator('.journal-portion')).toHaveCount(2);
      await expect(details.locator('.journal-portion').first()).toContainText('+6 kWh');
      await expect(details.locator('.journal-portion').last()).toContainText('+4 kWh');
      await activate(filter('Sulje tiedot'));
      await expect(rows.first()).toBeFocused();
      await activate(page.locator('[data-day="2026-11-24"]'));
      await expect(page).toHaveURL(/kind=charge/);
      await expect(rows).toHaveCount(1);
      await expect(rows.first()).toContainText('+4 kWh');
      await expect(page.getByTestId('chart-activity')).toHaveCount(1);
      await activate(rows.first());
      await expect(details).toContainText('23.11.2026 klo 23.00.00');
      await expect(details).toContainText('24.11.2026 klo 00.45.00');
      await expect(details).toContainText('+10 kWh');
      await expect(details).toContainText('59 %');
      await expect(details).toContainText('72 %');
      await expect(details.locator('.journal-portion')).toContainText('+4 kWh');
      await layouts(page, info, size + '-charge-details');
      await activate(filter('Sulje tiedot'));
      await expect(rows.first()).toBeFocused();
      await activate(filter('Ajot'));
      await expect(rows).toHaveCount(2);
      await expect(page.getByTestId('chart-activity')).toHaveCount(2);
      await expect(page.getByTestId('chart-gap')).toHaveCount(1);
      await activate(rows.first());
      await expect(details).toContainText('Tapahtuman aikana on kirjattu tietohäviö');
      await expect(details).toContainText('24,14 km');
      await activate(filter('Sulje tiedot'));
      await activate(rows.last());
      await expect(details).toContainText('22 s');
      await expect(details).toContainText('Mittausparia ei ole');
      await details.getByRole('button', { name: 'Sulje tiedot' }).press('Escape');
      await expect(rows.last()).toBeFocused();
      await expect(details).toHaveCount(0);
      await activate(filter('Pysäköinti'));
      await expect(rows).toHaveCount(3);
      await activate(rows.first());
      await expect(details).toContainText('0 kWh');
      await expect(details).toContainText('7 h 15 min');
      await page.reload();
      await expect(filter('Pysäköinti')).toHaveAttribute('aria-pressed', 'true');
      await expect(rows).toHaveCount(3);
      await expect(page).toHaveURL(/end=2026-11-24/);
      await activate(filter('Kaikki'));
      await expect(rows).toHaveCount(6);
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('a failed refresh preserves the open journal and recovers with its filter', async ({ page, baseURL }) => {
  const scenario = async (value: string) =>
    page.context().addCookies([{ name: 'telemetry_test_scenario', value, url: baseURL ?? '' }]);
  await page.goto('/?end=2026-11-24&days=1&kind=drive');
  const journal = page.locator('.daily-events');
  const rows = journal.locator('.journal-row');
  await rows.last().click();
  await expect(journal.locator('.journal-detail')).toContainText('22 s');
  const refresh = page.getByRole('button', { name: 'Päivitä' });
  await scenario('s3-unavailable');
  await refresh.click();
  await expect(page.locator('section.overview')).toHaveAttribute('data-state', 'stale_usable');
  await expect(journal.locator('.journal-detail')).toContainText('22 s');
  await scenario('calendar');
  await refresh.click();
  await expect(page.locator('section.overview')).toHaveAttribute('data-state', 'data');
  await expect(journal.getByRole('button', { name: 'Ajot', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(rows).toHaveCount(2);
  await expect(page).toHaveURL(/kind=drive/);
});

test('show the measured day of a charge whose end is unknown', async ({ page, baseURL }) => {
  // The next drive bounds the charge without supplying an actual end.
  await page
    .context()
    .addCookies([{ name: 'telemetry_test_scenario', value: 'charge-missing-end', url: baseURL ?? '' }]);
  await page.goto('/?end=2026-11-23&days=7&kind=charge');
  await expect(page.locator('[data-day="2026-11-23"]')).toContainText('+6 kWh');
  const row = page.locator('.journal-row');
  await expect(row).toContainText('Loppu tuntematon');
  await row.click();
  const details = page.locator('.journal-detail');
  await expect(details.locator('.journal-values')).toContainText('Loppu tuntematon');
  await expect(
    details.locator('.journal-values div').filter({ hasText: 'Akun energiamuutos' }).locator('dd'),
  ).toHaveText('–');
  await expect(details.locator('.journal-portion')).toContainText('23.11.2026');
  await expect(details.locator('.journal-portion')).toContainText('+6 kWh');
});

test.describe('journal row toggle', () => {
  test.use({ viewport: { width: 320, height: 740 }, hasTouch: true });
  test('tapping a row twice returns focus to that row', async ({ page }) => {
    await page.goto('/?end=2026-11-24&days=1&kind=drive');
    const row = page.locator('.journal-row').last();
    await row.tap();
    await expect(page.locator('.journal-detail')).toContainText('22 s');
    await row.tap();
    await expect(row).toHaveAttribute('aria-expanded', 'false');
    await expect(row).toBeFocused();
    await expect(page).toHaveURL(/kind=drive/);
  });
});
