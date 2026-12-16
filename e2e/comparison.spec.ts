import { accessible, dashboard, sizes } from './dashboard-support.js';
import { expect, recordForeignRequests, test } from './support.js';
for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height } });
    test('seasonal comparisons use direction, aggregate readings and a single bounded page at a time', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      const reads: string[] = [];
      const foreign = recordForeignRequests(page, baseURL ?? '');
      page.on('request', (r) => {
        reads.push(new URL(r.url()).pathname);
      });
      await page.goto('/ajot/tilastot');
      const select = page.getByRole('combobox', { name: 'Reitti ja suunta' });
      await expect(select.locator('option')).toHaveCount(3);
      await expect(page.locator('.stats-foot')).toContainText('6 ajoa');
      await expect(page.locator('.season-cards')).toContainText('Talvella 117 Wh/km enemmän kuin kesällä.');
      await expect(page.locator('.season-cards')).toContainText('Esilämmitys havaittu');
      await select.selectOption({ label: 'Koti → Työpaikka' });
      await expect(page.locator('.stats-foot')).toContainText('3 ajoa');
      await expect(page.getByRole('button', { name: /Vertaile ajoja/ })).toHaveCount(0);
      expect(reads.filter((r) => r === '/api/v1/activity').length).toBeLessThanOrEqual(13);
      expect(reads.filter((r) => r.startsWith('/api/v1/drive') || r === '/api/v1/calendar')).toEqual([]);
      expect(foreign).toEqual([]);
      await accessible(page);
    });
  });
}
test('the previous read API remains authenticated, validates selection, and returns no location', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'comparison');
  const post = async (starts: string) =>
    page.request.post('/api/v1/drive-comparison', {
      headers: { origin: baseURL ?? '' },
      data: { end: '2026-11-25', days: '7', starts },
    });
  const response = await post('2026-11-24T06:00:00Z,2026-11-25T06:00:00Z');
  expect(response.status()).toBe(200);
  expect(response.headers()['cache-control']).toBe('no-store');
  expect(await response.text()).not.toMatch(/latitude|longitude|vehicle_id/);
  expect(await response.json()).toMatchObject({ included: 2 });
  expect((await post('invalid-instant')).status()).toBe(400);
});
