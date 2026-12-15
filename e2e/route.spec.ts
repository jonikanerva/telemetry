import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';
import type { Page, Request } from '@playwright/test';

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

function diagonal(east: number) {
  return [
    { latitude: 10.01, longitude: east },
    { latitude: 10, longitude: 10 },
  ];
}

async function openMap(page: Page, positions: readonly { latitude: number; longitude: number }[]) {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.context().route(endpoint + '/**', async (r) => {
    await r.fulfill({ headers: { 'access-control-allow-origin': '*' }, json: background });
  });
  await page.route('**/api/v1/drive/route', async (r) => {
    await r.fulfill({
      json: {
        samples: positions.map((position, index) => ({
          at: '2026-11-25T09:00:' + String(index * 5).padStart(2, '0') + 'Z',
          position,
        })),
        truncated: false,
        gaps: { items: [], truncated: false },
      },
    });
  });
  await page.goto('/?end=2026-11-25&days=1&kind=drive');
  await page.locator('.journal-row').first().click();
  await page.getByRole('button', { name: 'Tutki ajoa' }).click();
  const route = page.getByRole('region', { name: 'Ajoreitti' });
  await route.getByRole('button', { name: 'Taustakartta' }).click();
  await route.getByRole('button', { name: 'Avaa OpenFreeMap' }).click();
  await expect(route.locator('.maplibregl-canvas')).toBeVisible();
  await expect(route.getByText('Ladataan taustakarttaa…')).toHaveCount(0);
  return route;
}

for (const phone of [false, true]) {
  const mode = phone ? 'dark' : 'light';
  test.describe('drive route ' + mode, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 840 }, hasTouch: phone, colorScheme: mode });
    test('map controls and attribution leave both endpoint labels clear on fit and reset', async ({ page }) => {
      // Run northeast to southwest, with labels in the two opposing corners.
      const route = await openMap(page, diagonal(phone ? 10.0086 : 10.037));
      const checkLabels = async () => {
        await expect(route.getByRole('link')).toHaveCount(3);
        await expect(route.getByRole('button', { name: 'Sovita' })).toBeVisible();
        for (const label of ['Alku', 'Loppu']) {
          const text = route.getByText(label, { exact: true });
          await expect(text).toBeVisible();
          const clear = await text.evaluate((node) => {
            const box = node.getBoundingClientRect();
            const plot = node.closest('svg')?.getBoundingClientRect();
            if (!plot) return false;
            const inside =
              box.left >= plot.left && box.right <= plot.right && box.top >= plot.top && box.bottom <= plot.bottom;
            return (
              inside &&
              [...document.querySelectorAll('.route-zoom, .route-attribution')].every((item) => {
                const rect = item.getBoundingClientRect();
                return (
                  rect.right <= box.left || rect.left >= box.right || rect.bottom <= box.top || rect.top >= box.bottom
                );
              })
            );
          });
          expect(clear, label).toBe(true);
        }
      };
      await checkLabels();
      await route.getByRole('button', { name: 'Lähennä karttaa' }).click();
      await route.getByRole('button', { name: 'Sovita' }).click();
      await checkLabels();
    });

    test('map zoom hides offscreen endpoints and fit restores both labels', async ({ page }) => {
      const route = await openMap(page, diagonal(10.1));
      const labels = route.locator('.route-plane text');
      await expect(labels).toHaveCount(2);
      await route.getByRole('button', { name: 'Lähennä karttaa' }).click();
      await expect(labels).toHaveCount(0);
      await route.getByRole('button', { name: 'Sovita' }).click();
      await expect(labels).toHaveText(['Alku', 'Loppu']);
    });

    for (const edge of ['top', 'bottom']) {
      test('loop labels stay separate when they return at the ' + edge, async ({ page }, info) => {
        const top = edge === 'top';
        const route = await openMap(page, [
          { longitude: 10, latitude: 10 },
          { longitude: 9.9985, latitude: top ? 10.001 : 9.9992 },
          { longitude: 9.999, latitude: top ? 9.9975 : 10.0025 },
          { longitude: 10, latitude: top ? 9.996 : 10.0042 },
          { longitude: 10.0015, latitude: top ? 9.998 : 10.002 },
          { longitude: 10.00006, latitude: 10 },
        ]);
        const labels = route.locator('.route-plane text');
        const checkBadges = async () => {
          await expect(labels).toHaveText(['Alku', 'Loppu']);
          const plot = await route.locator('.route-plane').boundingBox();
          const start = await route.locator('.route-first rect').boundingBox();
          const end = await route.locator('.route-last rect').boundingBox();
          if (!plot || !start || !end) throw new Error('Missing endpoint badges');
          for (const box of [start, end]) {
            expect(box.x).toBeGreaterThanOrEqual(plot.x);
            expect(box.y).toBeGreaterThanOrEqual(plot.y);
            expect(box.x + box.width).toBeLessThanOrEqual(plot.x + plot.width);
            expect(box.y + box.height).toBeLessThanOrEqual(plot.y + plot.height);
          }
          const horizontal = Math.max(start.x, end.x) - Math.min(start.x + start.width, end.x + end.width);
          const vertical = Math.max(start.y, end.y) - Math.min(start.y + start.height, end.y + end.height);
          expect(Math.max(horizontal, vertical)).toBeGreaterThan(0);
        };
        await checkBadges();
        const zoom = route.getByRole('button', { name: 'Lähennä karttaa' });
        await zoom.click();
        await zoom.click();
        await expect(labels).toHaveCount(0);
        await route.getByRole('button', { name: 'Loitonna karttaa' }).click();
        await checkBadges();
        await route.screenshot({ path: info.outputPath('return-' + edge + '.png') });
        await route.getByRole('button', { name: 'Sovita' }).click();
        await checkBadges();
      });
    }

    test('map keyboard stays flat and still supports pan, zoom and reset', async ({ page }) => {
      const route = await openMap(page, diagonal(10.1));
      const canvas = route.locator('.maplibregl-canvas');
      const line = route.locator('.route-full');
      const initial = await line.getAttribute('d');
      if (!initial) throw new Error('Missing fitted route');
      const fit = route.getByRole('button', { name: 'Sovita' });
      await canvas.press('Shift+ArrowUp');
      await expect(line).toHaveAttribute('d', initial);
      await canvas.press('Shift+ArrowLeft');
      await expect(line).toHaveAttribute('d', initial);
      await canvas.press('ArrowRight');
      await expect(line).not.toHaveAttribute('d', initial);
      await fit.click();
      await expect(line).toHaveAttribute('d', initial);
      await canvas.press('=');
      await expect(line).not.toHaveAttribute('d', initial);
      await fit.click();
      await expect(line).toHaveAttribute('d', initial);
    });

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
      const resources = await page.evaluate(() => performance.getEntriesByType('resource').map((entry) => entry.name));
      expect(resources.map(decodeURIComponent).join(' ')).not.toMatch(/2026-11-25T09:(00|02):00/);
      await rows.last().click();
      await page.getByRole('button', { name: 'Tutki ajoa' }).click();
      await expect(page.locator('.route-sparse')).toContainText('ei ole sijaintihavaintoja');
      expect(external).toHaveLength(1);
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
