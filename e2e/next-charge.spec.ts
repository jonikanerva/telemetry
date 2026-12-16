import { TEST_PASSWORD, loginByApi, resetAuth } from './auth-support.js';
import { accessible, scenario } from './dashboard-support.js';
import { expect, recordCspViolations, recordForeignRequests, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await page.clock.install({ time: '2026-11-27T21:37:00Z' });
  await scenario(page, baseURL, 'charge-plan');
  await recordCspViolations(page);
});

for (const [size, width, height] of [
  ['phone', 320, 840],
  ['landscape', 1024, 600],
  ['laptop', 1280, 720],
  ['desktop', 1440, 900],
] as const) {
  test.describe(size, () => {
    test.use({ viewport: { width, height }, hasTouch: size !== 'desktop' });
    test('the car bookmark restores after login and the slider changes every estimate without a network roundtrip', async ({
      page,
      baseURL,
    }, info) => {
      const foreign = recordForeignRequests(page, baseURL ?? '');
      const requests: string[] = [];
      page.on('request', (r) => {
        if (new URL(r.url()).pathname === '/api/v1/next-charge') requests.push(r.method());
      });
      const reply = page.waitForResponse('**/api/v1/next-charge');
      await page.goto('/lataus');
      await expect(page).toHaveURL(/\/login\?redirect=%2Flataus$/);
      await page.getByLabel('Salasana', { exact: true }).fill(TEST_PASSWORD);
      await page.getByRole('button', { name: 'Kirjaudu sisään' }).press('Enter');
      await expect(page).toHaveURL(/\/lataus$/);
      const response = await reply;
      expect(response.status()).toBe(200);
      const body = await response.text();
      expect(body).not.toMatch(/latitude|longitude|vehicle_id|vin"|locatedathome|bearer|spot_price/i);
      expect(JSON.parse(body)).toMatchObject({
        deadline: '2026-11-28T05:00:00Z',
        reserve_minutes: 15,
        targets: expect.arrayContaining([
          {
            percent: 90,
            car_limit: false,
            grid_kwh: 22.5,
            minutes: 123,
            now_euros: expect.any(Number),
            recommendation: { state: 'insufficient' },
          },
        ]),
      });
      const slider = page.getByRole('slider', { name: 'Lataustavoite' });
      const view = page.locator('.charging-view');
      const answer = page.locator('#answer');
      await expect(slider).toHaveAttribute('aria-valuetext', '80 %');
      await expect(answer).toContainText('Halpaa');
      await expect(answer).toContainText('1,18 €');
      await expect(answer).toContainText('7,83 c/kWh');
      await expect(answer).toContainText('0:00 – 1:22');
      await expect(answer).toContainText('1 h 22 min');
      await expect(view).not.toContainText(/Auton raja|Edullisin|viimeistään|Säästö|Nyt alkaen|Tavoite:/);
      await expect(page.locator('.target-taps button')).toHaveText(['60 %', '70 %', '80 %', '90 %', '100 %']);
      const bounds = await slider.boundingBox();
      if (!bounds) throw new Error('Missing slider');
      if (size !== 'phone') {
        expect(bounds.height).toBeGreaterThanOrEqual(64);
        expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(height);
      }
      await page.screenshot({ path: info.outputPath(size + '.png'), fullPage: true });
      await accessible(page);
      await slider.press('ArrowLeft');
      await expect(answer).toContainText('Todella halpaa');
      await expect(answer.locator('.best-icon')).toHaveText('🤑');
      await expect(answer).toContainText('0,49 €');
      await expect(answer).toContainText('6,50 c/kWh');
      await slider.press('Home');
      await expect(answer).toContainText('Ei ladattavaa');
      await expect(answer.locator('.price-grade svg')).toBeVisible();
      await expect(answer).toContainText('0,00 €');
      const last = page.getByRole('button', { name: '100 %', exact: true });
      if (size === 'desktop') await last.click();
      else await last.tap();
      await expect(answer).toContainText('4,14 €');
      await expect(answer.locator('.price-grade')).toHaveText('Keskihintaista');
      await expect(view).toHaveAttribute('data-band', 'normal');
      await expect(slider).toHaveAttribute('aria-valuetext', '100 %');
      await slider.press('ArrowLeft');
      await expect(answer).toContainText('Julkaistut hinnat eivät riitä');
      await expect(answer.locator('.price-light')).toHaveCount(0);
      await page.mouse.move(bounds.x + bounds.width * 0.75, bounds.y + bounds.height / 2);
      await page.mouse.down();
      await page.mouse.move(bounds.x + bounds.width * 0.5, bounds.y + bounds.height / 2, { steps: 5 });
      await page.mouse.up();
      await expect(slider).toHaveAttribute('aria-valuetext', '80 %');
      expect(requests).toEqual(['GET']);
      expect(foreign).toEqual([]);
    });
  });
}

for (const [value, minutes] of [
  ['charge-aging', 0],
  ['charge-midnight', 22],
] as const) {
  test(value + ' expires at its server boundary and cannot renew with a late reply', async ({ page, baseURL }) => {
    await loginByApi(page, baseURL ?? '');
    if (minutes > 0) await page.clock.fastForward(minutes * 60000);
    await scenario(page, baseURL, value);
    await page.goto('/lataus');
    const answer = page.locator('#answer');
    await expect(answer).toContainText('Halpaa');
    await page.clock.fastForward(30000);
    await expect(answer).toBeVisible();
    await page.clock.fastForward(90000);
    const old = page.getByText('Vertailu on vanhentunut.', { exact: false });
    await expect(old).toBeVisible();
    await expect(answer).toHaveCount(0);
    if (!minutes) await scenario(page, baseURL, 'charge-old-limit');
    const response = page.waitForResponse('**/api/v1/next-charge');
    await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
    expect((await response).status()).toBe(200);
    if (!minutes) {
      await expect(answer).toContainText('1,18 €');
      await expect(page.getByRole('slider')).toHaveAttribute('aria-valuetext', '80 %');
    } else {
      await expect(old).toBeVisible();
      await expect(answer).toHaveCount(0);
    }
  });
}
test('a sleeping car keeps the valid price grade and a single refresh control until the quote expires', async ({
  page,
  baseURL,
}) => {
  await page.setViewportSize({ width: 1024, height: 600 });
  await loginByApi(page, baseURL ?? '');
  await scenario(page, baseURL, 'charge-stale');
  await page.goto('/lataus');
  await expect(page.locator('#answer')).toContainText('1,18 €');
  await expect(page.locator('.charge-top')).toHaveText('Lataus');
  await expect(page.locator('.charge-top button')).toHaveCount(0);
  await expect(page.locator('.battery-endpoint.now')).toHaveAccessibleDescription('Viimeisin lukema tänään klo 22:00');
  await expect(page.locator('.rail-time')).toBeVisible();
  await expect(page.locator('.price-light')).toBeVisible();
  await expect(page.locator('.price-grade')).toHaveText('Halpaa');
  await page.getByRole('slider').press('ArrowLeft');
  await expect(page.locator('.price-grade')).toHaveText('🤑Todella halpaa');
  await page.getByRole('slider').press('End');
  await expect(page.locator('#answer')).toContainText('15,26 c/kWh');
  await expect(page.locator('.price-grade')).toHaveText('Kallista');
  await expect(page.locator('.charging-view')).toHaveAttribute('data-band', 'high');
  await expect(page.locator('.price-light')).toHaveCSS('background-color', 'rgb(255, 133, 138)');
  await page.clock.fastForward(301000);
  await expect(page.getByText('Vertailu on vanhentunut.', { exact: false })).toBeVisible();
  await expect(page.locator('#answer')).toHaveCount(0);
});
test('a reached target, missing inputs and an unavailable source cannot create a bargain', async ({
  page,
  baseURL,
}) => {
  await loginByApi(page, baseURL ?? '');
  await scenario(page, baseURL, 'charge-limit');
  await page.goto('/lataus');
  await expect(page.locator('#answer')).toContainText('Tavoite saavutettu');
  await page.getByRole('button', { name: '100 %', exact: true }).click();
  await expect(page.locator('#answer')).toContainText('Julkaistut hinnat eivät riitä');
  await expect(page.locator('.price-light')).toHaveCount(0);
  await scenario(page, baseURL, 's3-no-data-yet');
  await page.reload();
  await expect(page.getByText('Akun varaustaso puuttuu')).toBeVisible();
  await expect(page.getByRole('slider')).toHaveCount(0);
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.reload();
  await expect(page.getByRole('alert')).toContainText('Tietojen haku epäonnistui');
  await expect(page.locator('#answer')).toHaveCount(0);
});
test('a hypothetical selection survives in-app navigation only', async ({ page, baseURL }) => {
  await loginByApi(page, baseURL ?? '');
  await page.goto('/lataus');
  await page.getByRole('button', { name: '70 %', exact: true }).click();
  await page.getByRole('link', { name: 'Ajot', exact: true }).click();
  await expect(page).toHaveURL(/\/ajot$/);
  await page.goBack();
  await expect(page.getByRole('slider')).toHaveAttribute('aria-valuetext', '70 %');
  await page.reload();
  await expect(page.getByRole('slider')).toHaveAttribute('aria-valuetext', '80 %');
});

test('own kilometres and normalized prices use the same measured consumption at every target', async ({
  page,
  baseURL,
}) => {
  await loginByApi(page, baseURL ?? '');
  await scenario(page, baseURL, 'ohjaamo');
  await page.clock.setFixedTime('2026-11-27T12:00:00Z');
  await page.setViewportSize({ width: 980, height: 505 });
  await page.goto('/lataus');
  const now = page.locator('.battery-endpoint.now');
  const goal = page.locator('.battery-endpoint.offer');
  await expect(now).toContainText('54 %');
  await expect(now).toContainText('214 km');
  await expect(now).toContainText('Teslan arvio 245 km');
  await expect(goal).toContainText('316 km');
  await expect(page.locator('.added-range')).toContainText('+102 km');
  await expect(page.locator('.price-big')).toContainText('1,69 €');
  await expect(page.locator('.price-sub')).toContainText('8,68 c/kWh');
  await expect(page.locator('.price-sub')).toContainText('1,65 €/100 km');
  expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(505);
  await page.getByRole('button', { name: '60 %', exact: true }).click();
  await expect(page.locator('.added-range')).toContainText('+23 km');
  await expect(page.locator('.price-sub')).toContainText('1,23 €/100 km');
  await expect(page.locator('.price-big')).toContainText('0,29 €');
  await accessible(page);
});
