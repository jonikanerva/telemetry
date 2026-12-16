import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height } });
    test('since the last charge and rolling periods reconcile, with drill-down returning to the same group', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      await page.goto('/energia/energiankaytto');
      const total = page.locator('.use-total');
      await expect(total).toContainText('13,1');
      await expect(page.locator('.use-soc')).toContainText('71 → 54 %');
      await expect(page.locator('.use-group.use-drive')).toContainText('10,5');
      await expect(page.locator('.use-group.use-parked')).toContainText('1,8');
      await expect(page.locator('.use-other')).toContainText('0,75 kWh');
      await page.locator('.use-other').click();
      await expect(page.locator('#use-reveal')).toContainText('Kaikkia mittausvälejä');
      await page.locator('.use-group.use-drive').click();
      await expect(page.locator('.use-event')).toHaveCount(2);
      await page.locator('.use-event').first().click();
      await expect(page.locator('.drive-summary')).toBeVisible();
      await page.locator('.detail-back').click();
      await expect(page.locator('.use-group.use-drive')).toHaveAttribute('aria-expanded', 'true');
      await expect(page.locator('.use-event').first()).toBeFocused();
      await page.locator('.use-group.use-parked').click();
      await page.locator('.use-event').first().click();
      await expect(page).toHaveURL(/\/parkissa\/jakso$/);
      await page.goBack();
      await expect(page.locator('.use-group.use-parked')).toHaveAttribute('aria-expanded', 'true');
      await page.getByRole('button', { name: '7 pv', exact: true }).click();
      // An older 36-day observation pair falls outside this selection.
      await expect(total).toContainText('19,8');
      await expect(page.locator('.use-group.use-drive')).toContainText('16,5');
      await expect(page.locator('.use-group.use-parked')).toContainText('3,3');
      await expect(page.locator('#use-reveal')).toBeHidden();
      await page.locator('.use-group.use-parked').click();
      const ranking = page.locator('.use-event');
      await expect(ranking).toHaveCount(3);
      await expect(ranking.last()).toContainText('0,75 kWh');
      await ranking.last().click();
      await expect(page.locator('.stay-events')).toContainText('Pysäköinti nyt');
      await page.goBack();
      await expect(ranking.last()).toBeFocused();
      await page.locator('.use-group.use-parked').click();
      await accessible(page);
      const expected = await total.locator('small').evaluate((el) => el.parentElement?.firstChild?.textContent);
      await page.getByRole('link', { name: 'Kustannukset' }).click();
      await expect(page.locator('.cost-use').first()).toContainText(expected ?? 'missing');
    });
  });
}
test('no charge, unknown end, insufficient samples, and a failed read stay distinct', async ({ page, baseURL }) => {
  await dashboard(page, baseURL);
  await page.goto('/energia/energiankaytto');
  await expect(page.getByText(/Nettomuutokseen tarvitaan/)).toBeVisible();
  for (const [value, note] of [
    ['charge-missing-end', /Latauksen loppua ei tiedetä/],
    ['s3-asleep', /ei löytynyt latauksen alkua/],
    ['charging', /Lataus on kesken/],
  ] as const) {
    await scenario(page, baseURL, value);
    await page.reload();
    await expect(page.getByText(note)).toBeVisible();
    await expect(page.locator('.use-total')).toHaveCount(0);
  }
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.reload();
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.locator('.use-total')).toHaveCount(0);
});
