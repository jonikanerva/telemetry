import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, recordForeignRequests, test } from './support.js';
test.use({ timezoneId: 'America/New_York', locale: 'en-US' });
test('the main view keeps warnings attributable to a wheel and does not invent software or pressure readings', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'technical');
  const external = recordForeignRequests(page, baseURL ?? '');
  await page.goto('/auto');
  const panel = page.locator('.b-pressure');
  await expect(panel).toContainText('Rengaspaineet · PSI');
  await expect(panel).toContainText('Painevaroitus · Oikea eturengas');
  await expect(panel.locator('b')).toHaveText([
    /Vasen eturengas.*41/,
    /Oikea eturengas.*40/,
    /Vasen takarengas.*–/,
    /Oikea takarengas.*–/,
  ]);
  await expect(page.locator('.versions')).toContainText('2026.40.1');
  await expect(page.locator('.versions')).not.toContainText(/TAD|Kartat/);
  await expect(page.getByText('Auton tiedot')).toHaveCount(0);
  await expect(page.getByRole('dialog')).toHaveCount(0);
  for (const size of sizes) {
    await page.setViewportSize(size);
    await accessible(page);
  }
  expect(external).toEqual([]);
});
test('a failed TAD read is visible on Auto and the rail can restore the version and trip shares', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/tad?**', (r) => r.fulfill({ status: 200, json: { malformed: true } }));
  await page.goto('/auto');
  const warning = page.getByText('TAD-tietoja ei saatu.');
  await expect(warning).toBeVisible({ timeout: 8000 });
  await expect(page.locator('.versions')).toContainText('2026.40.1');
  await expect(page.locator('.versions')).not.toContainText('14.2.1');
  await expect(page.locator('.row-trip')).toHaveCount(3);
  await page.unroute('**/api/v1/tad?**');
  await page.locator('.rail-time').click();
  await expect(page.locator('.versions')).toContainText('14.2.1');
  await expect(page.locator('.row-trip').first()).toContainText('TAD 100 %');
  await expect(warning).toHaveCount(0);
});
test('a calendar read contains evidence but no positions, and the protected shape batch is bounded', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'ohjaamo');
  const r = await page.request.get('/api/v1/activity?end=2026-11-27&days=30&prices=false');
  expect(r.status()).toBe(200);
  expect(r.headers()['cache-control']).toBe('no-store');
  expect(await r.text()).not.toMatch(/latitude|longitude|vehicle_id|vin"|position|drive_positions/i);
  expect(await r.json()).toMatchObject({ usable_kwh: expect.closeTo(75, 3), earlier: true });
  const drive = { start: '2026-11-24T06:00:00Z', end: '2026-11-24T06:30:00Z' };
  const batch = async (n: number, origin: string) =>
    page.request.post('/api/v1/drive/previews', {
      headers: { origin },
      data: { drives: Array.from({ length: n }, () => drive) },
    });
  const url = baseURL ?? '';
  expect((await batch(0, url)).status()).toBe(400);
  expect((await batch(9, url)).status()).toBe(400);
  expect((await batch(1, 'https://other.invalid')).status()).toBe(403);
  const response = await batch(1, url);
  expect(response.status()).toBe(200);
  expect(response.headers()['cache-control']).toBe('no-store');
  expect(await response.text()).not.toMatch(/latitude|longitude|2026|vehicle|place|GPS/);
  const sample = (await response.json()) as { shapes: { segments: { x: number; y: number }[][] }[] };
  const segments = sample.shapes[0]?.segments;
  expect(segments).toHaveLength(1);
  expect(segments?.flat().every((p) => p.x >= 0 && p.x <= 1 && p.y >= 0 && p.y <= 1)).toBe(true);
});
test('a sparse car and a server failure retain distinct states', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 's3-no-data-yet');
  await page.goto('/auto');
  await expect(page.getByText('Tältä ajalta ei ole vielä tietoja.')).toBeVisible();
  await expect(page.locator('.dial-link')).not.toContainText('0 km');
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.reload();
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.getByText('Tältä ajalta ei ole vielä tietoja.')).toHaveCount(0);
});
