import AxeBuilder from '@axe-core/playwright';
import { loginByApi, resetAuth } from './auth-support.js';
import { WCAG_AA_TAGS, cspViolations, expect, recordCspViolations, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'fi-FI' });
test.beforeEach(async ({ page, request, baseURL }) => {
  await resetAuth(request);
  await loginByApi(page, baseURL ?? '');
  await page.clock.setFixedTime('2026-11-27T12:00:00Z');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charging', url: baseURL ?? '' }]);
  await recordCspViolations(page);
});

for (const phone of [false, true]) {
  const size = phone ? 'phone' : 'desktop';
  test.describe(size, () => {
    test.use({ viewport: { width: phone ? 320 : 1280, height: 900 }, hasTouch: phone });
    test('open charging history and compare two DC charges on the same interval', async ({ page }, info) => {
      await page.goto('/?end=2026-11-26&days=7');
      const history = page.getByRole('link', { name: 'Lataukset', exact: true });
      const response = page.waitForResponse((r) => new URL(r.url()).pathname === '/api/v1/charges');
      await history.press('Enter');
      const reply = await response;
      expect(reply.status()).toBe(200);
      expect(await reply.text()).not.toMatch(/latitude|longitude|vehicle_id|vin"|locatedathome/i);
      const list = page.locator('.charge-list');
      await expect(list.getByRole('button')).toHaveCount(4);
      const session = page.locator('.charge-session');
      await expect(session).toContainText('152 kW');
      await expect(session).toContainText('27 → 51 %');
      const select = page.getByRole('combobox', { name: 'Vertaa toiseen DC-lataukseen' });
      await select.selectOption({ index: 1 });
      const compare = page.locator('.dc-panel');
      await expect(compare).toContainText('27–43 %');
      await expect(compare).toContainText('5 min 0 s');
      await expect(compare).toContainText('4 min 0 s');
      await expect(compare).toContainText('26 °C');
      await expect(compare).toContainText('32 °C');
      await expect(compare.locator('.plot-band')).toHaveCount(1);
      await compare.getByText('Näytä taulukkona').press('Enter');
      await expect(compare.getByRole('table')).toHaveCount(2);
      await compare.getByText('Näytä taulukkona').press('Enter');
      for (const colorScheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme });
        await page.screenshot({ fullPage: true, path: info.outputPath(size + '-' + colorScheme + '.png') });
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(page.viewportSize()?.width);
        const result = await new AxeBuilder({ page }).withTags(WCAG_AA_TAGS).analyze();
        expect(result.violations).toEqual([]);
      }
      const ac = list.getByRole('button', { name: /Koti/ });
      if (phone) await ac.tap();
      else await ac.press('Enter');
      await expect(compare).toHaveCount(0);
      await expect(session).toContainText('+0,6 kWh');
      await expect(session).toContainText('0,72 kWh');
      await expect(session).toContainText('83,33 %');
      await expect(session).toContainText('Tesla ei ilmoita AC-tehon yksikköä');
      await expect(session.locator('.journal-portion')).toHaveCount(2);
      await expect(session.locator('.journal-portion').first()).toContainText('+0,3 kWh');
      await expect(session.locator('.journal-portion').last()).toContainText('+0,3 kWh');
      await session.getByText('Mittaukset ja laskentatapa').press('Enter');
      await expect(session.getByRole('table')).toHaveCount(1);
      await page.screenshot({ fullPage: true, path: info.outputPath(size + '-ac.png') });
      await list.getByRole('button', { name: /22\.11\./ }).click();
      await expect(session).toContainText('Yksi tauko');
      await expect(session).toContainText('Laskurin lukema pieneni');
      await expect(session).toContainText('Laturilta · osittain');
      await expect(session).toContainText('Laturilta saadun energian on oltava yli 0 kWh');
      await expect(session).toContainText('vähintään 0 kWh ja enintään laturilta saatu energia');
      await expect(session).toContainText('tietohäviö');
      await page.getByRole('link', { name: 'Takaisin yleiskatsaukseen' }).click();
      await expect(page).toHaveURL(/end=2026-11-26&days=7$/);
      expect(await cspViolations(page)).toEqual([]);
    });
  });
}

test('the same overnight charge opens from each day, separate from empty, ongoing, and failed reads', async ({
  page,
  baseURL,
}) => {
  await page.goto('/?end=2026-11-23&days=1&view=charges');
  const session = page.locator('.charge-session');
  const part = session.locator('.journal-portion');
  await expect(part).toHaveCount(1);
  await expect(part).toContainText('23.11.2026');
  await expect(session).toContainText('+0,6 kWh');
  const next = page.getByRole('button', { name: 'Seuraava päivä' });
  await next.click();
  await expect(part).toContainText('24.11.2026');
  await expect(session).toContainText('23.11.2026 klo 23.58');
  await expect(session).toContainText('+0,6 kWh');
  await next.click();
  await expect(page.locator('.dc-panel')).toContainText('Vertailuun tarvitaan toinen DC-lataus');
  await page.getByLabel('Jakson viimeinen päivä').fill('2026-11-27');
  await expect(session).toContainText('Käynnissä');
  await page.getByLabel('Jakson viimeinen päivä').fill('2026-11-21');
  await expect(page.getByText('Valitulla jaksolla ei havaittu latauksia.')).toBeVisible();
  await page
    .context()
    .addCookies([{ name: 'telemetry_test_scenario', value: 'fault-database-unavailable', url: baseURL ?? '' }]);
  await page.getByRole('button', { name: 'Päivitä' }).click();
  await expect(page.getByTestId('failure')).toContainText('Tietoja ei saatu');
  await expect(page.getByText('Valitulla jaksolla ei havaittu latauksia.')).toHaveCount(0);
});

test('the overnight meter stays visible when the price service fails', async ({ page, baseURL }) => {
  await page.goto('/?end=2026-11-23&days=1&view=charges');
  const cost = page.locator('.charge-cost');
  await expect(cost).toContainText('Hinta-arvio · 0,11 €');
  await expect(cost).toContainText('Hinnoiteltu 0,72 / 0,72 kWh');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charge-partial', url: baseURL ?? '' }]);
  await page.getByRole('button', { name: 'Päivitä' }).click();
  await expect(cost).toContainText('Osasumma · 0,04 €');
  await expect(cost).toContainText('Hinnoiteltu 0,36 / 0,72 kWh');
  await expect(cost).toContainText('Mittauksia tai hintoja puuttuu');
  await page.context().addCookies([{ name: 'telemetry_test_scenario', value: 'charge-outage', url: baseURL ?? '' }]);
  await page.getByRole('button', { name: 'Päivitä' }).click();
  await expect(cost).toContainText('Hintapalveluun ei saatu yhteyttä');
  await expect(page.locator('.charge-session')).toContainText('0,72 kWh');
  await page.getByRole('link', { name: 'Seuraava lataus' }).press('Enter');
  await expect(page).toHaveURL(/\/next-charge$/);
  await expect(page.locator('.plan-notes')).toContainText('Hintapalvelu ei vastaa');
});
