import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, expect, recordForeignRequests, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'comparison', url: baseURL ?? '' }]);
  await page.goto('/?end=2026-11-25&days=7&kind=drive');
});

for (const phone of [false, true]) {
  const size = phone ? 'phone' : 'desktop';
  test.describe(size, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 900 }, hasTouch: phone });
    test('compare outbound drives and inspect each without losing the selection', async ({ page, baseURL }, info) => {
      const foreign = recordForeignRequests(page, baseURL ?? '');
      const selection = page.url();
      const panel = page.locator('.comparison');
      const toggle = panel.getByText('Vertaile ajoja');
      if (phone) await toggle.tap();
      else await toggle.press('Enter');
      await expect(panel).toContainText('samaan suuntaan');
      const boxes = panel.getByRole('checkbox');
      // Both days have a morning outward trip. Leave the 17:00 return
      // unselected, even though its distance equals the first trip's.
      await expect(boxes).toHaveCount(5);
      const choose = async (index: number) => {
        if (phone) await boxes.nth(index).tap();
        else await boxes.nth(index).press('Space');
      };
      await choose(0);
      await choose(3);
      await choose(4);
      const calculate = panel.getByRole('button', { name: /Laske vertailu/ });
      if (phone) await calculate.tap();
      else await calculate.press('Enter');
      const status = panel.getByRole('status');
      await expect(status).toContainText('1 / 3 ajoa');
      await expect(status).toContainText('Valitse vielä toinen');
      await expect(status).not.toContainText('Wh/km');
      await choose(2);
      await expect(status).toHaveCount(0);
      const response = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/v1/drive-comparison');
      if (phone) await calculate.tap();
      else await calculate.press('Enter');
      const r = await response;
      expect(r.status()).toBe(200);
      expect(new URL(r.url()).search).toBe('');
      expect(r.request().method()).toBe('POST');
      expect(r.request().postDataJSON()).toMatchObject({
        end: '2026-11-25',
        days: '7',
        starts: expect.stringContaining('2026-11-24T06:00:00Z'),
      });
      expect(r.headers()['cache-control']).toBe('no-store');
      expect(await r.text()).not.toMatch(/latitude|longitude|vehicle_id|vin"/i);
      await expect(status).toContainText('2 / 4 ajoa');
      await expect(status).toContainText('64,37 km');
      await expect(status).toContainText('8 kWh');
      await expect(status).toContainText('124 Wh/km');
      const rows = panel.getByRole('article');
      await expect(rows).toHaveCount(4);
      await expect(rows.first()).toContainText('0 °C');
      await expect(rows.first()).toContainText('2 havaintoa');
      await expect(rows.first()).toContainText('48,28 km/h');
      await expect(rows.first()).toContainText('186 Wh/km');
      await expect(rows.nth(1)).toContainText('0 havaintoa');
      await expect(rows.nth(2)).toContainText('Alle kilometrin');
      await expect(rows.last()).toContainText('Akun energian lukemapari puuttuu');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await panel.screenshot({ path: info.outputPath(size + '-' + colorScheme + '.png') });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
        const result = await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze();
        expect(result.violations).toEqual([]);
      }
      const expected = [
        ['24T06:00', '24T06:20'],
        ['25T06:00', '25T07:00'],
        ['25T07:10', '25T07:11'],
        ['25T11:00', '25T11:30'],
      ] as const;
      for (const [index, [start, end]] of expected.entries()) {
        const row = rows.nth(index);
        const inspect = row.getByRole('button', { name: 'Tutki ajoa' });
        const detail = page.waitForResponse((res) => new URL(res.url()).pathname === '/api/v1/drive');
        if (phone) await inspect.tap();
        else await inspect.press('Enter');
        const result = await detail;
        expect(result.status()).toBe(200);
        expect(new URL(result.url()).search).toBe('');
        expect(result.request().method()).toBe('POST');
        expect(result.request().postDataJSON()).toEqual({
          start: '2026-11-' + start + ':00Z',
          end: '2026-11-' + end + ':00Z',
        });
        const before = row.getByRole('button', { name: 'Ennen lähtöä' });
        if (phone) await before.tap();
        else await before.press('Enter');
        if (index === 0) {
          await expect(row).toContainText('Akun lämmitys');
          await expect(row).toContainText('Akun energiamuutos · −1 kWh');
        }
        await row.getByRole('button', { name: 'Piilota ajon mittaukset' }).click();
      }
      await expect(page).toHaveURL(selection);
      await expect(boxes.nth(1)).not.toBeChecked();
      await expect(panel.getByRole('checkbox', { checked: true })).toHaveCount(4);
      await expect(status).toContainText('124 Wh/km');
      expect(foreign).toEqual([]);
    });
  });
}

test('a malformed comparison cannot replace the selection with an empty result', async ({ page }) => {
  await page.route(
    '**/api/v1/drive-comparison',
    async (route) => {
      await route.fulfill({ json: { drives: [] } });
    },
    { times: 1 },
  );
  const panel = page.locator('.comparison');
  await panel.getByText('Vertaile ajoja').click();
  const first = panel.getByRole('checkbox').first();
  await first.check();
  await panel.getByRole('button', { name: /Laske vertailu/ }).click();
  await expect(panel.getByRole('alert')).toContainText('Tietoja ei saatu');
  await expect(first).toBeChecked();
  await panel.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(panel.getByRole('status')).toContainText('1 / 1 ajoa');
});
