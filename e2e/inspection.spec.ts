import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'inspection', url: baseURL ?? '' }]);
  await recordCspViolations(page);
  await page.goto('/?end=2026-11-25&days=1&kind=drive');
});

for (const phone of [false, true]) {
  const size = phone ? 'phone' : 'desktop';
  test.describe(size, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 900 }, hasTouch: phone });
    test('inspect the same instant across signals and return to the filtered journal', async ({ page }, info) => {
      const rows = page.locator('.journal-row');
      await expect(rows).toHaveCount(2);
      const selection = page.url();
      await rows.first().click();
      const inspect = page.getByRole('button', { name: 'Tutki ajoa' });
      const response = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/v1/drive');
      await inspect.click();
      const r = await response;
      expect(r.status()).toBe(200);
      expect(await r.text()).not.toMatch(/latitude|longitude|vehicle_id|vin"/i);
      const panel = page.locator('.inspection-body');
      await expect(panel).toContainText('621 Wh/km');
      await expect(panel).toContainText('Energian lähtölukema edeltää ajoa');
      await expect(panel).toContainText('6 °C');
      await expect(panel.locator('.inspection-stats')).toContainText('2 min');
      await expect(panel.locator('.inspection-stats')).toContainText('1,61 km');
      await expect(panel.locator('.inspection-stats')).toContainText('−2 %-yks.');
      await expect(panel.locator('.inspection-stats')).toContainText('48,28 km/h');
      const sources = panel.getByText('Lukemien ajat ja yksiköt');
      await sources.click();
      await expect(panel.getByText(/Nopeus 2 s, matkamittari ja akun energia 30 s, varaustaso 60 s/)).toBeVisible();
      await expect(panel.getByText(/Vaihteen ja lataustilan muutokset/)).toBeVisible();
      await sources.click();
      const slider = panel.getByRole('slider');
      const speed = panel.locator('[data-channel="speed_kmh"]');
      const chart = speed.locator('svg');
      await chart.scrollIntoViewIfNeeded();
      const box = await chart.boundingBox();
      if (box === null) throw new Error('Chart not rendered');
      const middle = { x: box.width / 2, y: box.height / 2 };
      if (phone) await chart.tap({ position: middle });
      else await chart.click({ position: middle });
      await expect(speed).toContainText('48,3 km/h');
      await expect(speed).toContainText('11.01.00');
      await expect(panel.locator('[data-channel="soc_percent"]')).toContainText('11.00.58');
      await expect(panel.locator('[data-channel="energy_kwh"]')).toContainText('11.01.03');
      await expect(slider).toHaveAttribute('aria-valuetext', /48,3.*64.*60,5/);
      await slider.press('Shift+ArrowRight');
      await expect(speed).toContainText('Ei lähihavaintoa');
      await slider.press('End');
      await expect(speed).toContainText('0 km/h');
      if (phone) {
        await chart.evaluate((svg) => {
          svg.scrollIntoView({ block: 'center' });
        });
        const start = await page.evaluate(() => window.scrollY);
        const finger = await chart.evaluate((svg) => {
          const rect = svg.getBoundingClientRect();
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
        await expect(slider).toHaveAttribute('aria-valuetext', /^11\.02\.00/);
      }
      await slider.press('Home');
      await slider.press('ArrowRight');
      await expect(slider).toHaveAttribute('aria-valuetext', /^11\.00\.01/);
      await panel.getByRole('button', { name: 'Lämpötilat' }).click();
      await expect(slider).toHaveAttribute('aria-valuetext', /^11\.00\.01/);
      await expect(panel.locator('[data-channel="inside_c"]')).toContainText('21 °C');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await panel.getByRole('button', { name: colorScheme === 'light' ? 'Nopeus ja akku' : 'Ennen lähtöä' }).click();
        await panel.screenshot({ path: info.outputPath(`${size}-${colorScheme}.png`) });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
        const result = await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze();
        expect(result.violations).toEqual([]);
      }
      await expect(panel).toContainText('Jakson aikana havaittiin latausta.');
      await expect(panel).toContainText('Akun energiamuutos · +1 kWh');
      await expect(panel).toContainText('Sulatus · 10.50.10');
      await expect(panel).toContainText('Akun lämmitys');
      await slider.press('Escape');
      await expect(rows.first()).toBeFocused();
      await expect(page).toHaveURL(selection);
      await rows.last().click();
      await inspect.click();
      await expect(panel).toContainText('Ei arviota');
      await expect(panel.locator('.inspection-stats')).toContainText('22 s');
      await expect(speed).toContainText('Ei havaintoja');
      await panel.getByRole('button', { name: 'Lämpötilat' }).click();
      await expect(panel.locator('[data-channel="outside_c"]')).toContainText('Ei havaintoja');
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('a failed detail read leaves the journal usable and can be retried', async ({ page }) => {
  await page.route(
    '**/api/v1/drive?*',
    async (route) => {
      await route.fulfill({
        status: 400,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Bad Request',
          detail: 'Selection changed.',
          status: 400,
          code: 'invalid_request',
        },
      });
    },
    { times: 1 },
  );
  await page.locator('.journal-row').first().click();
  await page.getByRole('button', { name: 'Tutki ajoa' }).click();
  await expect(page.locator('.inspection').getByRole('alert')).toContainText('Tietoja ei saatu');
  await page.locator('.inspection').getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(page.locator('.inspection-stats')).toContainText('621 Wh/km');
});
