import { enroll, calendarScenario, resetAuth } from './auth-support.js';
import { accessible, dashboard, scenario, sizes } from './dashboard-support.js';
import { expect, recordForeignRequests, test } from './support.js';

test.use({ timezoneId: 'America/New_York', locale: 'en-US' });
const pages = [
  ['/auto', 'Model Y'],
  ['/ajot', 'Ajot'],
  ['/parkissa', 'Parkissa'],
  ['/energia', 'Energia'],
  ['/lataus', 'Lataus'],
] as const;

for (const [path, title] of pages) {
  test('bookmarked ' + path + ' survives a new session and a hard reload', async ({ page, baseURL }) => {
    await resetAuth(page.request);
    await calendarScenario(page, baseURL ?? '');
    await enroll(page);
    await page.goto(path);
    const login = new URL(page.url());
    await expect(page.getByRole('heading', { name: 'Kirjaudu sisään' })).toBeVisible();
    expect(new URL(page.url()).searchParams.get('redirect')).toBe(path);
    await expect(page.locator('.navigation')).toHaveCount(0);
    await page.getByRole('button', { name: 'Kirjaudu tällä laitteella' }).click();
    await expect(page).toHaveURL(new URL(path, login).href);
    for (const reload of [false, true]) {
      if (reload) await page.reload();
      await expect(page.getByRole('heading', { level: 1, name: title, exact: true })).toBeVisible();
      const active = page.locator('.navigation a[aria-current="page"]');
      await expect(active).toHaveCount(1);
      await expect(active).toHaveAttribute('href', path);
      await expect(page).toHaveTitle((path === '/auto' ? 'Auto' : title) + ' · Tesla');
    }
  });
}

for (const size of sizes) {
  test.describe(size.name, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.name === 'phone' });
    test('the single vehicle, recent drives, and silhouette previews use real report contracts', async ({
      page,
      baseURL,
    }, info) => {
      await dashboard(page, baseURL, 'ohjaamo');
      const foreign = recordForeignRequests(page, baseURL ?? '');
      const batches: string[] = [];
      page.on('request', (req) => {
        if (req.url().includes('/drive/previews')) batches.push(req.url());
      });
      await page.goto('/auto');
      const dial = page.getByRole('link', { name: /Varaushistoria/ });
      await expect(dial).toContainText('54%');
      await expect(dial).toContainText('214 km');
      await expect(dial).not.toContainText('Viime ajojen kulutuksella');
      await expect(dial).toContainText('Teslan arvio 245 km');
      await expect(dial).not.toContainText('Akkulukema');
      await expect(page.locator('.temps')).toContainText('12–15 °C');
      await expect(page.locator('.odometer')).toContainText('12 801 km');
      await expect(page.locator('.pressure b')).toHaveCount(4);
      await expect(page.locator('.versions')).toContainText('2026.40.1');
      await expect(page.locator('.versions > div').filter({ hasText: 'TAD' }).locator('b')).toHaveText('14.2.1');
      await expect(page.locator('.versions')).not.toContainText('Kartat');
      await expect(page.locator('.navigation a')).toHaveText(['Auto', 'Ajot', 'Parkissa', 'Energia', 'Lataus']);
      await expect(page.locator('.rail-time')).toContainText('13:55');
      await expect(page.getByRole('button', { name: 'Kirjaudu ulos' })).toHaveCount(0);
      const img = page.getByAltText('Valkoinen Model Y Juniper');
      await expect(img).toBeVisible();
      expect(await img.evaluate((el: HTMLImageElement) => el.clientWidth)).toBeGreaterThan(100);
      const initial = await img.getAttribute('src');
      await page.getByRole('button', { name: 'Vaihda kuvakulmaa' }).click();
      await expect(img).not.toHaveAttribute('src', initial ?? '');
      await page.getByRole('button', { name: 'Edestä' }).click();
      await expect(page.locator('.row-trip')).toHaveCount(3);
      await expect(page.locator('.row-trip').first()).toContainText('Töistä kotiin');
      await expect(page.locator('.row-trip').first()).toContainText('29 km');
      await expect(page.locator('.row-trip').first()).toContainText('TAD 100 %');
      await expect(page.locator('.row-trip').first()).not.toContainText('osasta ajoa');
      await expect(page.getByRole('img', { name: 'Ajoreitin muoto' })).toHaveCount(3);
      expect(batches).toHaveLength(1);
      expect(foreign).toEqual([]);
      await page.screenshot({ path: info.outputPath('auto.png'), fullPage: true });
      await accessible(page);
      await dial.click();
      await expect(page).toHaveURL(/\/energia\/akku$/);
      await page.getByRole('button', { name: '30 pv' }).click();
      await page.getByRole('button', { name: '365 pv' }).click();
      await expect(page).toHaveURL(/\/energia\/akku\?jakso=1y$/);
      await page.goBack();
      await expect(page).toHaveURL(/\/auto$/);
      await page.goForward();
      await expect(page.getByRole('button', { name: '365 pv' })).toHaveAttribute('aria-pressed', 'true');
    });
    test('archive pages extend without duplicates and a month selection survives returning from a drive', async ({
      page,
      baseURL,
    }) => {
      await dashboard(page, baseURL, 'ohjaamo');
      await page.goto('/ajot');
      await expect(page.locator('.day-caption h2').first()).toHaveText('Tiistai 24.11.');
      const rows = page.locator('.journey-row');
      await expect(rows).toHaveCount(3);
      await page.getByRole('button', { name: 'Näytä vanhempia ajoja' }).click();
      await expect(rows).toHaveCount(4);
      await expect(page).toHaveURL(/sivu=2/);
      await expect(page.locator('.interval-summary')).toContainText('4 ajoa');
      const selector = page.getByRole('combobox', { name: 'Ajanjakso' });
      await selector.selectOption('2026-10');
      await expect(rows).toHaveCount(1);
      await expect(rows).toContainText('25 km');
      await page.getByRole('button', { name: 'Edellinen kuukausi' }).click();
      await expect(page.getByText('Ei ajoja tällä jaksolla.')).toBeVisible();
      await page.getByRole('button', { name: 'Seuraava kuukausi' }).click();
      await expect(selector).toHaveValue('2026-10');
      await page.getByRole('checkbox').check();
      await expect(page.getByRole('checkbox')).toBeChecked();
      await expect(page).toHaveURL(/lyhyet=true/);
      const previous = page.url();
      await rows.first().press('Enter');
      await expect(page).toHaveURL(/\/ajot\/ajo$/);
      await page.locator('.detail-back').click();
      await expect(page).toHaveURL(previous);
      await expect(rows.first()).toBeFocused();
      await expect(selector).toHaveValue('2026-10');
      await page.getByRole('link', { name: 'Auto', exact: true }).click();
      await page.getByRole('link', { name: 'Kaikki ajot' }).click();
      await expect(selector).toHaveValue('');
      await expect(page.getByRole('checkbox')).toBeChecked();
      await expect(rows).toHaveCount(3);
      expect(await page.evaluate(() => window.scrollY)).toBe(0);
      await accessible(page);
    });
  });
}
test('a short transfer is hidden until explicitly selected and does not change the stored archive', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL);
  await page.goto('/ajot');
  await expect(page.locator('.journey-row')).toHaveCount(3);
  const control = page.getByRole('checkbox');
  await control.check();
  await expect(page.locator('.journey-row')).toHaveCount(4);
  await expect(page.locator('.journey-row').filter({ hasText: 'alle 1 min' })).toHaveCount(1);
  await control.uncheck();
  await expect(page.locator('.journey-row')).toHaveCount(3);
});
test('a cut loss list removes the personal estimate from every consumer and keeps the Tesla estimate', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/consumption?**', async (r) => {
    const response = await r.fetch();
    const body = (await response.json()) as { gaps: { truncated: boolean } };
    body.gaps.truncated = true;
    await r.fulfill({ response, json: body });
  });
  await page.goto('/auto');
  const dial = page.getByRole('link', { name: /Varaushistoria/ });
  await expect(dial.locator('.dial-numbers b')).toHaveText('–');
  await expect(dial).toContainText('Ajotiedot ovat vajaat.');
  await expect(dial).toContainText('Teslan arvio 245 km');
  await accessible(page);
  await dial.click();
  const estimates = page.locator('.distance-est');
  await expect(estimates.first().locator('strong')).toHaveText('–');
  await expect(estimates.first()).toContainText('Ajotiedot ovat vajaat.');
  await expect(estimates.last()).toContainText('245 km');
  await page.getByRole('link', { name: 'Parkissa', exact: true }).click();
  await page.locator('.park-row').filter({ hasText: '10,9 → 7,3 kW' }).click();
  await expect(page.locator('.stop-counter').first()).toContainText('1,5 kWh');
  await expect(page.locator('.stop-counter').last().locator('b')).toHaveText('–');
  await page.getByRole('link', { name: 'Lataus', exact: true }).click();
  await expect(page.locator('.battery-endpoint.now .reading-pair > span')).toHaveText('–');
  await expect(page.locator('.price-sub')).not.toContainText('€/100 km');
});
test('an overdue vehicle keeps both range estimates and warns about stale readings', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/snapshot', async (r) => {
    const response = await r.fetch();
    const body = (await response.json()) as { vehicle: { freshness: string } };
    body.vehicle.freshness = 'overdue';
    await r.fulfill({ response, json: body });
  });
  await page.goto('/auto');
  const dial = page.getByRole('link', { name: /Varaushistoria/ });
  await expect(page.getByText('Auton tiedot ovat vanhentuneet.')).toBeVisible();
  await expect(dial).toContainText('214 km');
  await expect(dial).not.toContainText('Akkulukema');
  await dial.click();
  await expect(page.getByText('Auton tiedot ovat vanhentuneet.')).toBeVisible();
  await expect(page.locator('.distance-est').first()).toContainText('214 km');
});
test('failed archive refresh does not relabel old information as empty', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.goto('/ajot');
  await expect(page.locator('.journey-row')).toHaveCount(3);
  await scenario(page, baseURL, 'fault-database-unavailable');
  await page.locator('.rail-time').click();
  await expect(page.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(page.getByText('Ei ajoja tällä jaksolla.')).toHaveCount(0);
  await expect(page.locator('.journey-row')).toHaveCount(3);
  await scenario(page, baseURL, 'ohjaamo');
  await page.locator('.rail-time').click();
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('recent drives and history use times when the route name is incomplete', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/activity?**', async (r) => {
    const response = await r.fetch();
    const body = (await response.json()) as { items: { origin: string | null; destination: string | null }[] };
    for (const item of body.items) {
      item.origin = null;
      item.destination = null;
    }
    await r.fulfill({ response, json: body });
  });
  await page.goto('/auto');
  const recent = page.locator('.r-when').first();
  await expect(recent.locator('b')).toHaveText('17:00 – 17:30');
  await expect(recent.locator('small')).toHaveText('24.11.');
  await page.getByRole('link', { name: 'Kaikki ajot' }).click();
  const first = page.locator('.trip-place').first();
  await expect(first).toHaveText('17:00 – 17:30');
  await expect(first.locator('small')).toHaveCount(0);
});

test('a long named route fits the recent drive row on a narrow phone', async ({ page, baseURL }) => {
  await page.setViewportSize({ width: 320, height: 820 });
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/activity?**', async (route) => {
    const response = await route.fetch();
    const body = (await response.json()) as { items: { origin: string | null; destination: string | null }[] };
    for (const item of body.items) {
      if (item.origin === 'work' && item.destination === 'home') item.destination = 'favorite';
    }
    await route.fulfill({ response, json: body });
  });
  await page.goto('/auto');
  const title = page.locator('.row-trip .r-when b').first();
  await expect(title).toHaveText('Työpaikka → Suosikki');
  await page.evaluate(() => document.fonts.ready);
  expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await accessible(page);
});

for (const viewport of sizes) {
  test.describe(viewport.name, () => {
    test.use({ viewport: { width: viewport.width, height: viewport.height } });
    test('a flag from the approach names a short stop and a return home', async ({ page, baseURL }, info) => {
      await dashboard(page, baseURL, 'drive-places');
      await page.goto('/ajot');
      const trips = page.locator('.journey-row .trip-place');
      await expect(trips).toHaveText([
        '12:00 – 12:20Paluu kotiin',
        '10:00 – 10:25Lähtö kotoa',
        'Suosikki → Koti8:31 – 8:55',
        '8:00 – 8:30Saapuminen suosikkiin',
      ]);
      await page.screenshot({ path: info.outputPath('drive-places.png'), fullPage: true });
      await accessible(page);
      await page.locator('.journey-row').first().click();
      await expect(page.getByRole('heading', { name: 'Paluu kotiin' })).toBeVisible();
      await accessible(page);
      await page.goto('/parkissa');
      const stay = page.locator('.park-row').filter({ hasText: '8:55 – 10:00' });
      await expect(stay.locator('.stop-place b')).toContainText('Pysäköinti');
      await page.goto('/ajot/tad');
      await expect(page.locator('.tad-mode .trip-place b')).toHaveText([
        'Paluu kotiin',
        'Lähtö kotoa',
        'Suosikki → Koti',
        'Saapuminen suosikkiin',
      ]);
      await accessible(page);
      await page.goto('/energia/energiankaytto?jakso=7d');
      await page.locator('.use-group.use-drive').click();
      const usage = page.locator('.use-event');
      await expect(usage).toHaveCount(3);
      await expect(usage.first()).toContainText('Saapuminen suosikkiin');
      await expect(page.locator('.use-list')).not.toContainText('…');
      await page.screenshot({ path: info.outputPath('usage.png'), fullPage: true });
      await accessible(page);
    });
    test('reliable positions name districts and municipalities on every drive and parking view', async ({
      page,
      baseURL,
    }, info) => {
      await dashboard(page, baseURL, 'drive-areas');
      const foreign = recordForeignRequests(page, baseURL ?? '');
      const previews: string[] = [];
      page.on('response', (response) => {
        if (response.url().includes('/drive/previews')) void response.text().then((body) => previews.push(body));
      });
      const shot = async (name: string) => {
        await page.screenshot({ path: info.outputPath(name + '.png'), fullPage: true });
      };
      await page.goto('/ajot');
      const trips = page.locator('.journey-row .trip-place');
      await expect(trips).toHaveText([
        '12:50 – 13:10Määränpää · Kamppi',
        '12:20 – 12:30',
        'Turku → Kamppi11:40 – 12:00',
        '10:50 – 11:20Lähtöpaikka · Turku',
        'Turku10:20 – 10:30',
        'Kamppi → Turku8:30 – 10:00',
        'Työpaikka → Kamppi7:50 – 8:10',
        'Kotoa töihin7:00 – 7:30',
      ]);
      await shot('ajot');
      await accessible(page);
      expect(previews.join()).not.toMatch(/latitude|longitude|2026-|60\.\d|24\.\d/);

      await page.goto('/auto');
      await expect(page.locator('.row-trip .r-when')).toHaveText([
        '12:50 – 13:10Tänään · Määränpää · Kamppi',
        '12:20 – 12:30Tänään',
        'Turku → KamppiTänään 11:40 – 12:00',
      ]);
      await shot('auto');
      await accessible(page);

      await page.goto('/ajot/tad');
      await expect(page.locator('.tad-mode .trip-place b')).toHaveText([
        'Määränpää · Kamppi',
        'Ajo',
        'Turku → Kamppi',
        'Lähtöpaikka · Turku',
        'Turku',
        'Kamppi → Turku',
        'Työpaikka → Kamppi',
      ]);
      await shot('tad');
      // Only the opened drive may ask for its map background (ADR 0022).
      expect(foreign).toEqual([]);
      await page.locator('.tad-mode').nth(2).click();
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('Turku → Kamppi');
      await expect(page.locator('.route-first text')).toHaveText('Turku');
      await expect(page.locator('.route-last text')).toHaveText('Kamppi');
      await shot('ajo');
      await accessible(page);
      await page.getByRole('button', { name: 'Vanhempi ajo' }).click();
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('Lähtöpaikka · Turku');

      expect([...new Set(foreign)]).toEqual(['https://tiles.openfreemap.org']);

      await page.goto('/parkissa');
      // The second stay has no neighbour with a position at its end. The
      // departure names the fourth one, and the live stay uses its arrival.
      const sites = page.locator('.park-row .stop-place b');
      await expect(sites).toHaveText([
        /^Kamppi/,
        /^Pysäköinti/,
        /^Kamppi/,
        /^Turku/,
        /^Turku/,
        /^Turku/,
        /^Kamppi/,
        /^Työpaikka/,
      ]);
      await shot('parkissa');
      await accessible(page);
      // The map worker of the earlier page has stopped now.
      foreign.length = 0;
      await sites.nth(3).click();
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('Turku');
      expect(foreign).toEqual([]);
    });
  });
}

test('a charge can name both the stay row and its detail when boundary flags are absent', async ({ page, baseURL }) => {
  await dashboard(page, baseURL, 'ohjaamo');
  await page.route('**/api/v1/activity?**', async (route) => {
    const response = await route.fetch();
    const body = (await response.json()) as { items: Record<string, unknown>[] };
    for (const item of body.items)
      Object.assign(item, { origin: null, destination: null, parking_before: null, parking_after: null });
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/drive/previews', async (route) => {
    const { drives } = route.request().postDataJSON() as { drives: unknown[] };
    await route.fulfill({
      json: { shapes: drives.map(() => ({ segments: [], origin_area: 'Kamppi', destination_area: 'Kamppi' })) },
    });
  });
  await page.goto('/parkissa');
  const home = page.locator('.park-row').filter({ hasText: '10,9 → 7,3 kW' });
  await expect(home.locator('.stop-place b')).toContainText('Koti');
  await home.click();
  await expect(page.locator('.charge-breakdown')).toBeVisible();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Koti');
});

test('a preview outage keeps drives and stays usable and differs from a successful unnamed preview', async ({
  page,
  baseURL,
}) => {
  await dashboard(page, baseURL, 'drive-areas');
  let failing = true;
  await page.route('**/api/v1/drive/previews', async (route) => {
    if (failing) {
      await route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Unavailable',
          status: 503,
          code: 'database_unavailable',
          detail: 'Temporarily unavailable.',
        },
      });
      return;
    }
    const { drives } = route.request().postDataJSON() as { drives: unknown[] };
    await route.fulfill({
      json: { shapes: drives.map(() => ({ segments: [], origin_area: null, destination_area: null })) },
    });
  });
  const notice = page.getByText('Paikkatietojen haku epäonnistui.').first();
  for (const [path, row, detail] of [
    ['/ajot', '.journey-row', '.drive-view'],
    ['/parkissa', '.park-row', '.single-stop'],
  ] as const) {
    await page.goto(path);
    await expect(notice).toBeVisible();
    await page.locator(row).first().click();
    await expect(page.locator(detail)).toBeVisible();
    await expect(notice).toBeVisible();
  }
  failing = false;
  const restored = page.waitForResponse((response) => response.url().endsWith('/drive/previews') && response.ok());
  await page.getByRole('button', { name: 'Yritä uudelleen' }).click();
  await restored;
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Pysäköinti');
});

test('a long district stays inside its column on a narrow phone', async ({ page, baseURL }) => {
  await page.setViewportSize({ width: 320, height: 820 });
  await dashboard(page, baseURL, 'drive-areas');
  const district = 'Helsingin pitäjän kirkonkylä';
  await page.route('**/api/v1/drive/previews', async (route) => {
    const { drives } = route.request().postDataJSON() as { drives: unknown[] };
    await route.fulfill({
      json: { shapes: drives.map(() => ({ segments: [], origin_area: district, destination_area: null })) },
    });
  });
  for (const [path, row, selector, adjacent] of [
    ['/ajot', '.journey-row', '.trip-place small', '.trace'],
    ['/parkissa', '.park-row', '.stop-place b', '.stop-used'],
  ] as const) {
    await page.goto(path);
    const named = page.locator(row).filter({ hasText: district }).first();
    await expect(named.locator(selector)).toContainText(district);
    await page.evaluate(() => document.fonts.ready);
    const fits = await named.evaluate(
      (element, [text, neighbor]) => {
        const label = element.querySelector(text);
        const column = element.querySelector(neighbor);
        if (!label || !column) throw new Error('Missing row content');
        const range = document.createRange();
        range.selectNodeContents(label);
        return [...range.getClientRects()].every((r) => r.right <= column.getBoundingClientRect().left + 1);
      },
      [selector, adjacent] as const,
    );
    expect(fits, path).toBe(true);
  }
});
