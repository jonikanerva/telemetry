import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';
import type { Request } from '@playwright/test';

test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'inspection', url: baseURL ?? '' }]);
  await recordCspViolations(page);
});

const endpoint = 'https://tiles.openfreemap.org';
const background = {
  version: 8,
  sources: {},
  layers: [{ id: 'base', type: 'background', paint: { 'background-color': '#304358' } }],
};

for (const phone of [false, true]) {
  const mode = phone ? 'dark' : 'light';
  test.describe('drive route ' + mode, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 840 }, hasTouch: phone, colorScheme: mode });
    test('keeps positions private, scrubs the route, and opens a map only for this drive', async ({
      page,
      context,
      baseURL,
    }, info) => {
      const external: Request[] = [];
      const assets: string[] = [];
      await context.route(/^https?:\/\//, async (r) => {
        const url = new URL(r.request().url());
        if (url.origin === baseURL) {
          if (url.pathname.startsWith('/assets/')) assets.push(url.pathname);
          await r.continue();
          return;
        }
        external.push(r.request());
        if (url.origin !== endpoint) {
          await r.abort();
          return;
        }
        await r.fulfill({ headers: { 'access-control-allow-origin': '*' }, json: background });
      });
      await page.goto('/?end=2026-11-25&days=1&kind=drive');
      const rows = page.locator('.journal-row');
      await rows.first().click();
      const request = page.waitForRequest((r) => r.url().endsWith('/api/v1/drive/route'));
      await page.getByRole('button', { name: 'Tutki ajoa' }).click();
      const selected = await request;
      expect(selected.method()).toBe('POST');
      expect(selected.postDataJSON()).toEqual({ start: '2026-11-25T09:00:00Z', end: '2026-11-25T09:02:00Z' });
      const route = page.getByRole('region', { name: 'Ajoreitti' });
      await expect(route).toContainText('17 GPS-pistettä');
      const slider = page.locator('.inspection').getByRole('slider');
      await slider.press('Home');
      await expect(route.locator('.route-marker')).toBeVisible();
      const path = route.locator('.route-full');
      expect((await path.getAttribute('d'))?.match(/M/g)).toHaveLength(2);
      await slider.press('End');
      await expect(route.locator('.route-past')).toHaveAttribute('d', (await path.getAttribute('d')) ?? '');
      const start = route.locator('.route-first circle');
      if (phone) await start.tap();
      else await start.click();
      await expect(slider).toHaveValue('0');
      await page.getByRole('button', { name: 'Toista 30×' }).click();
      await expect.poll(async () => Number(await slider.inputValue())).toBeGreaterThan(0);
      await page.getByRole('button', { name: 'Pysäytä' }).click();
      await slider.press('Home');
      for (let i = 0; i < 8; i++) await slider.press('Shift+ArrowRight');
      await expect(route.locator('.route-marker')).toHaveCount(0);
      await expect(route).toContainText('Ei sijaintia');
      expect(assets.some((p) => /basemap|maplibre|tiles.worker/.test(p))).toBe(false);
      await route.getByRole('button', { name: 'Taustakartta' }).click();
      await expect(route).toContainText('IP-osoitteesi');
      expect(external).toHaveLength(0);
      await route.getByRole('button', { name: 'Avaa OpenFreeMap' }).click();
      await expect(route.getByText('Ladataan taustakarttaa…')).toHaveCount(0);
      await expect(route.locator('.maplibregl-canvas')).toBeVisible();
      await route.getByRole('button', { name: 'Lähennä karttaa' }).click();
      await route.getByRole('button', { name: 'Sovita' }).click();
      await slider.press('End');
      await expect(route.locator('.route-marker')).toBeVisible();
      expect(external.map((r) => r.url())).toEqual([endpoint + '/styles/' + (phone ? 'dark' : 'positron')]);
      for (const r of external) {
        expect(r.method()).toBe('GET');
        expect(r.postData()).toBeNull();
        const headers = await r.allHeaders();
        for (const key of ['authorization', 'cookie', 'referer']) expect(headers[key]).toBeUndefined();
      }
      await route.screenshot({ path: info.outputPath(mode + '.png') });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
      expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
      await route.getByRole('button', { name: 'Sulje kartta' }).click();
      await expect(route.locator('.route-map')).toHaveCount(0);
      await expect(path).toBeVisible();
      await slider.press('Escape');
      await rows.last().click();
      await page.getByRole('button', { name: 'Tutki ajoa' }).click();
      await expect(page.locator('.route-sparse')).toContainText('ei ole sijaintihavaintoja');
      expect(external).toHaveLength(1);
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('map service failure leaves the route and measurements usable', async ({ page, context }) => {
  await context.route('https://tiles.openfreemap.org/**', async (route) => {
    await route.abort();
  });
  await page.goto('/?end=2026-11-25&days=1&kind=drive');
  await page.locator('.journal-row').first().click();
  await page.getByRole('button', { name: 'Tutki ajoa' }).click();
  await page.getByRole('button', { name: 'Taustakartta' }).click();
  await page.getByRole('button', { name: 'Avaa OpenFreeMap' }).click();
  await expect(page.locator('.route')).toContainText('Taustakartta ei latautunut');
  await expect(page.locator('.route-full')).toBeVisible();
  await expect(page.locator('[data-channel="speed_kmh"]')).toContainText('0 km/h');
});
