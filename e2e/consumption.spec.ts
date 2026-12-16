import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, test } from './support.js';
for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('distance-weighted efficiency, an evidence-based 80 to 20 estimate and the four breakdowns', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      await page.goto('/energia/ajokulutus');
      await expect(page.locator('.ef-measure').first()).toContainText('199 Wh/km');
      await expect(page.locator('.ef-count')).toContainText('6 ajoa · 158 km');
      const range = page.getByRole('button', { name: /80 → 20 %/ });
      await expect(range).toContainText('226 km');
      await expect(page.getByRole('button', { name: 'Lämpötila', exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
      );
      await expect(page.locator('.ef-bin').first()).toContainText('273 Wh/km');
      await range.click();
      await expect(page.locator('.ef-value').first()).toHaveText('165');
      const first = page.locator('.ef-bin').first();
      await first.press('Home');
      await first.press('ArrowRight');
      await expect(page.locator('.ef-tip')).toContainText('194 Wh/km');
      await expect(page.locator('.ef-tip')).toContainText('2 ajoa');
      await page.keyboard.press('Escape');
      await expect(page.locator('.ef-tip')).toHaveCount(0);
      await page.getByRole('button', { name: 'Miten ajomatka on arvioitu?' }).click();
      await expect(page.locator('.ef-help')).toContainText('45 kWh');
      await accessible(page);
      for (const name of ['Aika', 'Keskinopeus', 'Matkan pituus', 'Lämpötila']) {
        const choice = page.getByRole('button', { name, exact: true });
        await choice.click();
        await expect(choice).toHaveAttribute('aria-pressed', 'true');
        await expect(page.locator('.ef-bin').first()).toBeVisible();
        if (name === 'Aika') {
          await page.locator('.ef-bin').first().press('End');
          await expect(page.locator('.ef-tip')).toContainText('Keskilämpötila −3,3 °C');
          await page.keyboard.press('Escape');
        }
      }
      await page.getByRole('button', { name: '30 pv' }).click();
      await expect(page).toHaveURL(/jakso=30d$/);
      await expect(page.locator('.ef-count')).toContainText('3 ajoa · 87 km');
    });
  });
}
test('missing capacity hides the distance estimate, dropped observations do not inflate coverage', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'consumption-data');
  await page.goto('/energia/ajokulutus?jakso=30d');
  await expect(page.locator('.ef-count')).toContainText('2 ajoa · 80 km');
  await expect(page.locator('.ef-measure')).toContainText('185 Wh/km');
  await expect(page.getByText('Näytetään osa mittauksista.')).toBeVisible();
  await expect(page.getByText('80 → 20 %')).toHaveCount(0);
});
test('a failed source does not become an empty series', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'fault-database-unavailable');
  await page.goto('/energia/ajokulutus');
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.locator('.ef-figure')).toHaveCount(0);
  await scenario(page, baseURL, 'consumption-no-drives');
  await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(page.getByText('Tähän vertailuun ei ole riittävästi mittauksia.')).toBeVisible();
  await expect(page.locator('.ef-bin')).toHaveCount(0);
});

test('time groups use known trip temperatures only and never substitute zero for missing observations', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/consumption?**', async (r) => {
    const response = await r.fetch();
    const body = (await response.json()) as { drives: { mean_outside_temp: number | null }[] };
    for (const drive of body.drives) drive.mean_outside_temp = null;
    await r.fulfill({ response, json: body });
  });
  await page.goto('/energia/ajokulutus');
  await page.getByRole('button', { name: 'Aika', exact: true }).click();
  await page.locator('.ef-bin').first().press('End');
  await expect(page.locator('.ef-tip')).toContainText('Ei lämpötilatietoa');
  await expect(page.locator('.ef-tip')).not.toContainText('0 °C');
});
