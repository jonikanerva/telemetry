import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, test } from './support.js';

for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height } });
    test('the lifetime pair and each kind of drive evidence remain separate and a drive shows its takeover', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'tad');
      await page.goto('/ajot');
      await page.getByRole('link', { name: 'TAD', exact: true }).click();
      await expect(page).toHaveURL(/\/ajot\/tad$/);
      await expect(page.locator('.navigation [aria-current=page]')).toHaveText('Ajot');
      const summary = page.locator('.tad-summary');
      await expect(summary).toContainText('25 %');
      await expect(summary).toContainText('8 km avustettuna');
      await expect(summary).toContainText('32,2 km yhteensä');
      const entries = page.locator('.tad-mode');
      await expect(entries).toHaveCount(4);
      await expect(entries.nth(0)).toContainText('1,9 km');
      await expect(entries.nth(0)).toContainText('60 %');
      await expect(entries.nth(0)).toContainText('osasta ajoa');
      await expect(entries.nth(1)).toContainText('8,4 km');
      await expect(entries.nth(1)).toContainText('87 %');
      await expect(entries.nth(1)).not.toContainText('osasta ajoa');
      for (const i of [2, 3]) await expect(entries.nth(i)).not.toContainText('%');
      await accessible(page);
      await entries.nth(1).click();
      await expect(page.locator('.drive-tad')).toContainText('87 %');
      const manual = page.getByRole('list', { name: 'Itse ajettu' }).getByRole('button');
      await expect(manual).toHaveText([
        /^TAD keskeytyi 10[.:]04710 mjarru ja kaasu$/,
        /^Loppu itse 10[.:]11580 mkaasu$/,
      ]);
      await expect(page.locator('.route-takeover')).toHaveCount(1);
      await expect(page.locator('.plot-band')).toHaveCount(2);
      await expect(page.locator('.plot-guide')).toHaveCount(1);
      await manual.first().click();
      await expect(page.getByRole('slider', { name: 'Nopeus' })).toHaveAttribute('aria-valuetext', /^10[.:]0[45]/);
      await accessible(page);
      await page.locator('.detail-back').click();
      await expect(entries.nth(1)).toBeFocused();
    });
  });
}
test('distinguishes a missing pair while asleep from a failed read', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 's3-asleep');
  await page.goto('/ajot/tad');
  await expect(page.getByText('Nollauksesta alkavia TAD-lukemia ei ole vielä saatavilla.')).toBeVisible();
  await expect(page.locator('.tad-summary')).toHaveCount(0);
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.reload();
  await expect(page.getByRole('alert').first()).toBeVisible({ timeout: 8000 });
  await expect(page.locator('.tad-summary')).toHaveCount(0);
});
