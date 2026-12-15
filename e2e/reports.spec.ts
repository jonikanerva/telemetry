// The same shell on desktop and a narrow touch viewport. Only synthetic
// scenarios are served, through the real routes and session checks.
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';

import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await recordCspViolations(page);
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'data', url: baseURL ?? '' }]);
});

test('keyboard order follows the header, range, refresh and chart', async ({ page }) => {
  await page.goto('/battery?range=30d');
  const nav = page.getByRole('navigation', { name: 'Näkymät' });
  await expect(nav.getByRole('link')).toHaveText(['Yleiskatsaus', 'Akku', 'Kulutus']);
  await expect(nav.getByRole('link', { name: 'Akku' })).toHaveAttribute('aria-current', 'page');
  const range = page.getByRole('navigation', { name: 'Aikaväli' });
  await expect(range.getByRole('link', { name: '30 pv' })).toHaveAttribute('aria-current', 'page');
  await page.getByRole('link', { name: 'Siirry sisältöön' }).focus();
  for (const control of [
    page.getByRole('button', { name: 'Kirjaudu ulos' }),
    nav.getByRole('link', { name: 'Yleiskatsaus' }),
    nav.getByRole('link', { name: 'Akku' }),
    nav.getByRole('link', { name: 'Kulutus' }),
    page.getByRole('link', { name: 'Auton tiedot' }),
    ...(await range.getByRole('link').all()),
    page.getByRole('button', { name: 'Päivitä' }),
  ]) {
    await page.keyboard.press('Tab');
    await expect(control).toBeFocused();
    await expect(control).toHaveCSS('outline-style', 'solid');
  }
  const soc = page.getByRole('figure', { name: 'Varaustaso' });
  await expect(soc).toBeVisible();
  await page.keyboard.press('Tab');
  const cursor = soc.getByRole('slider', { name: /Varaustaso/ });
  await expect(cursor).toBeFocused();
  await expect(soc.locator('.chart-frame')).toHaveCSS('outline-style', 'solid');
  await expect(soc.getByTestId('chart-readout')).toContainText('61');
  await page.keyboard.press('Home');
  await expect(cursor).toHaveValue('0');
  await page.keyboard.press('ArrowRight');
  await expect(cursor).toHaveValue('1');
  await page.keyboard.press('Tab');
  await expect(soc.getByText('Näytä taulukkona')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(soc.getByRole('table')).toBeVisible();
  expect(await cspViolations(page)).toEqual([]);
});

async function checkPhone(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme });
    const result = await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze();
    expect(result.violations, colorScheme).toEqual([]);
  }
}

test.describe('phone', () => {
  test.use({ viewport: { width: 320, height: 740 }, hasTouch: true });
  test('the last reading keeps its time and missing energy stays unknown', async ({ page, baseURL }) => {
    await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 's3-stale', url: baseURL ?? '' }]);
    await page.goto('/battery?range=24h');
    await expect(page.getByTestId('fetched-at')).toContainText('Data on myöhässä.');
    await expect(page.locator('.measurement strong')).toHaveText(['70 %', 'ei tietoa', 'ei tietoa']);
    await expect(page.locator('.measurement small')).toHaveText('tänään klo 12.00');
    await checkPhone(page);
  });

  test('tap the range, both charts and navigation without page overflow', async ({ page, baseURL }) => {
    await page.goto('/battery?range=7d');
    const nav = page.getByRole('navigation', { name: 'Näkymät' });
    const soc = page.getByRole('figure', { name: 'Varaustaso' });
    const illustration = page.locator('.battery-overview img');
    await expect(illustration).toBeVisible();
    await illustration.evaluate((img: HTMLImageElement) => img.decode());
    await expect(page.locator('.measurement strong')).toHaveText(['61 %', '56,3 kWh', '75,3 kWh']);
    await checkPhone(page);
    await page.getByRole('link', { name: '30 pv' }).tap();
    await expect(page).toHaveURL(/battery\?range=30d$/);
    await soc.getByRole('img').tap();
    await expect(soc.getByTestId('chart-readout')).toContainText('%');
    await soc.getByText('Näytä taulukkona').tap();
    await expect(soc.getByRole('table')).toBeVisible();
    await page
      .context()
      .addCookies([{ name: 'telemetry_test_scenario', value: 'consumption-data', url: baseURL ?? '' }]);
    await nav.getByRole('link', { name: 'Kulutus' }).tap();
    await expect(nav.getByRole('link', { name: 'Kulutus' })).toHaveAttribute('aria-current', 'page');
    const chart = page.getByRole('figure', { name: 'Kulutus ja ulkolämpötila' });
    await expect(chart).toBeVisible();
    await checkPhone(page);
    await chart.getByRole('img').tap();
    await expect(chart.getByTestId('scatter-readout')).toContainText('Wh/km');
    await chart.getByRole('slider').press('End');
    await expect(chart.getByTestId('scatter-readout')).toContainText('datan menetys ajon aikana');
    expect(await cspViolations(page)).toEqual([]);
  });
});

// Use native touch events so the browser decides whether to cancel
// the pointer stream and take over the vertical scroll.
test.describe('chart scrolling', () => {
  test.use({ viewport: { width: 320, height: 740 }, hasTouch: true });
  for (const report of [
    { route: 'battery', scenario: 'data', title: 'Varaustaso', readout: 'chart-readout', unit: '%' },
    {
      route: 'consumption',
      scenario: 'consumption-data',
      title: 'Kulutus ja ulkolämpötila',
      readout: 'scatter-readout',
      unit: 'Wh/km',
    },
  ]) {
    test(`scrolling over ${report.route} preserves the previous selection`, async ({ page, baseURL }) => {
      await page
        .context()
        .addCookies([{ name: 'telemetry_test_scenario', value: report.scenario, url: baseURL ?? '' }]);
      await page.goto(`/${report.route}?range=7d`);
      const chart = page.getByRole('figure', { name: report.title });
      const plot = chart.getByRole('img');
      const readout = chart.getByTestId(report.readout);
      await chart.getByRole('slider').press('End');
      await expect(readout).toContainText(report.unit);
      const selected = await readout.innerText();
      await plot.evaluate((svg) => {
        svg.scrollIntoView({ block: 'center' });
      });
      const start = await page.evaluate(() => window.scrollY);
      const target = report.route === 'battery' ? plot : chart.getByTestId('scatter-point').first();
      const finger = await target.evaluate((element) => {
        const rect = element.getBoundingClientRect();
        return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
      });
      const session = await page.context().newCDPSession(page);
      await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [finger] });
      await session.send('Input.dispatchTouchEvent', {
        type: 'touchMove',
        touchPoints: [{ x: finger.x, y: finger.y - 100 }],
      });
      await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      await session.detach();
      await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(start);
      await expect(readout).toHaveText(selected);
      await plot.tap();
      await expect(readout).not.toHaveText(selected);
      await expect(readout).toContainText(report.unit);
    });
  }
});
