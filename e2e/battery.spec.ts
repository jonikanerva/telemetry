import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, recordForeignRequests, test } from './support.js';
test.use({ timezoneId: 'America/New_York', locale: 'en-US' });

for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height } });
    test('battery history shows measured range, marks charging, and switches to daily and weekly bounds', async ({
      page,
      baseURL,
    }, info) => {
      await dashboard(page, baseURL, 'ohjaamo');
      const foreign = recordForeignRequests(page, baseURL ?? '');
      await page.goto('/energia/akku');
      const slider = page.getByRole('slider', { name: 'Varaushistoria' });
      await expect(slider).toBeVisible();
      await expect(page.locator('.history-sums')).toContainText('Teslan nimellisarvio');
      await expect(page.locator('.history-sums')).toContainText('Viime ajojen kulutuksella');
      await expect(page.locator('.history-sums')).toContainText('214 km');
      await expect(page.locator('.battery-more')).toContainText('10 %');
      const basis = page.locator('.range-basis');
      await basis.locator('summary').click();
      const row = (label: string) => basis.locator('dl > div').filter({ hasText: label }).locator('dd');
      await expect(row('Mukana olevat ajot')).toHaveText('3 (pois jätetty 0)');
      await expect(row('Pisin ajo')).toHaveText('30 km');
      await expect(row('Ajokulutus')).toHaveText('190 Wh/km');
      await expect(row('Akkulukema')).toHaveText('27.11.2026 klo 13:55');
      // The sticky navigation of the phone layout can cover a scrolled target.
      await page.evaluate(() => {
        window.scrollTo(0, 0);
      });
      await page.screenshot({ path: info.outputPath('akku.png'), fullPage: true });
      await expect(slider.locator('path[stroke="var(--amber)"]')).toHaveCount(1);
      await slider.press('Home');
      await expect(slider).toHaveAttribute('aria-valuenow', '0');
      await slider.press('ArrowRight');
      await expect(slider).toHaveAttribute('aria-valuenow', '1');
      await slider.press('End');
      await expect(slider).toHaveAttribute('aria-valuetext', /54 %/);
      await page.getByRole('button', { name: '90 pv' }).click();
      await expect(page.getByText('Päivittäinen vaihteluväli')).toBeVisible();
      await page.getByRole('button', { name: '365 pv' }).click();
      await expect(page.getByText('Viikoittainen vaihteluväli')).toBeVisible();
      await expect(page).toHaveURL(/jakso=1y$/);
      await accessible(page);
      await page.getByRole('button', { name: 'Tänään' }).click();
      await expect(page.locator('.span-label')).toHaveText('27.11.2026');
      await expect(page.getByRole('button', { name: 'Tänään' })).toHaveAttribute('aria-pressed', 'true');
      expect(foreign).toEqual([]);
    });
  });
}
test('a sparse battery report keeps loss markers, independent temperature evidence and nominal capacity', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'battery-history');
  await page.goto('/energia/akku?jakso=7d');
  await expect(page.getByText('Varaushistoriassa on mittauskatkoja.')).toBeVisible();
  await expect(page.locator('.battery-more')).toContainText('7–12 °C');
  await expect(page.getByText('Viime latauksen häviö')).toHaveCount(0);
  await expect(page.locator('.capacity')).toContainText('76 kWh');
  await page.locator('.capacity summary').click();
  await expect(page.locator('.capacity-stats')).toBeVisible();
  const graph = page.getByRole('slider');
  await expect(graph).toBeVisible();
  const d = await graph.locator('path.series-line').getAttribute('d');
  expect(d?.match(/M/g)?.length).toBeGreaterThan(1);
  const fill = await graph.locator('.charge-area path').first().getAttribute('d');
  expect(fill?.match(/M/g)?.length).toBe(d?.match(/L/g)?.length);
  await expect(page.locator('.battery-more')).not.toContainText('0 %');
  await accessible(page);
});
test('failed reads are announced and distinguishable from a successful empty battery report', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'fault-database-unavailable');
  await page.goto('/energia/akku');
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.getByRole('slider')).toHaveCount(0);
  await scenario(page, baseURL, 'battery-history');
  await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(page.getByRole('slider')).toBeVisible();
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.locator('.rail-time').click();
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.locator('.rail-time')).toHaveAttribute('data-stale', 'true');
  await expect(page.getByText('Tältä ajalta ei ole vielä tietoja.')).toHaveCount(0);
});
