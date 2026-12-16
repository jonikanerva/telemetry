// Use real browser-generated signatures and the production ceremony
// handlers. Only the operator's private Unix socket has a test substitute.
import type { CDPSession, Page } from '@playwright/test';
import { advanceClock, calendarScenario, resetAuth } from './auth-support.js';
import { accessible } from './dashboard-support.js';
import { expect, recordCspViolations, recordForeignRequests, test } from './support.js';

async function authenticator(cdp: CDPSession) {
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  return authenticatorId;
}

async function device(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  return { cdp, id: await authenticator(cdp) };
}

async function operator(page: Page) {
  const issued = await page.request.post('/test-only/auth/recovery');
  expect(issued.status()).toBe(200);
  const code: unknown = await issued.json();
  if (typeof code !== 'string') throw new Error('Missing test code');
  return code;
}

async function recovery(page: Page, name: string) {
  const code = await operator(page);
  await page.goto('/palautus');
  await page.getByLabel('Avaimen nimi').fill(name);
  await page.getByLabel('Palautuskoodi').fill(code);
  await page.getByRole('button', { name: 'Jatka' }).click();
  await page.getByRole('button', { name: 'Luo pääsyavain' }).click();
  await page.getByRole('button', { name: 'Vahvista uusi pääsyavain' }).click();
  await expect(page.getByRole('button', { name: 'Kirjaudu tällä laitteella' })).toBeVisible();
  return code;
}

async function signIn(page: Page) {
  await page.getByRole('button', { name: 'Kirjaudu tällä laitteella' }).click();
  await expect(page.getByRole('heading', { name: 'Model Y', level: 1 })).toBeVisible();
}

function post(page: Page, path: string, body: unknown) {
  return page.request.post('/api/v1/' + path, { headers: { origin: new URL(page.url()).origin }, data: body });
}

async function session(page: Page) {
  return (await page.request.get('/api/v1/session')).status();
}

test.beforeEach(async ({ page, baseURL }) => {
  await resetAuth(page.request);
  await calendarScenario(page, baseURL ?? '');
  await recordCspViolations(page);
});

test('the owner proves a new key, signs in, adds an independent key, and revokes sessions', async ({ page }) => {
  const { cdp, id } = await device(page);
  const code = await recovery(page, 'Puhelin');
  expect((await post(page, 'passkey/recover', { code, name: 'Again' })).status()).toBe(401);
  expect(await session(page)).toBe(401);
  await signIn(page);
  await page.getByRole('link', { name: 'Turvallisuus' }).click();
  await expect(page.getByText('Puhelin', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Poista Puhelin' })).toHaveCount(0);
  await accessible(page);
  await page.getByLabel('Avaimen nimi').fill('Vara-avain');
  await page.getByRole('button', { name: 'Lisää pääsyavain' }).click();
  await expect(page.getByRole('button', { name: 'Luo pääsyavain' })).toBeVisible();
  await cdp.send('WebAuthn.removeVirtualAuthenticator', { authenticatorId: id });
  await authenticator(cdp);
  await page.getByRole('button', { name: 'Luo pääsyavain' }).click();
  await page.getByRole('button', { name: 'Vahvista uusi pääsyavain' }).click();
  await expect(page.getByText('Vara-avain', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Poista Puhelin' }).click();
  await page.getByRole('button', { name: 'Vahvista poisto' }).click();
  await expect(page).toHaveURL(/\/login$/u);
  expect(await session(page)).toBe(401);
  await signIn(page);
  await page.goto('/turvallisuus');
  await expect(page.getByText('Vara-avain', { exact: true })).toBeVisible();
  await expect(page.getByText('Puhelin', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Kirjaudu ulos kaikilta laitteilta' }).click();
  await expect(page).toHaveURL(/\/login$/u);
  expect(await session(page)).toBe(401);
});

test('a phone approves the original /lataus tab, never signs itself in, and cannot reuse the QR', async ({
  page: phone,
  browser,
  baseURL,
}) => {
  await phone.setViewportSize({ width: 375, height: 812 });
  await device(phone);
  await recovery(phone, 'Puhelin');
  const carContext = await browser.newContext({
    baseURL: baseURL ?? '',
    ignoreHTTPSErrors: true,
    viewport: { width: 1280, height: 660 },
  });
  const car = await carContext.newPage();
  try {
    await calendarScenario(car, baseURL ?? '');
    await recordCspViolations(car);
    const foreign = recordForeignRequests(car, baseURL ?? '');
    const pending = car.waitForResponse((r) => r.url().endsWith('/api/v1/pair'));
    await car.goto('/lataus');
    const data: unknown = await (await pending).json();
    if (
      !data ||
      typeof data !== 'object' ||
      !('pair' in data) ||
      !data.pair ||
      typeof data.pair !== 'object' ||
      !('scan' in data.pair) ||
      typeof data.pair.scan !== 'string' ||
      !('number' in data.pair) ||
      typeof data.pair.number !== 'string'
    )
      throw new Error('Missing QR');
    const { scan, number } = data.pair;
    expect(Object.keys(data.pair).sort()).toEqual(['number', 'scan']);
    await expect(car.getByRole('img', { name: 'Kirjautumisen QR-koodi' })).toBeVisible();
    await expect(car.locator('.check-number strong')).toHaveText(number);
    await accessible(car);
    await expect(car.locator('.owner-qr')).toBeInViewport({ ratio: 1 });
    expect(foreign).toEqual([]);
    expect((await post(phone, 'pair/poll', { scan })).status()).toBe(401);
    await phone.bringToFront();
    await phone.goto('/vahvista#' + scan);
    await expect(phone.locator('.confirmation-number strong')).toHaveText(number);
    await expect(phone).toHaveURL(/\/vahvista$/u);
    await accessible(phone);
    expect(await session(car)).toBe(401);
    await phone.getByRole('button', { name: 'Hyväksy kirjautuminen' }).click();
    await expect(phone.getByRole('heading', { name: 'Kirjautuminen hyväksytty' })).toBeVisible();
    await car.bringToFront();
    await expect(car).toHaveURL(/\/lataus$/u, { timeout: 10_000 });
    expect(await session(car)).toBe(200);
    expect(await session(phone)).toBe(401);
    expect((await post(phone, 'passkey/start', { scan })).status()).toBe(401);
    await phone.goto('/login');
    await signIn(phone);
    await phone.goto('/turvallisuus');
    await phone.getByRole('button', { name: 'Kirjaudu ulos kaikilta laitteilta' }).click();
    await expect(phone).toHaveURL(/\/login$/u);
    expect(await session(car)).toBe(401);
  } finally {
    await carContext.close();
  }
});

test('an aborted or expired recovery does not displace the owner, a confirmed replacement does', async ({ page }) => {
  const { cdp, id } = await device(page);
  await recovery(page, 'Original');
  await signIn(page);
  const code = await operator(page);
  expect((await post(page, 'passkey/recover', { code, name: 'Pending' })).status()).toBe(200);
  await advanceClock(page.request, 15 * 60);
  expect((await post(page, 'passkey/recover', { code, name: 'Expired' })).status()).toBe(401);
  expect(await session(page)).toBe(200);
  await cdp.send('WebAuthn.removeVirtualAuthenticator', { authenticatorId: id });
  await authenticator(cdp);
  await recovery(page, 'Replacement');
  expect(await session(page)).toBe(401);
  await signIn(page);
  await page.goto('/turvallisuus');
  await expect(page.getByText('Replacement', { exact: true })).toBeVisible();
  await expect(page.getByText('Original', { exact: true })).toHaveCount(0);
});

test('a different authenticator cannot sign in using a key that has not passed the recovery proof', async ({
  page,
}) => {
  const { cdp, id } = await device(page);
  await recovery(page, 'Registered');
  await cdp.send('WebAuthn.removeVirtualAuthenticator', { authenticatorId: id });
  await authenticator(cdp);
  const code = await operator(page);
  await page.goto('/palautus');
  await page.getByLabel('Avaimen nimi').fill('Not confirmed');
  await page.getByLabel('Palautuskoodi').fill(code);
  await page.getByRole('button', { name: 'Jatka' }).click();
  await page.getByRole('button', { name: 'Luo pääsyavain' }).click();
  await expect(page.getByRole('button', { name: 'Vahvista uusi pääsyavain' })).toBeVisible();
  await page.goto('/login');
  const attempt = page.waitForResponse((r) => r.url().endsWith('/passkey/finish'));
  await page.getByRole('button', { name: 'Kirjaudu tällä laitteella' }).click();
  expect((await attempt).status()).toBe(401);
  expect(await session(page)).toBe(401);
});

test('one assertion is accepted once and cannot authorize a different operation', async ({ page }) => {
  await device(page);
  await recovery(page, 'Personal');
  const sign = page.waitForRequest((r) => r.url().endsWith('/passkey/finish'));
  await signIn(page);
  const previous: unknown = (await sign).postDataJSON();
  expect((await post(page, 'passkey/finish', previous)).status()).toBe(401);
  expect((await post(page, 'passkey/register', previous)).status()).toBe(401);
  expect((await post(page, 'security/start', { action: 'remove', id: 'invalid' })).status()).toBe(400);
  const status = await session(page);
  expect(status).toBe(200);
});

test('expired QR requests show a fresh start and the old number does not grant access', async ({ page }) => {
  await device(page);
  await recovery(page, 'Personal');
  await expect(page.locator('.owner-qr')).toBeVisible();
  const claim = (await page.context().cookies()).find((c) => c.name === '__Host-telemetry_pair');
  expect(claim?.httpOnly).toBe(true);
  expect(claim?.secure).toBe(true);
  expect(claim?.sameSite).toBe('Strict');
  expect(await page.evaluate(() => document.cookie)).not.toContain('__Host-telemetry_pair');
  await advanceClock(page.request, 120);
  await expect(page.getByText('QR-koodi on vanhentunut.')).toBeVisible();
  expect(await session(page)).toBe(401);
  await page.getByRole('button', { name: 'Luo uusi QR-koodi' }).click();
  await expect(page.locator('.owner-qr')).toBeVisible();
  await signIn(page);
});

test('unconfirmed sign-out everywhere drops the cached view and retries the same action', async ({ page }) => {
  await device(page);
  await recovery(page, 'Owner');
  await signIn(page);
  await page.goto('/turvallisuus');
  const endAll = '**/api/v1/security/sessions';
  await page.route(endAll, (r) => r.abort('failed'));
  await page.getByRole('button', { name: 'Kirjaudu ulos kaikilta laitteilta' }).click();
  await expect(page).toHaveURL(/\/logout$/u);
  await expect(page.getByRole('alert')).toContainText('Kaikkien laitteiden uloskirjautumista ei voitu vahvistaa');
  await expect(page.getByRole('navigation')).toHaveCount(0);
  await expect(page.getByText('Owner', { exact: true })).toHaveCount(0);
  expect(await session(page)).toBe(200);
  await page.unroute(endAll);
  const retry = page.waitForResponse((r) => r.url().endsWith('/api/v1/security/sessions'));
  await page.getByRole('button', { name: 'Yritä uloskirjautumista uudelleen' }).click();
  expect((await retry).status()).toBe(204);
  await expect(page).toHaveURL(/\/login/u);
  expect(await session(page)).toBe(401);
});

test('a lost confirmation never makes the browser promise that every device was signed out', async ({ page }) => {
  await device(page);
  await recovery(page, 'Owner');
  await signIn(page);
  await page.goto('/turvallisuus');
  await page.route(
    '**/api/v1/security/sessions',
    async (route) => {
      const committed = await route.fetch();
      expect(committed.status()).toBe(204);
      await route.abort('failed');
    },
    { times: 1 },
  );
  await page.getByRole('button', { name: 'Kirjaudu ulos kaikilta laitteilta' }).click();
  await expect(page).toHaveURL(/\/logout$/u);
  await expect(page.getByRole('alert')).toContainText('Kaikkien laitteiden uloskirjautumista ei voitu vahvistaa');
  expect(await session(page)).toBe(401);
  await expect(page.getByRole('navigation')).toHaveCount(0);
  await page.getByRole('link', { name: 'Palaa turvallisuusasetuksiin' }).click();
  await expect(page.getByRole('button', { name: 'Kirjaudu tällä laitteella' })).toBeVisible();
});
