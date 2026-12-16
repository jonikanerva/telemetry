import { accessible, dashboard, sizes } from './dashboard-support.js';
import { expect, test } from './support.js';
for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('drive details share the same five views and can step between neighbours', async ({ page, baseURL }) => {
      await dashboard(page, baseURL, 'inspection');
      await page.goto('/ajot?lyhyet=true');
      const rows = page.locator('.journey-row');
      await expect(rows).toHaveCount(2);
      const read = page.waitForResponse('**/api/v1/drive');
      await rows.last().click();
      const response = await read;
      expect(response.status()).toBe(200);
      expect(response.headers()['cache-control']).toBe('no-store');
      expect(response.request().method()).toBe('POST');
      await expect(page).toHaveURL(/\/ajot\/ajo$/);
      await expect(page).toHaveTitle('Ajot · Tesla');
      const summary = page.getByRole('region', { name: 'Ajon yhteenveto' });
      await expect(summary).toContainText('621 Wh/km');
      await expect(summary).toContainText('65 → 63 %');
      await expect(summary).toContainText('1,6 km');
      await expect(summary).toContainText('2 min');
      await expect(page.locator('.early-notice')).toContainText('ennen lähtöä');
      await expect(page.locator('.chart-caption')).toContainText('48 km/h');
      const slider = page.getByRole('slider');
      const speed = await slider.locator('.series-line').getAttribute('d');
      expect(speed?.match(/M/g)).toHaveLength(1);
      expect(speed?.match(/L/g)).toHaveLength(8);
      await slider.press('Home');
      await expect(slider).toHaveAttribute('aria-valuetext', /11:00.*0 km\/h/);
      await slider.press('ArrowRight');
      await expect(slider).toHaveAttribute('aria-valuenow', '1');
      await slider.press('End');
      await expect(slider).toHaveAttribute('aria-valuetext', /^11:02/);
      await page.getByRole('button', { name: 'Varaustaso', exact: true }).click();
      await expect(slider).toHaveAttribute('aria-label', 'Varaustaso');
      await page.getByRole('button', { name: 'Energia', exact: true }).click();
      await expect(page.locator('.chart-caption')).toContainText('1 kWh');
      await expect(slider.locator('svg rect').first()).toBeVisible();
      await page.getByRole('button', { name: 'Lämpötilat' }).click();
      await expect(page.locator('.chart-caption')).toContainText('Sisällä');
      await expect(page.locator('.chart-caption')).toContainText('Akku, ylin');
      const temperatures = slider.locator('.series-line');
      await expect(temperatures).toHaveCount(4);
      for (const line of await temperatures.all()) {
        await expect(line).toHaveAttribute('d', /^M0 [^M]+H1000$/);
      }
      await expect(temperatures.nth(1)).toHaveAttribute('d', /L/);
      // Extending a line never invents a measurement at the end of the drive.
      await slider.press('End');
      await expect(slider).toHaveAttribute('aria-valuetext', /^11:01/);
      await page.getByRole('button', { name: 'Ennen lähtöä' }).click();
      const before = page.locator('.before-body');
      await expect(before).toContainText('10:30 – 11:00');
      await expect(before).toContainText('8 → 19 °C');
      await expect(before).toContainText('1 kWh');
      await expect(before).not.toContainText('Muutos koskee');
      await expect(before.locator('.before-events')).not.toContainText(/\d+:\d+/);
      await expect(before.locator('.before-events i')).toHaveCount(0);
      for (const name of ['Ilmastointi', 'Sulatus', 'Akun lämmitys', 'Lataus']) {
        await expect(before.getByText(name, { exact: true }).locator('svg')).toBeVisible();
      }
      await accessible(page);
      await page.getByRole('button', { name: 'Uudempi ajo' }).click();
      await expect(page.locator('.route-sparse')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Uudempi ajo' })).toBeDisabled();
      await page.getByRole('button', { name: 'Vanhempi ajo' }).click();
      await expect(summary).toContainText('621 Wh/km');
      await page.goBack();
      await expect(page).toHaveURL(/\/ajot\?lyhyet=true$/);
      await expect(rows.last()).toBeFocused();
    });
  });
}
test('a failed drive lookup leaves the back link and a retry', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'inspection');
  await page.route('**/api/v1/drive', (route) => route.fulfill({ status: 200, json: { malformed: true } }));
  await page.goto('/ajot?lyhyet=true');
  await page.locator('.journey-row').last().click();
  await expect(page.getByRole('alert')).toContainText('Tietojen haku epäonnistui.');
  await expect(page.locator('.detail-back')).toBeVisible();
  await page.unroute('**/api/v1/drive');
  await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(page.locator('.drive-summary')).toContainText('621 Wh/km');
  await page.reload();
  await expect(page).toHaveURL(/\/ajot$/);
  await expect(page.locator('.drive-summary')).toHaveCount(0);
});
