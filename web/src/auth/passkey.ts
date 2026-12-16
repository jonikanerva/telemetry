// Keep credentials and challenges out of router state and query caches.
// The browser's JSON converters handle all WebAuthn byte fields, including
// the optional user handle and transport hints.
import { ApiRequestError, api, unwrap } from 'telemetry-web-api-client';
import type { Answer, Challenge, PasskeyResult } from 'telemetry-web-api-client';

class Unsupported extends Error {}

export function canAuthenticate(): boolean {
  return (
    typeof PublicKeyCredential !== 'undefined' &&
    typeof PublicKeyCredential.parseRequestOptionsFromJSON === 'function' &&
    typeof PublicKeyCredential.prototype.toJSON === 'function'
  );
}

export function codeMatches(value: string): boolean {
  return /^[a-f0-9]{64}$/u.test(value);
}

function requestOptions(text: string): PublicKeyCredentialRequestOptions {
  const value: unknown = JSON.parse(text);
  if (!value || typeof value !== 'object' || !('challenge' in value) || typeof value.challenge !== 'string') {
    throw new Error('Invalid challenge');
  }
  return PublicKeyCredential.parseRequestOptionsFromJSON({ ...value, challenge: value.challenge });
}

function creationOptions(text: string): PublicKeyCredentialCreationOptions {
  const value: unknown = JSON.parse(text);
  if (
    !value ||
    typeof value !== 'object' ||
    !('rp' in value) ||
    !('user' in value) ||
    !('challenge' in value) ||
    !('pubKeyCredParams' in value)
  ) {
    throw new Error('Invalid registration');
  }
  // The native parser validates the nested WebAuthn dictionaries.
  return PublicKeyCredential.parseCreationOptionsFromJSON(value as PublicKeyCredentialCreationOptionsJSON);
}

async function answer(challenge: Challenge, signal?: AbortSignal): Promise<Answer> {
  if (!canAuthenticate()) throw new Unsupported();
  const cancel = signal ? { signal } : {};
  const credential =
    challenge.step === 'register'
      ? await navigator.credentials.create({ publicKey: creationOptions(challenge.options), ...cancel })
      : await navigator.credentials.get({ publicKey: requestOptions(challenge.options), ...cancel });
  if (!(credential instanceof PublicKeyCredential)) throw new Error('No credential');
  return { ticket: challenge.ticket, credential: JSON.stringify(credential.toJSON()) };
}

export async function assertPasskey(challenge: Challenge, signal?: AbortSignal): Promise<PasskeyResult> {
  if (challenge.step === 'register') throw new Error('Wrong step');
  const body = await answer(challenge, signal);
  return unwrap(await api.finishPasskey(body, signal ? { signal } : {}));
}

export async function createPasskey(challenge: Challenge): Promise<Challenge> {
  if (challenge.step !== 'register') throw new Error('Wrong step');
  const result = unwrap(await api.registerPasskey(await answer(challenge)));
  if (result.step !== 'confirm') throw new Error('Missing confirmation');
  return result;
}

export function passkeyMessage(error: unknown): string {
  if (error instanceof Unsupported) return 'Tämä selain ei tue pääsyavaimia. Käytä puhelimen selainta.';
  if (error instanceof DOMException && error.name === 'NotAllowedError') {
    return 'Tunnistautuminen keskeytyi tai sopivaa pääsyavainta ei löytynyt.';
  }
  if (error instanceof DOMException && error.name === 'InvalidStateError') return 'Tämä pääsyavain on jo käytössä.';
  if (error instanceof ApiRequestError && error.error.kind === 'problem') {
    switch (error.error.problem.code) {
      case 'login_throttled':
        return 'Liian monta yritystä. Odota hetki ja yritä uudelleen.';
      case 'invalid_credentials':
        return 'Pyyntö on vanhentunut tai tunnistautuminen epäonnistui.';
      case 'invalid_request':
        return 'Tarkista avaimen nimi ja kokeile uudelleen.';
      case 'not_found':
        return 'Pääsyavaimia ei ole vielä otettu käyttöön.';
      default:
        break;
    }
  }
  return 'Palveluun ei saatu yhteyttä. Yritä uudelleen.';
}
