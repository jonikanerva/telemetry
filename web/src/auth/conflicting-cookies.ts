// The two-cookie state (ADR 0012, threat-model row of a second session
// cookie pair). A request with more than one session cookie gets 400
// `invalid_request` on every route, also on the session routes. The
// browser then cannot log in or read its session until the owner deletes
// the cookies of the site. Infer this only from the session read.
import { ApiRequestError } from 'telemetry-web-api-client';

/** True when a failed session read is the two-cookie state. */
export function isConflictingCookies(error: unknown): boolean {
  return (
    error instanceof ApiRequestError &&
    error.error.kind === 'problem' &&
    error.error.problem.code === 'invalid_request' &&
    error.error.problem.status === 400
  );
}
