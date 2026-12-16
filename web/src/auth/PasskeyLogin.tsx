import { useEffect, useState } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { ApiRequestError, api, unwrap } from 'telemetry-web-api-client';
import type { LoginOptions, Pair } from 'telemetry-web-api-client';

import { LoginForm } from './LoginForm.js';
import { assertPasskey, canAuthenticate, passkeyMessage } from './passkey.js';
import './passkeys.css';

type Props = { readonly redirect: string };

export function PasskeyLogin({ redirect }: Props) {
  const [generation, refresh] = useState(0);
  const [options, setOptions] = useState<LoginOptions>();
  const [message, setMessage] = useState('');
  const [password, choosePassword] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    async function begin() {
      try {
        const next = unwrap(await api.createPair({ signal }));
        if (!signal.aborted) setOptions(next);
      } catch (error) {
        if (!signal.aborted) setMessage(passkeyMessage(error));
      }
    }
    void begin();
    return () => {
      controller.abort();
    };
  }, [generation]);

  function reload() {
    setOptions(undefined);
    setMessage('');
    refresh((value) => value + 1);
  }

  if (!options)
    return (
      <section className="access">
        <h1>Telemetria</h1>
        {message ? (
          <>
            <p role="alert">{message}</p>
            <button onClick={reload}>Yritä uudelleen</button>
          </>
        ) : (
          <p role="status">Avataan kirjautumista…</p>
        )}
      </section>
    );

  if (options.password_enabled && (password || !options.pair)) {
    return (
      <>
        <LoginForm redirect={redirect} />
        {options.setup_available ? (
          <a className="back-link" href="/palautus">
            Ota pääsyavain käyttöön
          </a>
        ) : null}
        {options.pair ? (
          <button
            className="text-button"
            onClick={() => {
              choosePassword(false);
              reload();
            }}
          >
            Palaa pääsyavaimeen
          </button>
        ) : null}
      </>
    );
  }
  return (
    <section className="access">
      <h1>Kirjaudu sisään</h1>
      {options.pair ? (
        <PairLogin pair={options.pair} redirect={redirect} reload={reload} />
      ) : (
        <p>Ota ensimmäinen pääsyavain käyttöön palautuskoodilla.</p>
      )}
      <div className="access-links">
        <a href="/palautus">Palauta pääsy</a>
        {options.password_enabled ? (
          <button
            className="text-button"
            onClick={() => {
              choosePassword(true);
            }}
          >
            Käytä salasanaa
          </button>
        ) : null}
      </div>
    </section>
  );
}

type PairProps = Props & { readonly pair: Pair; readonly reload: () => void };

function PairLogin({ pair, redirect, reload }: PairProps) {
  const [failure, setFailure] = useState('');
  const [localError, setLocalError] = useState('');
  const [busy, setBusy] = useState(false);
  const [attempt, setAttempt] = useState<AbortController>();
  const link = new URL('/vahvista', window.location.origin);
  link.hash = pair.scan;

  useEffect(
    () => () => {
      attempt?.abort();
    },
    [attempt],
  );
  useEffect(() => {
    if (busy || failure) return;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const result = unwrap(await api.pollPair({ scan: pair.scan }, { signal }));
        if (signal.aborted) return;
        if (result.outcome === 'signed_in') {
          window.location.replace(redirect);
          return;
        }
        if (result.outcome !== 'waiting') throw new Error('Invalid result');
        timer = setTimeout(() => {
          void poll();
        }, 2000);
      } catch (error) {
        if (!signal.aborted) {
          const expired =
            error instanceof ApiRequestError &&
            error.error.kind === 'problem' &&
            error.error.problem.code === 'invalid_credentials';
          setFailure(expired ? 'QR-koodi on vanhentunut.' : passkeyMessage(error));
        }
      }
    }
    timer = setTimeout(() => {
      void poll();
    }, 2000);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [pair, redirect, busy, failure]);

  async function local() {
    if (busy) return;
    setLocalError('');
    const controller = new AbortController();
    setAttempt(controller);
    const { signal } = controller;
    setBusy(true);
    try {
      const challenge = unwrap(await api.startPasskey({}, { signal }));
      if (challenge.number !== null || challenge.step !== 'authenticate') throw new Error('Invalid sign-in');
      const result = await assertPasskey(challenge, signal);
      if (result.outcome !== 'signed_in') throw new Error('Invalid sign-in');
      window.location.replace(redirect);
    } catch (error) {
      if (!signal.aborted) {
        setLocalError(passkeyMessage(error));
        setBusy(false);
      }
    }
  }

  return (
    <>
      <p>Lue QR-koodi puhelimesi kameralla ja vahvista kirjautuminen puhelimessa.</p>
      {failure ? (
        <div className="expired">
          <p role="status">{failure}</p>
          <button onClick={reload}>Luo uusi QR-koodi</button>
        </div>
      ) : (
        <>
          <QRCodeSVG
            className="owner-qr"
            value={link.href}
            level="M"
            marginSize={4}
            size={252}
            title="Kirjautumisen QR-koodi"
          />
          <p className="check-number">
            Tarkistusnumero <strong>{pair.number}</strong>
          </p>
          <p className="pair-validity">Koodi on voimassa kaksi minuuttia.</p>
        </>
      )}
      {canAuthenticate() ? (
        <button
          className="local-key"
          disabled={busy}
          onClick={() => {
            void local();
          }}
        >
          {busy ? 'Tunnistaudutaan…' : 'Kirjaudu tällä laitteella'}
        </button>
      ) : null}
      {localError ? (
        <p className="notice notice-error" role="alert">
          {localError}
        </p>
      ) : null}
    </>
  );
}
