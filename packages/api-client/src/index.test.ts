import { describe, expect, it } from 'vitest';
import { config as zodConfig } from 'zod';

import { createApiClient, isRetryable, isUnauthenticated } from './index.js';
import type { ApiError } from './index.js';

const BASE_URL = 'http://api.test';

type Stub = (request: Request) => Promise<Response>;

function clientWith(stub: Stub, timeoutMs = 1_000) {
  const requests: Request[] = [];
  const fetchStub = async (input: RequestInfo | URL): Promise<Response> => {
    if (!(input instanceof Request)) {
      throw new TypeError('the generated client passes a Request');
    }
    requests.push(input);
    return stub(input);
  };
  const client = createApiClient({ baseUrl: BASE_URL, fetch: fetchStub, timeoutMs });
  return { client, requests };
}

function json(status: number, body: unknown, contentType = 'application/json'): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': contentType } });
}

function problem(status: number, code: string, extra: Record<string, unknown> = {}): Response {
  return json(
    status,
    { type: 'about:blank', title: 'Reason', status, code, detail: 'Static text.', ...extra },
    'application/problem+json',
  );
}

describe('getHealth', () => {
  it('returns a valid health body', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, { status: 'ok', version: 'abc1234' })));
    const result = await client.getHealth();
    expect(result).toEqual({ ok: true, data: { status: 'ok', version: 'abc1234' } });
    expect(requests).toHaveLength(1);
    expect(requests[0]?.url).toBe(`${BASE_URL}/health`);
    expect(requests[0]?.method).toBe('GET');
    expect(requests[0]?.credentials).toBe('same-origin');
  });

  it('removes unknown keys from a valid success body', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(json(200, { status: 'ok', version: 'abc1234', extra: 'not in the contract' })),
    );
    expect(await client.getHealth()).toEqual({ ok: true, data: { status: 'ok', version: 'abc1234' } });
  });

  it('rejects a success body that does not match the schema', async () => {
    const { client } = clientWith(() => Promise.resolve(json(200, { status: 'ok' })));
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
  });

  it('rejects an unknown enum value in a success body', async () => {
    const { client } = clientWith(() => Promise.resolve(json(200, { status: 'degraded', version: 'x' })));
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
  });

  // With content-type detection, an HTML 200 page skips the validator. The
  // facade parses every body as JSON, so the page is an invalid response.
  it('rejects a 200 HTML page instead of returning it as data', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(
        new Response('<!doctype html><title>x</title>', { status: 200, headers: { 'Content-Type': 'text/html' } }),
      ),
    );
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
  });

  it('returns a valid problem body as a problem', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(problem(503, 'database_unavailable', { retry_after_seconds: 30 })),
    );
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: {
        kind: 'problem',
        problem: {
          type: 'about:blank',
          title: 'Reason',
          status: 503,
          code: 'database_unavailable',
          detail: 'Static text.',
          retry_after_seconds: 30,
        },
      },
    });
  });

  it('rejects a problem body with an unknown code', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(404, 'gone_fishing')));
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 404 },
    });
  });

  it('rejects a problem body without a status', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(
        json(
          404,
          { type: 'about:blank', title: 'Not Found', code: 'not_found', detail: 'x' },
          'application/problem+json',
        ),
      ),
    );
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 404 },
    });
  });

  it('rejects a problem body whose status differs from the HTTP status', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(
        json(
          500,
          { type: 'about:blank', title: 'Not Found', status: 404, code: 'not_found', detail: 'x' },
          'application/problem+json',
        ),
      ),
    );
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 500 },
    });
  });

  it('treats a non-JSON 502 page of an intermediary as an invalid response', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(
        new Response('<html>Bad Gateway</html>', { status: 502, headers: { 'Content-Type': 'text/html' } }),
      ),
    );
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 502 },
    });
  });

  it('treats an empty 503 body as an invalid response', async () => {
    const { client } = clientWith(() => Promise.resolve(new Response('', { status: 503 })));
    expect(await client.getHealth()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 503 },
    });
  });

  it('returns network when no response arrives', async () => {
    const { client } = clientWith(() => Promise.reject(new TypeError('fetch failed')));
    expect(await client.getHealth()).toEqual({ ok: false, error: { kind: 'network' } });
  });

  it('returns timeout when the deadline passes', async () => {
    // The stub never answers: the facade must end the request by itself.
    const { client } = clientWith(() => new Promise<Response>(() => undefined), 20);
    expect(await client.getHealth()).toEqual({ ok: false, error: { kind: 'timeout' } });
  });

  it('throws the abort reason when the caller cancels', async () => {
    const controller = new AbortController();
    const { client } = clientWith(() => {
      controller.abort();
      return new Promise<Response>(() => undefined);
    });
    await expect(client.getHealth({ signal: controller.signal })).rejects.toMatchObject({ name: 'AbortError' });
  });
});

const SESSION = { expires_at: '2026-12-27T08:00:00Z', idle_expires_at: '2026-12-04T08:00:00.123456Z' };

describe('getSession', () => {
  it('returns a valid session body', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, SESSION)));
    expect(await client.getSession()).toEqual({ ok: true, data: SESSION });
    expect(requests[0]?.url).toBe(`${BASE_URL}/api/v1/session`);
    expect(requests[0]?.method).toBe('GET');
    expect(requests[0]?.credentials).toBe('same-origin');
  });

  it('returns the problem unauthenticated for a 401', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(401, 'unauthenticated')));
    const result = await client.getSession();
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.error).toMatchObject({ kind: 'problem', problem: { code: 'unauthenticated', status: 401 } });
      expect(isUnauthenticated(result.error)).toBe(true);
    }
  });

  // The generated client returns `{}` without validation for these
  // responses. An empty body must never open a session.
  it.each([
    ['a 204 without a body', () => new Response(null, { status: 204 })],
    ['a 200 with Content-Length 0', () => new Response('', { status: 200, headers: { 'Content-Length': '0' } })],
    ['a 200 with an empty body', () => new Response('', { status: 200 })],
    ['a 200 with an empty object', () => json(200, {})],
  ])('rejects %s', async (_name, response) => {
    const { client } = clientWith(() => Promise.resolve(response()));
    const result = await client.getSession();
    expect(result).toMatchObject({ ok: false, error: { kind: 'invalid_response' } });
  });

  it.each([
    ['an instant without Z', { ...SESSION, expires_at: '2026-12-27T08:00:00+00:00' }],
    ['an instant with nanoseconds', { ...SESSION, expires_at: '2026-12-27T08:00:00.123456789Z' }],
    ['a missing field', { expires_at: SESSION.expires_at }],
  ])('rejects a session body with %s', async (_name, body) => {
    const { client } = clientWith(() => Promise.resolve(json(200, body)));
    expect(await client.getSession()).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });

  it('throws the abort reason when the caller cancels', async () => {
    const controller = new AbortController();
    const { client } = clientWith(() => {
      controller.abort();
      return new Promise<Response>(() => undefined);
    });
    await expect(client.getSession({ signal: controller.signal })).rejects.toMatchObject({ name: 'AbortError' });
  });
});

describe('getHealth with an empty success body', () => {
  it('rejects a 200 with Content-Length 0', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(new Response('', { status: 200, headers: { 'Content-Length': '0' } })),
    );
    expect(await client.getHealth()).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });
});

describe('starting a passkey login', () => {
  it('posts the request as JSON without an account identifier', async () => {
    const { client, requests } = clientWith(() =>
      Promise.resolve(
        json(200, {
          step: 'authenticate',
          ticket: 'a'.repeat(64),
          options: '{}',
          number: null,
        }),
      ),
    );
    expect((await client.startPasskey({})).ok).toBe(true);
    const request = requests[0];
    expect(request?.url).toBe(`${BASE_URL}/api/v1/passkey/start`);
    expect(request?.method).toBe('POST');
    expect(request?.headers.get('Content-Type')).toBe('application/json');
    expect(await request?.json()).toEqual({});
  });

  it('returns invalid_credentials, which is not a session loss', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(401, 'invalid_credentials')));
    const result = await client.startPasskey({});
    expect(result).toMatchObject({ ok: false, error: { kind: 'problem', problem: { code: 'invalid_credentials' } } });
    if (!result.ok) {
      expect(isUnauthenticated(result.error)).toBe(false);
    }
  });

  it('returns login_throttled with retry_after_seconds', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(429, 'login_throttled', { retry_after_seconds: 42 })));
    expect(await client.startPasskey({})).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'login_throttled', status: 429, retry_after_seconds: 42 } },
    });
  });

  it('rejects a 200 without a body', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(new Response('', { status: 200, headers: { 'Content-Length': '0' } })),
    );
    expect(await client.startPasskey({})).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });

  it('returns network when no response arrives', async () => {
    const { client } = clientWith(() => Promise.reject(new TypeError('fetch failed')));
    expect(await client.startPasskey({})).toEqual({ ok: false, error: { kind: 'network' } });
  });
});

describe('logout', () => {
  it('succeeds with 204 and an empty body', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(new Response(null, { status: 204 })));
    expect(await client.logout()).toEqual({ ok: true, data: undefined });
    expect(requests[0]?.url).toBe(`${BASE_URL}/api/v1/session`);
    expect(requests[0]?.method).toBe('DELETE');
  });

  it.each([
    ['a 200 with an empty body', () => new Response('', { status: 200 })],
    ['a 200 with Content-Length 0', () => new Response('', { status: 200, headers: { 'Content-Length': '0' } })],
    ['a 200 with an empty object', () => json(200, {})],
    ['a 205', () => new Response(null, { status: 205 })],
  ])('rejects %s', async (_name, response) => {
    const { client } = clientWith(() => Promise.resolve(response()));
    expect(await client.logout()).toMatchObject({ ok: false, error: { kind: 'invalid_response' } });
  });

  it('returns the problem forbidden_origin for a 403', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(403, 'forbidden_origin')));
    expect(await client.logout()).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'forbidden_origin' } },
    });
  });
});

describe('isUnauthenticated', () => {
  it.each([
    ['unauthenticated', true],
    ['invalid_credentials', false],
    ['login_throttled', false],
    ['forbidden_origin', false],
  ] as const)('classifies the problem code %s', (code, expected) => {
    const error: ApiError = {
      kind: 'problem',
      problem: { type: 'about:blank', title: 'x', status: 401, code, detail: 'x' },
    };
    expect(isUnauthenticated(error)).toBe(expected);
  });

  it('is false for failures without a problem', () => {
    expect(isUnauthenticated({ kind: 'network' })).toBe(false);
    expect(isUnauthenticated({ kind: 'timeout' })).toBe(false);
    expect(isUnauthenticated({ kind: 'invalid_response', status: 401 })).toBe(false);
  });
});

describe('isRetryable', () => {
  const cases: ReadonlyArray<readonly [ApiError, boolean]> = [
    [{ kind: 'network' }, true],
    [{ kind: 'timeout' }, false],
    [{ kind: 'invalid_response', status: 502 }, false],
  ];

  it.each(cases)('classifies %o', (error, expected) => {
    expect(isRetryable(error)).toBe(expected);
  });

  it.each([
    ['database_unavailable', true],
    ['service_busy', true],
    ['timeout', true],
    ['internal_error', false],
    ['unauthenticated', false],
    ['not_found', false],
  ] as const)('classifies the problem code %s', (code, expected) => {
    const error: ApiError = {
      kind: 'problem',
      problem: { type: 'about:blank', title: 'x', status: 503, code, detail: 'x' },
    };
    expect(isRetryable(error)).toBe(expected);
  });
});

describe('runtime configuration', () => {
  // The server CSP forbids eval; the Zod eval probe would report a violation.
  it('turns off the Zod code generation', () => {
    expect(zodConfig().jitless).toBe(true);
  });
});

describe('getBattery', () => {
  const noDataYet = {
    state: 'no_data_yet',
    generated_at: '2026-11-27T12:00:00Z',
    range: { key: '7d', from: '2026-11-20T12:00:00Z', to: '2026-11-27T12:00:00Z', bucket_seconds: 600 },
  };

  it('sends the range as a query parameter and returns a valid body', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, noDataYet)));
    expect(await client.getBattery('7d')).toEqual({ ok: true, data: noDataYet });
    expect(requests[0]?.url).toBe(`${BASE_URL}/api/v1/battery?range=7d`);
    expect(requests[0]?.credentials).toBe('same-origin');
  });

  it('rejects an unknown state as an invalid response, never as data', async () => {
    const { client } = clientWith(() => Promise.resolve(json(200, { ...noDataYet, state: 'empty' })));
    expect(await client.getBattery('7d')).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });

  it('rejects an available body without its series', async () => {
    const { client } = clientWith(() => Promise.resolve(json(200, { ...noDataYet, state: 'available' })));
    expect(await client.getBattery('7d')).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });

  it('rejects an empty 2xx body as an invalid response', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(new Response(null, { status: 200, headers: { 'Content-Length': '0' } })),
    );
    expect(await client.getBattery('7d')).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });

  it('returns a 503 problem as a problem', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(problem(503, 'database_unavailable', { retry_after_seconds: 30 })),
    );
    const result = await client.getBattery('24h');
    expect(result.ok).toBe(false);
    expect(result.ok ? null : result.error.kind).toBe('problem');
  });
});

describe('getConsumption', () => {
  const body = {
    generated_at: '2026-11-27T12:00:00Z',
    range: { key: '7d', from: '2026-11-20T12:00:00Z', to: '2026-11-27T12:00:00Z' },
    status: null,
    gaps: { items: [], truncated: false },
    units: { distance: 'mi', energy: 'kWh', consumption: 'Wh/km', temperature: '°C', speed: 'km/h' },
    drives: [],
    totals: {
      drives: 0,
      distance: null,
      energy_used: null,
      consumption: null,
      drives_without_consumption: 0,
      drives_with_data_loss: 0,
    },
    truncated: false,
  };

  it('sends the range as a query parameter and returns a valid body', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, body)));
    expect(await client.getConsumption('7d')).toEqual({ ok: true, data: body });
    expect(requests[0]?.url).toBe(`${BASE_URL}/api/v1/consumption?range=7d`);
  });

  it('rejects a body with another distance unit, never shows it as data', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(json(200, { ...body, units: { ...body.units, distance: 'km' } })),
    );
    expect(await client.getConsumption('7d')).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
  });
});

describe('getCalendar', () => {
  const query = { end: '2026-03-29', days: '1' } as const;
  const from = '2026-03-28T22:00:00Z';
  const to = '2026-03-29T21:00:00Z';
  const empty = { as_of: null, latest: null, history: [], truncated: false };
  const historical = { created_at: from, received_at: from, value: 0 };
  const latest = { created_at: to, received_at: to, value: 50 };
  const lock = { created_at: from, received_at: from, value: false };
  const values = {
    distance_km: null,
    energy_change_kwh: 0,
    soc_start_percent: { at: from, value: 50 },
    soc_end_percent: { at: to, value: 50 },
    temperature_start_c: null,
    temperature_end_c: null,
  };
  const entry = {
    kind: 'charge',
    start: from,
    end: to,
    state: 'ended',
    data_loss: false,
    values,
    portions: [{ from, to, values }],
  };
  const totals = {
    first_soc_percent: 0,
    last_soc_percent: null,
    odometer_change_km: null,
    drives: 0,
    driving_seconds: null,
    eligible_drives: 0,
    drive_km: null,
    drive_kwh: null,
    wh_per_km: null,
    charges: 1,
    measured_charges: 1,
    charge_kwh: 0,
  };
  const body = {
    totals,
    journal: { items: [entry], truncated: false },
    generated_at: '2026-03-30T12:00:00Z',
    from,
    to,
    days: [{ date: query.end, from, to, partial: false, totals }],
    vehicle: { connection: { state: 'none' }, last_received_at: to, freshness: 'not_expected' },
    gaps: { items: [], truncated: false },
    signals: {
      soc_percent: { as_of: historical, latest, history: [historical], truncated: true },
      charge_limit_percent: empty,
      energy_remaining_kwh: empty,
      inside_temp_c: empty,
      outside_temp_c: empty,
      odometer_km: empty,
      locked: { as_of: lock, latest: { ...lock, value: null }, history: [lock], truncated: false },
    },
  };

  it('sends local dates with the session and preserves current, historical, missing, and invalid readings', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, body)));
    expect(await client.getCalendar(query)).toEqual({ ok: true, data: body });
    expect(requests[0]?.url).toBe(`${BASE_URL}/api/v1/calendar?end=2026-03-29&days=1`);
    expect(requests[0]?.credentials).toBe('same-origin');
  });

  it('rejects missing coverage and an omitted daily measurement', async () => {
    for (const bad of [
      { ...body, totals: { ...totals, eligible_drives: undefined } },
      { ...body, days: [{ ...body.days[0], totals: { ...totals, charge_kwh: undefined } }] },
    ]) {
      const { client } = clientWith(() => Promise.resolve(json(200, bad)));
      expect(await client.getCalendar(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    }
  });

  it('rejects an invalid event end state or a missing measurement flag', async () => {
    for (const badEntry of [
      { ...entry, state: 'guessed' },
      { ...entry, data_loss: undefined },
    ]) {
      const bad = { ...body, journal: { ...body.journal, items: [badEntry] } };
      const { client } = clientWith(() => Promise.resolve(json(200, bad)));
      expect(await client.getCalendar(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    }
  });

  it('rejects invalid sample timestamps and missing coverage information', async () => {
    for (const series of [
      { ...empty, as_of: { ...historical, created_at: '2026-03-29T00:00:00+02:00' } },
      { ...empty, truncated: undefined },
    ]) {
      const bad = { ...body, signals: { ...body.signals, soc_percent: series } };
      const { client } = clientWith(() => Promise.resolve(json(200, bad)));
      expect(await client.getCalendar(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    }
  });

  it('reports an impossible local date before fetch without triggering a network retry', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, body)));
    const result = await client.getCalendar({ end: '2026-02-29', days: '7' });
    expect(result).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { status: 400, code: 'invalid_request' } },
    });
    expect(requests).toHaveLength(0);
    expect(!result.ok && isRetryable(result.error)).toBe(false);
  });

  it('keeps an invalid selection and a failed read distinct from empty history', async () => {
    for (const [status, code] of [
      [400, 'invalid_request'],
      [503, 'database_unavailable'],
    ] as const) {
      const { client } = clientWith(() => Promise.resolve(problem(status, code)));
      expect(await client.getCalendar(query)).toMatchObject({
        ok: false,
        error: { kind: 'problem', problem: { status, code } },
      });
    }
  });
});

describe('getDrive', () => {
  const query = { start: '2026-11-24T11:00:00.123456Z', end: '2026-11-24T11:42:00Z' };
  it('keeps microsecond bounds and rejects a malformed success', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, { ...query, during: { speed_kmh: [] } })));
    expect(await client.getDrive(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    expect(requests[0]?.url).toBe(BASE_URL + '/api/v1/drive');
    expect(requests[0]?.method).toBe('POST');
    expect(requests[0]?.cache).toBe('no-store');
    expect(await requests[0]?.json()).toEqual(query);
  });
  it('sends compared drive identifiers only in the request body', async () => {
    const body = { days: '7', end: '2026-11-25', starts: query.start } as const;
    const { client, requests } = clientWith(() => Promise.resolve(json(200, {})));
    expect(await client.getDriveComparison(body)).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
    expect(requests[0]?.url).toBe(BASE_URL + '/api/v1/drive-comparison');
    expect(requests[0]?.method).toBe('POST');
    expect(requests[0]?.cache).toBe('no-store');
    expect(await requests[0]?.json()).toEqual(body);
  });
  it('does not turn a rejected selection into an empty drive', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(400, 'invalid_request')));
    expect(await client.getDrive(query)).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'invalid_request' } },
    });
  });
});

describe('drive route', () => {
  const body = { start: '2026-03-29T11:00:00Z', end: '2026-03-29T11:02:00Z' };
  it('keeps the selection out of the URL and validates coordinates', async () => {
    const { client, requests } = clientWith(() =>
      Promise.resolve(
        json(200, {
          samples: [{ at: body.start, position: { latitude: 110, longitude: 10 } }],
          gaps: { items: [], truncated: false },
          truncated: false,
        }),
      ),
    );
    expect(await client.getDriveRoute(body)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    expect(requests[0]?.url).toBe(BASE_URL + '/api/v1/drive/route');
    expect(requests[0]?.method).toBe('POST');
    expect(requests[0]?.cache).toBe('no-store');
    expect(await requests[0]?.json()).toEqual(body);
  });
});

it('rejects malformed technical readings and incomplete battery histories', async () => {
  const { client } = clientWith(() => Promise.resolve(json(200, {})));
  const invalid = { ok: false, error: { kind: 'invalid_response', status: 200 } };
  expect(await client.getSnapshot()).toEqual(invalid);
  expect(await client.getBatteryHistory('7d')).toEqual(invalid);
});

describe('getCharges', () => {
  const query = {
    end: '2026-11-25',
    days: '7',
    first: '2026-11-22T13:00:00.123456Z',
    second: '2026-11-24T11:00:00Z',
  } as const;
  it('sends exact session starts and rejects missing coverage', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, { sessions: [], comparison: null })));
    expect(await client.getCharges(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    const url = new URL(requests[0]?.url ?? '');
    expect(url.pathname).toBe('/api/v1/charges');
    expect(url.searchParams.get('first')).toBe(query.first);
  });
  it('keeps a failed read distinct from no charges', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(503, 'database_unavailable')));
    expect(await client.getCharges(query)).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'database_unavailable' } },
    });
  });
});

describe('getNextCharge', () => {
  it('sends no vehicle inputs and rejects an incomplete plan', async () => {
    const { client, requests } = clientWith(() => Promise.resolve(json(200, { targets: [] })));
    expect(await client.getNextCharge()).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    const url = new URL(requests[0]?.url ?? '');
    expect(url.pathname).toBe('/api/v1/next-charge');
    expect(url.search).toBe('');
  });
  it('validates the problem when a read fails', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(503, 'database_unavailable')));
    expect(await client.getNextCharge()).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'database_unavailable' } },
    });
  });
});

describe('getTad', () => {
  const query = { end: '2026-11-25', days: '7' } as const;
  it('sends only the calendar selection and rejects an incomplete pair', async () => {
    const { client, requests } = clientWith(() =>
      Promise.resolve(
        json(200, {
          generated_at: '2026-11-25T10:00:00Z',
          status: null,
          drives: [],
          gaps: { items: [], truncated: false },
          truncated: false,
          latest: { at: '2026-11-25T09:30:00Z', assisted_km: 3 },
        }),
      ),
    );
    expect(await client.getTad(query)).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    const url = new URL(requests[0]?.url ?? '');
    expect(url.pathname).toBe('/api/v1/tad');
    expect(Object.fromEntries(url.searchParams)).toEqual(query);
  });
  it('distinguishes validated failures from an empty report', async () => {
    const { client } = clientWith(() => Promise.resolve(problem(503, 'database_unavailable')));
    expect(await client.getTad(query)).toMatchObject({
      ok: false,
      error: { kind: 'problem', problem: { code: 'database_unavailable' } },
    });
  });
});

describe('session-only dashboard requests', () => {
  const query = { end: '2026-11-27', days: '30', prices: false } as const;
  const drives = [{ start: '2026-11-27T08:00:00Z', end: '2026-11-27T08:30:00Z' }];
  it('rejects malformed or out-of-range data instead of accepting empty history', async () => {
    const { client, requests } = clientWith(() =>
      Promise.resolve(
        json(200, { shapes: [{ segments: [[{ x: 12, y: 0.1 }]], origin_area: null, destination_area: null }] }),
      ),
    );
    for (const result of [await client.getActivity(query), await client.getRoutePreviews({ drives })]) {
      expect(result).toEqual({ ok: false, error: { kind: 'invalid_response', status: 200 } });
    }
    const post = requests.at(-1);
    expect(post?.method).toBe('POST');
    expect(post?.url).toBe(BASE_URL + '/api/v1/drive/previews');
    expect(post?.cache).toBe('no-store');
    expect(await post?.json()).toEqual({ drives });
  });
  it('accepts a normalized line, strips extra fields, and retains stroke boundaries', async () => {
    const segments = [
      [
        { x: 0, y: 0.75 },
        { x: 1, y: 0.3 },
      ],
      [
        { x: 0.75, y: 0 },
        { x: 1, y: 1 },
      ],
    ];
    const shape = { segments, origin_area: 'Kamppi', destination_area: null };
    const { client } = clientWith(() => Promise.resolve(json(200, { shapes: [{ ...shape, other: true }] })));
    expect(await client.getRoutePreviews({ drives })).toEqual({ ok: true, data: { shapes: [shape] } });
  });
  it('reserves two data reads, skips a cancelled waiter and never queues session checks behind reports', async () => {
    const ready = Promise.withResolvers<undefined>();
    const gate = Promise.withResolvers<undefined>();
    let reads = 0;
    const { client } = clientWith(async (req) => {
      if (req.url.endsWith('/session')) return problem(401, 'unauthenticated');
      reads++;
      if (reads === 2) ready.resolve(undefined);
      await gate.promise;
      return problem(503, 'service_busy');
    });
    const ctrl = new AbortController();
    const active = [client.getActivity(query), client.getSnapshot()];
    const cancelled = client.getRoutePreviews({ drives }, { signal: ctrl.signal });
    const waiting = client.getConsumption('7d');
    await ready.promise;
    expect((await client.getSession()).ok).toBe(false);
    expect(reads).toBe(2);
    ctrl.abort();
    await expect(cancelled).rejects.toMatchObject({ name: 'AbortError' });
    gate.resolve(undefined);
    await Promise.all([...active, waiting]);
    expect(reads).toBe(3);
  });
});

describe('owner login contract', () => {
  it('only accepts a claim-free QR description and a four-digit comparison number', async () => {
    const scan = 'c'.repeat(64);
    const { client } = clientWith(() =>
      Promise.resolve(
        json(200, {
          pair: { scan, number: '0023', ignored: 'x' },
        }),
      ),
    );
    expect(await client.createPair()).toEqual({
      ok: true,
      data: { pair: { scan, number: '0023' } },
    });
    const malformed = clientWith(() => Promise.resolve(json(200, { pair: { scan, number: 1234 } })));
    expect(await malformed.client.createPair()).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
  });

  it('rejects a fake successful sign-in with no session and malformed approval errors', async () => {
    const first = clientWith(() => Promise.resolve(json(200, { outcome: 'signed_in' })));
    expect(await first.client.pollPair({ scan: 'c'.repeat(64) })).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 200 },
    });
    const second = clientWith(() => Promise.resolve(problem(401, 'not_a_public_code')));
    expect(await second.client.finishPasskey({ ticket: 'c'.repeat(64), credential: '{}' })).toEqual({
      ok: false,
      error: { kind: 'invalid_response', status: 401 },
    });
  });

  it('refuses incomplete ceremony options, unknown key actions and false logout confirmations', async () => {
    const { client } = clientWith(() =>
      Promise.resolve(json(200, { step: 'register', number: null, ticket: 'missing', options: '{}' })),
    );
    expect((await client.startPasskey({})).ok).toBe(false);
    expect((await client.getSecurity()).ok).toBe(false);
    expect((await client.logoutEverywhere()).ok).toBe(false);
  });
});
