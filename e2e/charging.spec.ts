import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, test } from './support.js';
for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('one stay keeps charging gain, sustained AC power change and measured idle use separate', async ({
      page,
      baseURL,
    }, info) => {
      await dashboard(page, baseURL, 'ohjaamo');
      await page.goto('/parkissa');
      const rows = page.locator('.park-row');
      await expect(rows.first()).toContainText('Nyt');
      await expect(rows.first().locator('.stop-used')).toContainText('1 %');
      const home = rows.filter({ hasText: '10,9 → 7,3 kW' });
      await expect(home).toHaveCount(1);
      await expect(home).toContainText('Maanantai 23.11. 18:30 – Tiistai 24.11. 8:00');
      await expect(home.locator('.stop-used')).toContainText('2 %');
      await expect(home).toContainText('0,64 €');
      await expect(home.locator('.stop-up').first()).toBeVisible();
      await expect(page.getByText('Ilman latausta')).toHaveCount(0);
      await accessible(page);
      await home.click();
      await expect(page).toHaveURL(/\/parkissa\/jakso$/);
      await expect(page).toHaveTitle('Parkissa · Tesla');
      await expect(page.locator('.stop-number')).toContainText('2 %');
      await expect(page.locator('.stop-counter').first()).toContainText('1,5 kWh');
      await expect(page.locator('.stop-counter').last()).toContainText('≈ 8 km');
      const cursor = page.getByRole('slider', { name: 'Varaus pysäköinnin aikana' });
      await cursor.press('Home');
      await expect(cursor).toHaveAttribute('aria-valuetext', /67 %/);
      await cursor.press('End');
      await expect(cursor).toHaveAttribute('aria-valuetext', /70 %/);
      const detail = page.locator('.charge-breakdown');
      await detail.locator('summary').click();
      await expect(detail).toContainText('Kotilataus');
      await expect(detail).toContainText('9,1 kW');
      await expect(detail).toContainText('4,1 kWh');
      await expect(detail).toContainText('4,55 kWh');
      await expect(detail).toContainText('14,01 c/kWh');
      await expect(detail).toContainText('90 %');
      await expect(detail.locator('.plot-label')).toHaveText(['10,9 kW', '7,3 kW']);
      await detail.getByRole('slider').press('Home');
      await expect(detail.getByRole('slider')).toHaveAttribute('aria-valuetext', /10,9 kW/);
      const probe = detail.getByRole('slider');
      await probe.scrollIntoViewIfNeeded();
      const bounds = await probe.boundingBox();
      if (!bounds) throw new Error('Missing power chart');
      // At 23:59 the closest start is midnight, but the power does not fall until 00:00.
      await page.mouse.move(bounds.x + (bounds.width * 14) / 30, bounds.y + bounds.height / 2);
      await expect(probe.locator('.plot-probe')).toContainText('10,9 kW');
      await page.mouse.move(bounds.x + (bounds.width * 16) / 30, bounds.y + bounds.height / 2);
      await expect(probe.locator('.plot-probe')).toContainText('7,3 kW');
      const heating = page.locator('.heating-breakdown');
      await heating.locator('summary').click();
      for (const name of ['Sulatus', 'Ilmastointi', 'Akun lämmitys']) {
        const activity = heating.locator('.stop-activities > span').filter({ hasText: name });
        await expect(activity.locator('svg')).toBeVisible();
      }
      await expect(heating).not.toContainText('Muutos koskee koko akkua');
      await expect(heating.locator('.stop-activities')).not.toContainText(/\d+:\d+/);
      await page.screenshot({ fullPage: true, path: info.outputPath('parking.png') });
      await accessible(page);
      await page.getByRole('button', { name: 'Uudempi pysäköinti' }).click();
      await expect(page.locator('.drive-heading h1')).toHaveText('Työpaikka');
      await page.goBack();
      await expect(home).toBeFocused();
      await page.getByRole('button', { name: 'Näytä vanhempia pysäköintejä' }).click();
      await expect(page).toHaveURL(/sivu=2/);
      await expect(rows.filter({ hasText: '10,9 → 7,3 kW' })).toHaveCount(1);
    });
  });
}
test('earlier loss does not hide a live charge, and an overnight stay keeps every AC and DC charge', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'charging');
  await page.goto('/parkissa');
  const row = page.locator('.park-row').first();
  await expect(row).toContainText('Nyt');
  await expect(row).toContainText('5 latausta');
  await row.click();
  const charges = page.locator('.charge-breakdown');
  await expect(charges).toHaveCount(5);
  await expect(charges.last()).toContainText('Kesken');
  await expect(charges.last().locator('summary > strong')).toHaveCount(0);
  await expect(charges.last().getByText('Hyötysuhde')).toHaveCount(0);
  await expect(charges.filter({ hasText: 'DC-lataus' }).first()).not.toContainText('€');
  const home = charges.filter({ hasText: 'Kotilataus' }).first();
  await home.locator('summary').click();
  await expect(home).toContainText('0,11 €');
  await expect(home).toContainText('0,72 kWh');
  await expect(home).toContainText('0,6 kWh');
  await expect(home).toContainText('15,00 c/kWh');
  await expect(home).toContainText('83,3 %');
  await expect(charges.first()).toContainText('Verkosta ladatun energian mittaus on vajaa');
  await expect(page.locator('.dc-panel')).toHaveCount(0);
  await page.reload();
  await expect(page).toHaveURL(/\/parkissa$/);
});
test('a home flag before the selected day prices the same multi-day stay as the week', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'charging');
  const response = await page.request.get('/api/v1/charges?end=2026-11-24&days=1');
  expect(response.ok()).toBe(true);
  expect(await response.json()).toMatchObject({
    sessions: [{ place: 'home', cost: { state: 'estimate', euros: expect.closeTo(0.108, 5) } }],
  });
  await page.goto('/energia');
  await expect(page.locator('.cost-range').first().locator('.cost-euros')).toContainText('0,11');
});
test('partial and missing prices never masquerade as zero or as a complete cost', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'charging');
  await page.goto('/energia');
  const recent = page.locator('.cost-range').first();
  await expect(recent.locator('.cost-euros')).toContainText('0,11');
  await expect(page.locator('.cost-readout')).toContainText('15,00');
  for (const [name, label] of [
    ['charge-partial', 'Osasumma'],
    ['charge-outage', 'Hinta puuttuu'],
  ] as const) {
    await scenario(page, baseURL, name);
    await page.reload();
    await expect(recent).toContainText(label);
    if (name === 'charge-partial') {
      await expect(recent).toContainText('0,04');
      await expect(page.locator('.cost-readout')).toContainText('10,00');
      await expect(page.locator('.cost-gaps')).toHaveText('Hinnoiteltu 0,36 kWh / 0,72 kWh.');
      const bar = page.locator('.cost-bar.charged').first();
      await expect(bar.locator('i')).toHaveCSS('background-image', /rgb\(172, 215, 255\).*rgb\(88, 144, 209\)/);
      await bar.click();
      await expect(page.locator('.cost-readout')).toContainText('10,00');
      await expect(page.locator('.cost-readout')).not.toContainText('Osasumma');
      await expect(page.locator('.cost-gaps')).toHaveCount(0);
      // Only the price before midnight is available. The week spans both days.
      await page.locator('.cost-range').nth(2).click();
      await expect(page.locator('.cost-bar.charged')).toHaveCount(1);
      await expect(bar).not.toHaveClass(/unknown/);
      await bar.click();
      await expect(page.locator('.cost-readout')).toContainText('Osasumma');
    }
    if (name === 'charge-outage') await expect(page.locator('.cost-gaps')).toHaveText('Latauksen hinta puuttuu.');
    await expect(recent.locator('.cost-euros')).not.toContainText('0,00');
    await expect(page.locator('.cost-readout')).not.toContainText('15,00');
  }
  await page.goto('/parkissa');
  await page.locator('.park-row').first().click();
  const home = page.locator('.charge-breakdown').filter({ hasText: 'Kotilataus' }).first();
  await home.locator('summary').click();
  await expect(home).toContainText('Kotilatauksen hintaa ei saatu');
  await expect(home.getByText('Keskihinta')).toHaveCount(0);
  await expect(home.locator('summary > strong')).toHaveCount(0);
  await expect(home).toContainText('0,72 kWh');
});

for (const size of sizes) {
  test.describe('home costs, ' + size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('a minute counter gives complete totals and bars for every period', async ({ page, baseURL }, info) => {
      await dashboard(page, baseURL, 'home-costs');
      await page.goto('/energia');
      const ranges = page.locator('.cost-range');
      const readout = page.locator('.cost-readout');
      for (const [i, euros, kwh, cents, bars] of [
        [0, '0,27', '1,8', '15,20', 2],
        [1, '0,45', '3,6', '12,60', 3],
        [2, '0,63', '5,4', '11,73', 3],
        [3, '0,99', '7,2', '13,80', 3],
      ] as const) {
        const range = ranges.nth(i);
        await expect(range.locator('.cost-euros')).toContainText(euros);
        await range.click();
        await expect(readout).toContainText(kwh + 'kWh');
        await expect(readout).toContainText(cents + 'c/kWh');
        await expect(page.locator('.cost-bar.charged')).toHaveCount(bars);
      }
      await expect(page.locator('.cost-euros em, .cost-figure em, .cost-gaps')).toHaveCount(0);
      await ranges.first().click();
      // The charge crosses midnight, and each day has its own tariff.
      const bar = page.locator('.cost-bar.charged');
      await bar.first().click();
      await expect(readout).toContainText('0,09€');
      await expect(readout).toContainText('10,00c/kWh');
      await bar.last().click();
      await expect(readout).toContainText('0,19€');
      await expect(readout).toContainText('20,00c/kWh');
      await page.screenshot({ fullPage: true, path: info.outputPath('costs.png') });
      await accessible(page);
    });
    test('a missing baseline before the week affects only the longer totals', async ({ page, baseURL }) => {
      await dashboard(page, baseURL, 'home-cost-overnight', '2026-11-30T12:00:00Z');
      await page.goto('/energia?jakso=7d');
      const totals = page.locator('.cost-range .cost-euros');
      await expect(totals.first()).toContainText('0,07');
      await expect(totals.first().locator('em')).toHaveCount(0);
      await expect(page.locator('.cost-gaps')).toHaveCount(0);
      await expect(page.locator('.cost-bar.charged')).toHaveCount(1);
      await expect(totals.nth(1).locator('em')).toHaveText('Osasumma');
      await page.locator('.cost-range').nth(1).click();
      await expect(page.locator('.cost-gaps')).toHaveText('Verkosta ladatun energian mittaus on vajaa.');
    });
    test('a measurement gap is named without a price warning', async ({ page, baseURL }, info) => {
      await dashboard(page, baseURL, 'home-cost-gap');
      await page.goto('/energia');
      const recent = page.locator('.cost-range').first();
      await expect(recent.locator('.cost-euros')).toContainText('0,09');
      await expect(recent.locator('.cost-euros em')).toHaveText('Osasumma');
      await recent.click();
      await expect(page.locator('.cost-gaps')).toHaveText('Verkosta ladatun energian mittaus on vajaa.');
      await expect(page.locator('.cost-graph')).not.toContainText('Hinnoiteltu');
      await page.screenshot({ fullPage: true, path: info.outputPath('cost-gap.png') });
      await accessible(page);
      await page.goto('/parkissa');
      await page.locator('.park-row').first().click();
      const charge = page.locator('.charge-breakdown');
      await charge.locator('summary').click();
      await expect(charge).toContainText('Verkosta ladatun energian mittaus on vajaa.');
      await expect(charge).not.toContainText('Hinnoiteltu');
    });
  });
}

test('opening either calendar month resolves one complete stay, on either side of an overnight charge', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'month-edges', '2026-12-01T04:00:00Z');
  for (const [month, entry] of [
    ['2026-09', '30.9.'],
    ['2026-10', '30.9.'],
    ['2026-10', '31.10.'],
    ['2026-11', '31.10.'],
  ] as const) {
    await page.goto('/parkissa?kuukausi=' + month);
    const stay = page.locator('.park-row').filter({ hasText: entry + ' 20:00' });
    await expect(stay).toHaveCount(1);
    await expect(stay.locator('.stop-used')).toContainText('3 %');
    await expect(stay.locator('.stop-charged')).toContainText('Lataus');
    await stay.click();
    await expect(page.locator('.charge-breakdown')).toHaveCount(1);
    await expect(page.locator('.stop-number')).toContainText('3 %');
    await expect(page.locator('.stop-counter').first()).toContainText('2,25 kWh');
    await expect(page.locator('.drive-heading')).toContainText(
      entry === '30.9.' ? '20:00 – Torstai 1.10.' : '20:00 – Sunnuntai 1.11.',
    );
    await page.goBack();
    await expect(stay).toBeFocused();
  }
});

test('a late charge without a departure stays live in both months and uses the latest readings', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'month-edges', '2026-12-01T04:00:00Z');
  for (const month of ['2026-11', '2026-12']) {
    await page.goto('/parkissa?kuukausi=' + month);
    const stay = page.locator('.park-row').filter({ hasText: '20:00 alkaen' });
    await expect(stay).toHaveCount(1);
    await expect(stay.locator('.stop-live')).toHaveText('Nyt');
    await expect(stay.locator('.stop-used')).toContainText('3 %');
    await expect(stay.locator('.stop-charged')).toContainText('Lataus');
    await stay.click();
    await expect(page.locator('.drive-heading')).toContainText('30.11.2026');
    await expect(page.locator('.stay-events h2')).toHaveText('Pysäköinti nyt');
    await expect(page.locator('.charge-breakdown')).toHaveCount(1);
    await expect(page.locator('.stop-number')).toContainText('3 %');
    await expect(page.locator('.stop-counter').first()).toContainText('2,25 kWh');
    await expect(page.locator('.context-stop')).toContainText('Viimeisin varaus 78 %');
    await page.goBack();
    await expect(stay).toBeFocused();
  }
});
