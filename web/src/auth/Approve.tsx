import { useEffect, useState } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { Challenge } from 'telemetry-web-api-client';
import { assertPasskey, codeMatches, passkeyMessage } from './passkey.js';
import './passkeys.css';

export function Approve() {
  const [scan] = useState(() => window.location.hash.slice(1));
  const [challenge, setChallenge] = useState<Challenge>();
  const [error, setError] = useState(
    codeMatches(scan) ? '' : 'Avaa kirjautumissivu toisella laitteella ja lue sen QR-koodi.',
  );
  const [status, setStatus] = useState<'waiting' | 'busy' | 'done' | 'cancelled'>('waiting');

  useEffect(() => {
    // The scan token never reaches the HTTP request line. Remove it from
    // this history entry as soon as the approval screen owns it.
    window.history.replaceState(window.history.state, '', window.location.pathname);
    if (!codeMatches(scan)) return;
    const controller = new AbortController();
    const { signal } = controller;
    async function prepare() {
      try {
        const next = unwrap(await api.startPasskey({ scan }, { signal }));
        if (next.step !== 'authenticate' || !next.number || !/^\d{4}$/u.test(next.number))
          throw new Error('Invalid QR');
        if (!signal.aborted) setChallenge(next);
      } catch (reason) {
        if (!signal.aborted) setError(passkeyMessage(reason));
      }
    }
    void prepare();
    return () => {
      controller.abort();
    };
  }, [scan]);

  async function approve(request: Challenge) {
    if (status !== 'waiting') return;
    setStatus('busy');
    try {
      const result = await assertPasskey(request);
      if (result.outcome !== 'approved') throw new Error('No approval');
      setStatus('done');
    } catch (reason) {
      setError(passkeyMessage(reason));
      setStatus('waiting');
    }
  }

  return (
    <section className="access approval">
      {status === 'done' ? (
        <>
          <h1>Kirjautuminen hyväksytty</h1>
          <p role="status">Voit palata toiselle laitteelle ja sulkea tämän sivun.</p>
        </>
      ) : status === 'cancelled' ? (
        <>
          <h1>Et hyväksynyt kirjautumista</h1>
          <p>Voit sulkea tämän sivun.</p>
        </>
      ) : (
        <>
          <h1>Vahvista kirjautuminen</h1>
          {error ? (
            <>
              <p className="notice notice-error" role="alert">
                {error}
              </p>
              <p>Lue tarvittaessa uusi QR-koodi.</p>
            </>
          ) : challenge ? (
            <>
              <p>
                Hyväksy vain itse avaamasi kirjautuminen osoitteessa <strong>{window.location.hostname}</strong>.
              </p>
              <p className="confirmation-number">
                <span>Tarkistusnumero</span>
                <strong>{challenge.number}</strong>
              </p>
              <p>
                Varmista, että näet saman numeron toisella näytöllä. Hyväksyntä antaa selaimelle pääsyn myös
                ajohistoriaan.
              </p>
              <button
                disabled={status === 'busy'}
                onClick={() => {
                  void approve(challenge);
                }}
              >
                Hyväksy kirjautuminen
              </button>
              <button
                className="text-button"
                disabled={status === 'busy'}
                onClick={() => {
                  setStatus('cancelled');
                }}
              >
                Peruuta
              </button>
            </>
          ) : (
            <p role="status">Haetaan kirjautumispyyntöä…</p>
          )}
        </>
      )}
    </section>
  );
}
