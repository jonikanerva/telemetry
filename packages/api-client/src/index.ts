// The handwritten facade of the generated API client.
//
// The web application imports only this module. The facade sets the
// runtime configuration, runs the generated Zod validators on every
// response body, and turns every failure into one `ApiError` value.
//
// Classification rule of a failed request:
// - The timeout signal fired: `timeout`.
// - The caller signal fired: the facade throws the abort reason. A
//   cancelled request has no result; TanStack Query discards it.
// - No HTTP response arrived (DNS, TLS, connection, CORS): `network`.
// - A 2xx response with a body that is not valid JSON or does not match
//   the success schema: `invalid_response`. The generated client returns
//   `{}` without validation for a 204 and for any 2xx with
//   `Content-Length: 0`, so the facade validates every success body again
//   with the success schema. An empty body never becomes data.
// - An operation without a response body (logout) succeeds only with the
//   declared status 204. Any other 2xx status is `invalid_response`.
// - A non-2xx response with a valid Problem body whose `status` equals the
//   HTTP status: `problem`.
// - Any other non-2xx response: `invalid_response`. This includes a
//   problem with an unknown `code`, and a 502 HTML or text page of an
//   intermediary (the Railway or Cloudflare proxy). The status of such a
//   response is kept, but the body is not trusted.
// The first import: the Zod configuration must run before the generated
// schemas are built.
import './zod-config.js';
export { mapResource } from './map-resource.js';
import { createClient, createConfig } from './generated/client/index.js';
import type { Client } from './generated/client/index.js';
import {
  createPair as generatedCreatePair,
  pollPair as generatedPollPair,
  startPasskey as generatedStartPasskey,
  registerPasskey as generatedRegisterPasskey,
  finishPasskey as generatedFinishPasskey,
  recoverPasskey as generatedRecoverPasskey,
  managePasskey as generatedManagePasskey,
  getSecurity as generatedGetSecurity,
  logoutEverywhere as generatedLogoutEverywhere,
  getActivity as generatedGetActivity,
  getRoutePreviews as generatedGetRoutePreviews,
  getBattery as generatedGetBattery,
  getBatteryHistory as generatedGetBatteryHistory,
  getCalendar as generatedGetCalendar,
  getCharges as generatedGetCharges,
  getNextCharge as generatedGetNextCharge,
  inspectDrive as generatedInspectDrive,
  getDriveRoute as generatedGetDriveRoute,
  compareDrives as generatedCompareDrives,
  getConsumption as generatedGetConsumption,
  getHealth as generatedGetHealth,
  getSession as generatedGetSession,
  getSnapshot as generatedGetSnapshot,
  getSinceCharge as generatedGetSinceCharge,
  getTad as generatedGetTad,
  login as generatedLogin,
  logout as generatedLogout,
} from './generated/sdk.gen.js';
import type {
  Answer,
  Challenge,
  Claim,
  LoginOptions,
  Manage,
  Pair,
  PasskeyResult,
  Recovery,
  Security,
  Start,
  ActivityDay,
  ActivityPage,
  ActivityItem,
  DailyCharge,
  KnownPlace,
  RoutePreviews,
  RouteShape,
  RelativePoint,
  PreviewSelection,
  BatteryCharts,
  BatteryHistory,
  ParkingObservation,
  BatteryRange,
  BatteryStatus,
  BatteryTiles,
  BatteryView,
  CalendarDay,
  CalendarEnd,
  CalendarEvent,
  CalendarJournal,
  CalendarKind,
  CalendarLock,
  CalendarLockSeries,
  CalendarSample,
  CalendarSeries,
  CalendarSignals,
  CalendarTotals,
  CalendarView,
  CapacityChange,
  CapacityTile,
  ChangeUnknownReason,
  ChargeDetail,
  ChargePoint,
  ChargesView,
  NextCharge,
  ChargeTarget,
  ChargeWindow,
  ChargeCost,
  DcComparison,
  DcPoint,
  Connection,
  ConsumptionTotals,
  ConsumptionUnits,
  ConsumptionView,
  CountUnit,
  Drive,
  EnergyEvent,
  EventPortion,
  EventReading,
  EventValues,
  ExcludedRows,
  Freshness,
  Gap,
  GapCount,
  GapKind,
  Gaps,
  GetCalendarData,
  GetActivityData,
  GetChargesData,
  DriveQuery,
  DriveRoute,
  RouteSample,
  ComparisonQuery,
  DriveView,
  ComparedDrive,
  DriveComparison,
  DrivePoint,
  DriveSignals,
  DrivePair,
  Health,
  Point,
  ProblemCode,
  RangeKey,
  Reading,
  Restarts,
  Series,
  Session,
  Signal,
  SignalValue,
  VehicleSnapshot,
  SinceChargeView,
  TadDrive,
  TadView,
  Unit,
  UnitSource,
  UnitSymbol,
} from './generated/types.gen.js';
import {
  zLoginOptions,
  zChallenge,
  zPasskeyResult,
  zSecurity,
  zBatteryView,
  zBatteryHistory,
  zActivityPage,
  zRoutePreviews,
  zCalendarView,
  zChargesView,
  zNextCharge,
  zConsumptionView,
  zDriveView,
  zDriveRoute,
  zDriveComparison,
  zGetCalendarQuery,
  zHealth,
  zProblem,
  zSession,
  zVehicleSnapshot,
  zSinceChargeView,
  zTadView,
} from './generated/zod.gen.js';

export type {
  Answer,
  Challenge,
  Claim,
  LoginOptions,
  Manage,
  Pair,
  PasskeyResult,
  Recovery,
  Security,
  Start,
  DriveRoute,
  RouteSample,
  DrivePoint,
  DriveSignals,
  DrivePair,
  DriveView,
  ComparedDrive,
  DriveComparison,
  ActivityDay,
  ActivityPage,
  ActivityItem,
  DailyCharge,
  KnownPlace,
  RoutePreviews,
  RouteShape,
  RelativePoint,
  PreviewSelection,
  BatteryCharts,
  BatteryHistory,
  ParkingObservation,
  BatteryRange,
  BatteryStatus,
  BatteryTiles,
  BatteryView,
  CalendarDay,
  CalendarEnd,
  CalendarEvent,
  CalendarJournal,
  CalendarKind,
  CalendarLock,
  CalendarLockSeries,
  CalendarSample,
  CalendarSeries,
  CalendarSignals,
  CalendarTotals,
  CalendarView,
  CapacityChange,
  CapacityTile,
  ChangeUnknownReason,
  ChargeDetail,
  ChargePoint,
  ChargesView,
  NextCharge,
  ChargeTarget,
  ChargeWindow,
  ChargeCost,
  DcComparison,
  DcPoint,
  Connection,
  ConsumptionTotals,
  ConsumptionUnits,
  ConsumptionView,
  CountUnit,
  Drive,
  EnergyEvent,
  EventPortion,
  EventReading,
  EventValues,
  ExcludedRows,
  Freshness,
  Gap,
  GapCount,
  GapKind,
  Gaps,
  Health,
  Point,
  ProblemCode,
  RangeKey,
  Reading,
  Restarts,
  Series,
  Session,
  Signal,
  SignalValue,
  VehicleSnapshot,
  SinceChargeView,
  TadDrive,
  TadView,
  Unit,
  UnitSource,
  UnitSymbol,
};

/** Local end date and calendar day count, as declared by the server. */
export type CalendarQuery = GetCalendarData['query'];

/** Validate a date-only search value against the same schema as the request. */
export function isCalendarDate(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    !value.startsWith('0000-') &&
    zGetCalendarQuery.safeParse({ end: value, days: '1' }).success
  );
}

/** A validated problem body: the output type of the generated schema. */
export type Problem = ReturnType<typeof zProblem.parse>;

/** The client deadline of one request, longer than the 30 s server timeout. */
export const DEFAULT_TIMEOUT_MS = 35_000;

export type ApiError =
  | { readonly kind: 'problem'; readonly problem: Problem }
  | { readonly kind: 'invalid_response'; readonly status: number | null }
  | { readonly kind: 'network' }
  | { readonly kind: 'timeout' };

export type ApiResult<T> = { readonly ok: true; readonly data: T } | { readonly ok: false; readonly error: ApiError };

/** The error that a query function throws for a failed request. */
export class ApiRequestError extends Error {
  readonly error: ApiError;

  constructor(error: ApiError) {
    super(`API request failed: ${error.kind}`);
    this.name = 'ApiRequestError';
    this.error = error;
  }
}

/** Returns the data of a result, or throws an `ApiRequestError`. */
export function unwrap<T>(result: ApiResult<T>): T {
  if (result.ok) {
    return result.data;
  }
  throw new ApiRequestError(result.error);
}

export type ApiClientOptions = {
  /** The origin of the API. The default empty string means the page origin. */
  readonly baseUrl?: string;
  /** The fetch function. The default is the global fetch. Tests inject a stub. */
  readonly fetch?: typeof globalThis.fetch;
  /** The deadline of one request in milliseconds. */
  readonly timeoutMs?: number;
};

export type RequestOptions = {
  /** The signal of the caller, for example the signal of TanStack Query. */
  readonly signal?: AbortSignal;
};

export type ApiClient = {
  readonly createPair: (options?: RequestOptions) => Promise<ApiResult<LoginOptions>>;
  readonly pollPair: (body: Claim, options?: RequestOptions) => Promise<ApiResult<PasskeyResult>>;
  readonly startPasskey: (body: Start, options?: RequestOptions) => Promise<ApiResult<Challenge>>;
  readonly registerPasskey: (body: Answer, options?: RequestOptions) => Promise<ApiResult<Challenge>>;
  readonly finishPasskey: (body: Answer, options?: RequestOptions) => Promise<ApiResult<PasskeyResult>>;
  readonly recoverPasskey: (body: Recovery, options?: RequestOptions) => Promise<ApiResult<Challenge>>;
  readonly managePasskey: (body: Manage, options?: RequestOptions) => Promise<ApiResult<Challenge>>;
  readonly getSecurity: (options?: RequestOptions) => Promise<ApiResult<Security>>;
  readonly logoutEverywhere: (options?: RequestOptions) => Promise<ApiResult<undefined>>;
  readonly getHealth: (options?: RequestOptions) => Promise<ApiResult<Health>>;
  readonly getSnapshot: (options?: RequestOptions) => Promise<ApiResult<VehicleSnapshot>>;
  /** GET /api/v1/session: the session of the request. */
  readonly getSession: (options?: RequestOptions) => Promise<ApiResult<Session>>;
  /** POST /api/v1/session: a login. The session cookie is HttpOnly; the page never sees it. */
  readonly login: (password: string, options?: RequestOptions) => Promise<ApiResult<Session>>;
  /** DELETE /api/v1/session: a logout. Success means status 204. */
  readonly logout: (options?: RequestOptions) => Promise<ApiResult<undefined>>;
  /** Signed changes since the latest charging session at the selected Helsinki day end. */
  readonly getSinceCharge: (end: string, options?: RequestOptions) => Promise<ApiResult<SinceChargeView>>;
  readonly getNextCharge: (options?: RequestOptions) => Promise<ApiResult<NextCharge>>;
  readonly getDriveComparison: (
    query: ComparisonQuery,
    options?: RequestOptions,
  ) => Promise<ApiResult<DriveComparison>>;
  readonly getTad: (query: CalendarQuery, options?: RequestOptions) => Promise<ApiResult<TadView>>;
  readonly getCharges: (query: GetChargesData['query'], options?: RequestOptions) => Promise<ApiResult<ChargesView>>;
  /** One completed drive. Requires a browser session. */
  readonly getActivity: (query: GetActivityData['query'], options?: RequestOptions) => Promise<ApiResult<ActivityPage>>;
  readonly getRoutePreviews: (body: PreviewSelection, options?: RequestOptions) => Promise<ApiResult<RoutePreviews>>;
  readonly getDriveRoute: (query: DriveQuery, options?: RequestOptions) => Promise<ApiResult<DriveRoute>>;
  readonly getDrive: (query: DriveQuery, options?: RequestOptions) => Promise<ApiResult<DriveView>>;
  /** Helsinki calendar history and current vehicle status. Requires a browser session. */
  readonly getCalendar: (query: CalendarQuery, options?: RequestOptions) => Promise<ApiResult<CalendarView>>;
  readonly getBatteryHistory: (range: RangeKey, options?: RequestOptions) => Promise<ApiResult<BatteryHistory>>;
  /** GET /api/v1/battery?range=<range>: the battery view of one range. */
  readonly getBattery: (range: RangeKey, options?: RequestOptions) => Promise<ApiResult<BatteryView>>;
  /** GET /api/v1/consumption?range=<range>: the drives of one range. */
  readonly getConsumption: (range: RangeKey, options?: RequestOptions) => Promise<ApiResult<ConsumptionView>>;
};

// The result shape of a generated SDK function with `throwOnError: false`.
type GeneratedOutcome = {
  readonly data?: unknown;
  readonly error?: unknown;
  readonly response?: Response | undefined;
};

// The success rule of one operation: a JSON body that matches the schema,
// or no body with status 204.
type Success<T> =
  | { readonly kind: 'json'; readonly schema: { readonly safeParse: (value: unknown) => Parsed<T> } }
  | { readonly kind: 'no_content'; readonly value: T };

type Parsed<T> = { readonly success: true; readonly data: T } | { readonly success: false };

const healthBody: Success<Health> = { kind: 'json', schema: zHealth };
const snapshotBody: Success<VehicleSnapshot> = { kind: 'json', schema: zVehicleSnapshot };
const sessionBody: Success<Session> = { kind: 'json', schema: zSession };
const batteryHistoryBody: Success<BatteryHistory> = { kind: 'json', schema: zBatteryHistory };
const batteryBody: Success<BatteryView> = { kind: 'json', schema: zBatteryView };
const sinceChargeBody: Success<SinceChargeView> = { kind: 'json', schema: zSinceChargeView };
const planBody: Success<NextCharge> = { kind: 'json', schema: zNextCharge };
const activityBody: Success<ActivityPage> = { kind: 'json', schema: zActivityPage };
const shapesBody: Success<RoutePreviews> = { kind: 'json', schema: zRoutePreviews };
const routeBody: Success<DriveRoute> = { kind: 'json', schema: zDriveRoute };
const comparisonBody: Success<DriveComparison> = { kind: 'json', schema: zDriveComparison };
const tadBody: Success<TadView> = { kind: 'json', schema: zTadView };
const chargesBody: Success<ChargesView> = { kind: 'json', schema: zChargesView };
const driveBody: Success<DriveView> = { kind: 'json', schema: zDriveView };
const calendarBody: Success<CalendarView> = { kind: 'json', schema: zCalendarView };
const consumptionBody: Success<ConsumptionView> = { kind: 'json', schema: zConsumptionView };
const noContent: Success<undefined> = { kind: 'no_content', value: undefined };

export function createApiClient(options: ApiClientOptions = {}): ApiClient {
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  const client: Client = createClient(
    createConfig({
      baseUrl: options.baseUrl ?? '',
      credentials: 'same-origin',
      // Always parse the body as JSON. With 'auto', a response with another
      // content type skips the response validator.
      parseAs: 'json',
      throwOnError: false,
      ...(options.fetch === undefined ? {} : { fetch: options.fetch }),
    }),
  );

  // One signal aborts the request at the deadline or when the caller
  // cancels. The facade also races the call against that signal, so the
  // result does not depend on how fetch and the body read react to the
  // abort. Node, for example, can lose the link between the signal and a
  // Request after a garbage collection.
  async function run<T>(
    caller: AbortSignal | undefined,
    success: Success<T>,
    call: (signal: AbortSignal) => Promise<GeneratedOutcome>,
  ): Promise<ApiResult<T>> {
    if (caller?.aborted === true) {
      throw caller.reason;
    }
    const controller = new AbortController();
    let cause: 'timeout' | 'caller' | undefined;
    let wake: () => void = () => undefined;
    const aborted = new Promise<undefined>((resolve) => {
      wake = () => {
        resolve(undefined);
      };
    });
    const stop = (reason: 'timeout' | 'caller'): void => {
      cause ??= reason;
      controller.abort(
        reason === 'caller' ? caller?.reason : new DOMException('The request timed out.', 'TimeoutError'),
      );
      wake();
    };
    const onCallerAbort = (): void => {
      stop('caller');
    };
    const timer = setTimeout(() => {
      stop('timeout');
    }, timeoutMs);
    caller?.addEventListener('abort', onCallerAbort, { once: true });
    let outcome: GeneratedOutcome | undefined;
    try {
      outcome = await Promise.race([call(controller.signal), aborted]);
    } finally {
      clearTimeout(timer);
      caller?.removeEventListener('abort', onCallerAbort);
    }
    if (cause === 'caller') {
      throw caller?.reason;
    }
    if (cause === 'timeout' || outcome === undefined) {
      return { ok: false, error: { kind: 'timeout' } };
    }
    const response = outcome.response;
    if (response === undefined) {
      return { ok: false, error: { kind: 'network' } };
    }
    if (response.ok) {
      return outcome.error === undefined
        ? decodeSuccess(success, response.status, outcome.data)
        : { ok: false, error: { kind: 'invalid_response', status: response.status } };
    }
    return { ok: false, error: classifyErrorBody(response.status, outcome.error) };
  }

  // The reader has two database slots. Queue additional panel reads here,
  // outside the per-request deadline. Authentication never waits on history.
  let slots = 2;
  const waiting: (() => void)[] = [];
  async function read<T>(
    caller: AbortSignal | undefined,
    success: Success<T>,
    call: (signal: AbortSignal) => Promise<GeneratedOutcome>,
  ): Promise<ApiResult<T>> {
    caller?.throwIfAborted();
    if (slots > 0) slots--;
    else
      await new Promise<void>((resolve, reject) => {
        const ready = () => {
          caller?.removeEventListener('abort', cancel);
          resolve();
        };
        const cancel = () => {
          const i = waiting.indexOf(ready);
          if (i !== -1) waiting.splice(i, 1);
          reject(caller?.reason instanceof Error ? caller.reason : new DOMException('Request cancelled', 'AbortError'));
        };
        waiting.push(ready);
        caller?.addEventListener('abort', cancel, { once: true });
      });
    try {
      return await run(caller, success, call);
    } finally {
      const next = waiting.shift();
      if (next) next();
      else slots++;
    }
  }

  return {
    createPair: async (request = {}) =>
      run<LoginOptions>(request.signal, { kind: 'json', schema: zLoginOptions }, async (signal) =>
        generatedCreatePair({ client, signal, body: {}, cache: 'no-store' }),
      ),
    pollPair: async (body, request = {}) =>
      run<PasskeyResult>(request.signal, { kind: 'json', schema: zPasskeyResult }, async (signal) =>
        generatedPollPair({ client, signal, body, cache: 'no-store' }),
      ),
    startPasskey: async (body, request = {}) =>
      run<Challenge>(request.signal, { kind: 'json', schema: zChallenge }, async (signal) =>
        generatedStartPasskey({ client, signal, body, cache: 'no-store' }),
      ),
    registerPasskey: async (body, request = {}) =>
      run<Challenge>(request.signal, { kind: 'json', schema: zChallenge }, async (signal) =>
        generatedRegisterPasskey({ client, signal, body, cache: 'no-store' }),
      ),
    finishPasskey: async (body, request = {}) =>
      run<PasskeyResult>(request.signal, { kind: 'json', schema: zPasskeyResult }, async (signal) =>
        generatedFinishPasskey({ client, signal, body, cache: 'no-store' }),
      ),
    recoverPasskey: async (body, request = {}) =>
      run<Challenge>(request.signal, { kind: 'json', schema: zChallenge }, async (signal) =>
        generatedRecoverPasskey({ client, signal, body, cache: 'no-store' }),
      ),
    managePasskey: async (body, request = {}) =>
      run<Challenge>(request.signal, { kind: 'json', schema: zChallenge }, async (signal) =>
        generatedManagePasskey({ client, signal, body, cache: 'no-store' }),
      ),
    getSecurity: async (request = {}) =>
      run<Security>(request.signal, { kind: 'json', schema: zSecurity }, async (signal) =>
        generatedGetSecurity({ client, signal, cache: 'no-store' }),
      ),
    logoutEverywhere: async (request = {}) =>
      run<undefined>(request.signal, noContent, async (signal) =>
        generatedLogoutEverywhere({ client, signal, cache: 'no-store' }),
      ),
    getHealth: async (request = {}) =>
      run(request.signal, healthBody, async (signal) => generatedGetHealth({ client, signal })),
    getSnapshot: async (request = {}) =>
      read(request.signal, snapshotBody, async (signal) => generatedGetSnapshot({ client, signal })),
    getSession: async (request = {}) =>
      run(request.signal, sessionBody, async (signal) => generatedGetSession({ client, signal })),
    login: async (password, request = {}) =>
      run(request.signal, sessionBody, async (signal) => generatedLogin({ client, signal, body: { password } })),
    logout: async (request = {}) =>
      run(request.signal, noContent, async (signal) => generatedLogout({ client, signal })),
    getBatteryHistory: async (range, request = {}) =>
      read(request.signal, batteryHistoryBody, async (signal) =>
        generatedGetBatteryHistory({ client, signal, query: { range } }),
      ),
    getBattery: async (range, request = {}) =>
      read(request.signal, batteryBody, async (signal) => generatedGetBattery({ client, signal, query: { range } })),
    getSinceCharge: async (end, request = {}) =>
      read(request.signal, sinceChargeBody, async (signal) =>
        generatedGetSinceCharge({ client, signal, query: { end } }),
      ),
    getNextCharge: async (request = {}) =>
      read(request.signal, planBody, async (signal) => generatedGetNextCharge({ client, signal })),
    getActivity: async (query, request = {}) =>
      read(request.signal, activityBody, async (signal) =>
        generatedGetActivity({ client, signal, query, cache: 'no-store' }),
      ),
    getRoutePreviews: async (body, request = {}) =>
      read(request.signal, shapesBody, async (signal) =>
        generatedGetRoutePreviews({ client, signal, body, cache: 'no-store' }),
      ),
    getDriveRoute: async (body, request = {}) =>
      read(request.signal, routeBody, async (signal) =>
        generatedGetDriveRoute({ client, signal, body, cache: 'no-store' }),
      ),
    getDriveComparison: async (body, request = {}) =>
      read(request.signal, comparisonBody, async (signal) =>
        generatedCompareDrives({ client, signal, body, cache: 'no-store' }),
      ),
    getTad: async (query, request = {}) =>
      read(request.signal, tadBody, async (signal) => generatedGetTad({ client, signal, query })),
    getCharges: async (query, request = {}) =>
      read(request.signal, chargesBody, async (signal) => generatedGetCharges({ client, signal, query })),
    getDrive: async (body, request = {}) =>
      read(request.signal, driveBody, async (signal) =>
        generatedInspectDrive({ client, signal, body, cache: 'no-store' }),
      ),
    getCalendar: async (query, request = {}) => {
      // The SDK rejects malformed dates before fetch. Give that local
      // failure the same non-retryable classification as the server.
      if (!zGetCalendarQuery.safeParse(query).success) {
        return {
          ok: false,
          error: {
            kind: 'problem',
            problem: {
              type: 'about:blank',
              title: 'Bad Request',
              status: 400,
              code: 'invalid_request',
              detail: 'The client rejected an invalid calendar selection before sending the request.',
            },
          },
        };
      }
      return read(request.signal, calendarBody, async (signal) => generatedGetCalendar({ client, signal, query }));
    },
    getConsumption: async (range, request = {}) =>
      read(request.signal, consumptionBody, async (signal) =>
        generatedGetConsumption({ client, signal, query: { range } }),
      ),
  };
}

function decodeSuccess<T>(success: Success<T>, status: number, data: unknown): ApiResult<T> {
  switch (success.kind) {
    case 'json': {
      // A 204 or an empty body gives `{}` from the generated client, so
      // the status must also be one with a body.
      const parsed = status === 204 ? { success: false as const } : success.schema.safeParse(data);
      return parsed.success
        ? { ok: true, data: parsed.data }
        : { ok: false, error: { kind: 'invalid_response', status } };
    }
    case 'no_content':
      return status === 204
        ? { ok: true, data: success.value }
        : { ok: false, error: { kind: 'invalid_response', status } };
    default:
      return unknownSuccess(success, status);
  }
}

// The fallback of the exhaustive switch over the success rules.
function unknownSuccess(_success: never, status: number): ApiResult<never> {
  return { ok: false, error: { kind: 'invalid_response', status } };
}

function classifyErrorBody(status: number, body: unknown): ApiError {
  const parsed = zProblem.safeParse(body);
  if (parsed.success && parsed.data.status === status) {
    return { kind: 'problem', problem: parsed.data };
  }
  return { kind: 'invalid_response', status };
}

/**
 * Whether one retry of a read can help (design §7): the server was busy or
 * unavailable, or the network failed. A write needs its own idempotency rule.
 */
export function isRetryable(error: ApiError): boolean {
  switch (error.kind) {
    case 'network':
      return true;
    case 'timeout':
    case 'invalid_response':
      return false;
    case 'problem':
      return isRetryableProblem(error.problem.code);
    default:
      return unknownValue(error);
  }
}

function isRetryableProblem(code: ProblemCode): boolean {
  switch (code) {
    case 'database_unavailable':
    case 'service_busy':
    case 'timeout':
      return true;
    case 'unauthenticated':
    case 'invalid_credentials':
    case 'login_throttled':
    case 'forbidden_origin':
    case 'invalid_request':
    case 'unsupported_media_type':
    case 'payload_too_large':
    case 'not_found':
    case 'method_not_allowed':
    case 'data_contract_violation':
    case 'internal_error':
      return false;
    default:
      return unknownValue(code);
  }
}

/**
 * Whether the failure means that the request has no valid session: only
 * the problem code `unauthenticated`. A wrong password at login
 * (`invalid_credentials`) is not a session loss.
 */
export function isUnauthenticated(error: ApiError): boolean {
  return error.kind === 'problem' && error.problem.code === 'unauthenticated';
}

// The fallback of an exhaustive switch. The type is `never` at compile
// time; at run time a value outside the closed set gives the safe answer.
function unknownValue(_value: never): false {
  return false;
}

/** The client of the page origin. */
export const api: ApiClient = createApiClient();
