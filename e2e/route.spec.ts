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

for (const phone of [false, true]) {
  const mode = phone ? 'dark' : 'light';
  test.describe('drive route ' + mode, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 840 }, hasTouch: phone, colorScheme: mode });
    test('keeps positions private while selecting and replaying a drive', async ({ page, context, baseURL }, info) => {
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
        await r.abort();
      });
      await page.goto('/?end=2026-11-25&days=1&kind=drive');
      const rows = page.locator('.journal-row');
      await rows.first().click();
      const detail = page.waitForRequest((r) => new URL(r.url()).pathname === '/api/v1/drive');
      const request = page.waitForRequest((r) => new URL(r.url()).pathname === '/api/v1/drive/route');
      await page.getByRole('button', { name: 'Tutki ajoa' }).click();
      for (const selected of await Promise.all([detail, request])) {
        expect(new URL(selected.url()).search).toBe('');
        expect(selected.method()).toBe('POST');
        expect(selected.postDataJSON()).toEqual({ start: '2026-11-25T09:00:00Z', end: '2026-11-25T09:02:00Z' });
      }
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
      await route.screenshot({ path: info.outputPath(mode + '.png') });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
      expect((await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze()).violations).toEqual([]);
      await expect(path).toBeVisible();
      await slider.press('Escape');
      const resources = await page.evaluate(() => performance.getEntriesByType('resource').map((entry) => entry.name));
      expect(resources.map(decodeURIComponent).join(' ')).not.toMatch(/2026-11-25T09:(00|02):00/);
      await rows.last().click();
      await page.getByRole('button', { name: 'Tutki ajoa' }).click();
      await expect(page.locator('.route-sparse')).toContainText('ei ole sijaintihavaintoja');
      expect(external).toHaveLength(0);
      expect(await cspViolations(page)).toEqual([]);
    });

    for (const shape of ['pair', 'gap', 'diagonal']) {
      test('labels and cursor for a ' + shape, async ({ page }) => {
        const samples = [
          { at: '2026-11-25T09:00:00Z', position: { latitude: 10.001, longitude: 10 } },
          { at: '2026-11-25T09:00:05Z', position: { latitude: 10, longitude: 10.004 } },
        ];
        if (shape === 'diagonal') {
          samples.splice(1, 0, { at: '2026-11-25T09:00:02Z', position: { latitude: 10.0005, longitude: 10.002 } });
        }
        const loss = {
          kind: 'zmq_shortfall',
          from: '2026-11-25T09:00:02Z',
          to: '2026-11-25T09:00:03Z',
          count: { of: 'messages', value: 1 },
        };
        await page.route('**/api/v1/drive/route', async (route) => {
          await route.fulfill({
            json: { samples, truncated: false, gaps: { items: shape === 'gap' ? [loss] : [], truncated: false } },
          });
        });
        await page.goto('/?end=2026-11-25&days=1&kind=drive');
        await page.locator('.journal-row').first().click();
        await page.getByRole('button', { name: 'Tutki ajoa' }).click();
        const route = page.getByRole('region', { name: 'Ajoreitti' });
        const first = route.getByText('Alku', { exact: true });
        await expect(first).toBeVisible();
        await expect(route.getByText('Loppu', { exact: true })).toBeVisible();
        const badge = route.locator('.route-position');
        await expect(badge).toBeVisible();
        const labelBox = await first.boundingBox();
        const badgeBox = await badge.boundingBox();
        if (!labelBox || !badgeBox) throw new Error('Missing start or GPS label');
        expect(badgeBox.y + badgeBox.height).toBeLessThanOrEqual(labelBox.y);
        const slider = page.locator('.inspection').getByRole('slider');
        await slider.press('Home');
        await expect(route.locator('.route-marker')).toBeVisible();
        if (shape !== 'diagonal') {
          await expect(route).toContainText('Vain kaksi sijaintihavaintoa');
          await expect(route.locator('.route-full')).toHaveAttribute(
            'd',
            shape === 'gap' ? /^M[^L]+M[^L]+$/ : /^M[^M]+L[^M]+$/,
          );
        }
        await slider.press('ArrowRight');
        await slider.press('ArrowRight');
        await expect(route.locator('.route-marker')).toHaveCount(shape === 'gap' ? 0 : 1);
        await route.locator('.route-last circle').click();
        await expect(slider).toHaveValue('5000');
        await expect(route.locator('.route-marker')).toBeVisible();
      });
    }
  });
}
