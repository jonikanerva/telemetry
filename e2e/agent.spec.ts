// The agent token journeys (ADR 0020): requests with the bearer token to
// the test server over TLS, through the real router and guard. The server
// reads the digest of AGENT_TOKEN from WEB_AGENT_TOKEN_SHA256
// (playwright.config.ts). The scenario cookie selects the data of the
// fake source; the guard does not read it.

import { AGENT_TOKEN, TEST_PASSWORD, resetAuth } from './auth-support.js';
import { expect, test } from './support.js';

const SCENARIO = 'telemetry_test_scenario=s3-data';
const WRONG_TOKEN = 'a5'.repeat(32);

function agentHeaders(token: string): Record<string, string> {
  return { authorization: `Bearer ${token}`, cookie: SCENARIO };
}

test.beforeEach(async ({ request }) => {
  await resetAuth(request);
});

test('a valid agent token reads the snapshot, the battery, and the consumption', async ({ request }) => {
  const snapshot = await request.get('/api/v1/snapshot', { headers: agentHeaders(AGENT_TOKEN) });
  expect(snapshot.status()).toBe(200);
  expect(snapshot.headers()['set-cookie']).toBeUndefined();
  const body = (await snapshot.json()) as { readonly signals: Readonly<Record<string, unknown>> };
  expect(Object.keys(body.signals)).toHaveLength(44);
  expect(Object.keys(body.signals)).toContain('Version');

  for (const path of ['/api/v1/battery?range=24h', '/api/v1/consumption?range=7d']) {
    const response = await request.get(path, { headers: agentHeaders(AGENT_TOKEN) });
    expect(response.status(), path).toBe(200);
  }
});

test('a wrong agent token gets the 401 problem', async ({ request }) => {
  const response = await request.get('/api/v1/snapshot', { headers: agentHeaders(WRONG_TOKEN) });
  expect(response.status()).toBe(401);
  expect(response.headers()['content-type']).toMatch(/^application\/problem\+json/);
  const problem = (await response.json()) as { readonly code: string };
  expect(problem.code).toBe('unauthenticated');
});

test('the agent token cannot log in or read the session', async ({ request, baseURL }) => {
  const login = await request.post('/api/v1/session', {
    data: { password: TEST_PASSWORD },
    headers: { authorization: `Bearer ${AGENT_TOKEN}`, origin: new URL(baseURL ?? '').origin },
  });
  expect(login.status()).toBe(401);
  expect(login.headers()['set-cookie']).toBeUndefined();
  const session = await request.get('/api/v1/session', { headers: agentHeaders(AGENT_TOKEN) });
  expect(session.status()).toBe(401);
});

test('the bearer token never grants the dashboard, preview, or per-drive operations', async ({ request, baseURL }) => {
  const headers = { ...agentHeaders(AGENT_TOKEN), origin: baseURL ?? '' };
  const page = await request.get('/api/v1/activity?end=2026-11-27&days=30&prices=false', { headers });
  expect(page.status()).toBe(401);
  const tad = await request.get('/api/v1/tad?end=2026-11-27&days=30', { headers });
  expect(tad.status()).toBe(401);
  for (const path of ['/api/v1/drive/previews', '/api/v1/drive', '/api/v1/drive/route']) {
    const response = await request.post(path, { headers, data: {} });
    expect(response.status(), path).toBe(401);
    expect(response.headers()['cache-control']).toBe('no-store');
  }
});
