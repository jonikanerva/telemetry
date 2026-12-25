import { accessible, dashboard, sizes } from './dashboard-support.js';
import { expect, recordForeignRequests, test } from './support.js';
test.use({ timezoneId: 'America/New_York' });

for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('home costs use local time at midnight, exclude battery gains, and price the matching metered kWh', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      const foreign = recordForeignRequests(page, baseURL ?? '');
      const paths: string[] = [];
      page.on('request', (req) => {
        paths.push(new URL(req.url()).pathname);
      });
      await page.goto('/energia');
      await expect(page.locator('.subnav a')).toHaveText(['Kustannukset', 'Ajokulutus', 'Energiankäyttö', 'Akku']);
      const periods = page.locator('.cost-range');
      await expect(periods).toHaveCount(4);
      await expect(periods.nth(1)).toHaveAttribute('aria-pressed', 'true');
      await expect(periods.nth(3)).toContainText('0,64');
      await expect(periods.first()).toContainText('19,8');
      await expect(periods.first().locator('.cost-normal')).toContainText('3,55');
      await periods.first().click();
      const bars = page.locator('.cost-bar');
      await expect(bars).toHaveCount(7);
      await expect(page.getByText(/^Mittauksia .* alkaen/)).toHaveCount(0);
      await expect(bars.nth(2).locator('i')).toHaveCSS('background-image', /rgb\(172, 215, 255\).*rgb\(88, 144, 209\)/);
      await expect(page.locator('.cost-readout')).toContainText('14,01');
      await page.getByRole('button', { name: /Ladattu kotona/ }).click();
      await expect(bars.nth(2)).toHaveAttribute('aria-label', /23\.11\..*2,72.*kWh|23\.11\..*2,73.*kWh/);
      await page.getByRole('button', { name: /Keskihinta/ }).click();
      await bars.nth(2).press('Enter');
      await expect(page.locator('.cost-readout')).toContainText('10,00');
      await bars.nth(2).press('ArrowRight');
      await expect(page.locator('.cost-readout')).toContainText('20,00');
      await page.keyboard.press('Escape');
      await expect(page.locator('.cost-readout')).toContainText('14,01');
      await page.locator('[aria-controls="cost-method"]').click();
      await expect(page.locator('#cost-method')).toContainText('lataushäviöineen');
      await expect(page.locator('#cost-method')).toContainText('22,8 kWh / 100 km');
      await expect(page.locator('#cost-method')).toContainText('25,3 kWh / 100 km');
      await accessible(page);
      await periods.nth(2).click();
      await expect(page).toHaveURL(/jakso=90d$/);
      expect(await bars.count()).toBeLessThanOrEqual(14);
      await periods.last().click();
      await expect(page).toHaveURL(/jakso=1y$/);
      expect(await bars.count()).toBeLessThanOrEqual(13);
      expect(paths).not.toContain('/api/v1/charges');
      expect(paths).not.toContain('/api/v1/calendar');
      expect(foreign).toEqual([]);
    });
    test('all four energy routes survive a reload and period choices replace only the current tab', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      await page.goto('/energia');
      for (const [name, path] of [
        ['Ajokulutus', '/energia/ajokulutus'],
        ['Energiankäyttö', '/energia/energiankaytto'],
        ['Akku', '/energia/akku'],
      ] as const) {
        await page.locator('.subnav').getByRole('link', { name, exact: true }).click();
        expect(new URL(page.url()).pathname).toBe(path);
        await page.reload();
        await expect(page.locator('.subnav [aria-current=page]')).toHaveText(name);
        await expect(page.locator('.navigation [aria-current=page]')).toHaveText('Energia');
      }
      await page.getByRole('button', { name: '90 pv' }).click();
      await expect(page).toHaveURL(/jakso=90d$/);
      await page.goBack();
      await expect(page).toHaveURL(/\/energia\/energiankaytto$/);
      await expect(page.getByRole('button', { name: 'Viime latauksesta' })).toHaveAttribute('aria-pressed', 'true');
    });
  });
}
test('keyboard order follows the rail, energy tabs, period controls, and graph', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/energia/akku?jakso=30d');
  const nav = page.locator('.navigation a');
  await page.getByRole('link', { name: 'Siirry sisältöön' }).focus();
  for (const target of [
    nav.nth(0),
    nav.nth(1),
    nav.nth(2),
    nav.nth(3),
    nav.nth(4),
    page.locator('.rail-time'),
    page.getByRole('link', { name: 'Turvallisuus' }),
    ...(await page.locator('.subnav a').all()),
    ...(await page.locator('.range-pick button').all()),
    page.getByRole('slider'),
  ]) {
    await page.keyboard.press('Tab');
    await expect(target).toBeFocused();
    await expect(target).toHaveCSS('outline-style', 'solid');
    await expect(target).toHaveCSS('transition-duration', '0s');
  }
});

test('an older page failure never displays the last month as an annual total', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/activity?**', async (r) => {
    const end = new URL(r.request().url()).searchParams.get('end');
    if (end === '2026-11-27') await r.continue();
    else await r.fulfill({ status: 200, json: { malformed: true } });
  });
  await page.goto('/energia');
  await expect(page.getByRole('alert')).toBeVisible();
  const columns = page.locator('.cost-range');
  await expect(columns.first()).toContainText('0,64');
  await expect(columns.last()).toBeDisabled();
  await expect(columns.last().locator('.cost-euros')).not.toContainText('0,64');
  await page.unroute('**/api/v1/activity?**');
  await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await expect(columns.last()).toBeEnabled();
  await expect(columns.last()).toContainText('0,64');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a partial usage day labels its subtotal and omits unsupported cost and loss-adjusted estimates', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'calendar');
  await page.goto('/energia');
  await expect(page.locator('.cost-use').first()).toContainText('Osasumma');
  await expect(page.locator('.cost-normal').first()).toContainText('–');
  await page.locator('[aria-controls="cost-method"]').click();
  await expect(page.locator('#cost-method')).toContainText('Arvioon tarvitaan riittävät mittaukset.');
  // Only the complete drives have matching distance and energy (3 kWh over 40.23 km).
  await expect(page.locator('#cost-method')).toContainText('Arviossa vain kokonaan mitatut ajot.');
  await expect(page.locator('#cost-method')).toContainText('40 km · 7,5 kWh / 100 km');
  await expect(page.locator('#cost-method')).not.toContainText('kWh / 100 km lataushäviöineen');
  await page.goto('/energia/energiankaytto?jakso=7d');
  await expect(page.getByText('Mitattu osuus')).toBeVisible();
  await expect(page.locator('.use-split')).toBeVisible();
  await expect(page.locator('.use-split')).toHaveAccessibleName('Mitatun kulutuksen osuudet');
  for (const span of ['30 pv', '90 pv', '365 pv']) {
    await page.getByRole('button', { name: span, exact: true }).click();
    await expect(page.locator('.use-split .use-part').first()).toBeVisible();
    await expect(page.getByText('Mitattu osuus')).toBeVisible();
  }
  await expect(page.locator('.use-group.use-parked')).not.toContainText('≈');
  await accessible(page);
});

test('partial loss evidence labels only the estimate and keeps the complete home cost', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/activity?**', async (route) => {
    const response = await route.fetch();
    const body = (await response.json()) as {
      days: { home: { matched_grid_kwh: number; matched_gain_kwh: number } | null }[];
    };
    for (const { home } of body.days) {
      if (!home) continue;
      home.matched_grid_kwh /= 4;
      home.matched_gain_kwh /= 4;
    }
    await route.fulfill({ response, json: body });
  });
  await page.setViewportSize({ width: 320, height: 820 });
  await page.goto('/energia');
  const week = page.locator('.cost-range').first();
  await expect(week.locator('.cost-normal sup')).toHaveText('*');
  await expect(week.locator('.cost-euros')).toContainText('0,64');
  await expect(week.locator('.cost-euros')).not.toContainText('Osasumma');
  await expect(page.locator('.cost-loss-note')).toContainText('osasta ladattua energiaa');
  await accessible(page);
});
