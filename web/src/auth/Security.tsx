import { useState } from 'react';
import { useNavigate } from '@tanstack/react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { Challenge, Manage } from 'telemetry-web-api-client';

import { performLogout } from './logout.js';
import { LogoutButton } from './LogoutButton.js';
import { assertPasskey, createPasskey, passkeyMessage } from './passkey.js';
import './passkeys.css';

type EnrollmentProps = {
  readonly challenge: Challenge;
  readonly cancel: () => void;
  readonly added: () => void;
  readonly recovery: boolean;
};

// Use separate gestures for creation and the proof with the new key.
// Leaving before that proof preserves the old keys and sessions.
function Enrollment({ challenge, cancel, added, recovery }: EnrollmentProps) {
  const [current, setCurrent] = useState(challenge);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const queryClient = useQueryClient();

  async function proceed() {
    if (busy) return;
    setBusy(true);
    try {
      if (current.step === 'register') {
        setCurrent(await createPasskey(current));
      } else {
        const result = await assertPasskey(current);
        if (recovery && result.outcome === 'revoked') {
          queryClient.clear();
          window.location.replace('/login');
        } else if (!recovery && result.outcome === 'added') added();
        else throw new Error('Unconfirmed enrollment');
      }
    } catch (reason) {
      setError(passkeyMessage(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="enroll">
      {error ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : (
        <>
          <p role="status">
            {current.step === 'register'
              ? 'Valitse, minne tallennat pääsyavaimen.'
              : 'Vahvista uusi avain tunnistautumalla sillä vielä kerran.'}
          </p>
          <button
            disabled={busy}
            onClick={() => {
              void proceed();
            }}
          >
            {current.step === 'register' ? 'Luo pääsyavain' : 'Vahvista uusi pääsyavain'}
          </button>
        </>
      )}
      <button className="text-button" disabled={busy} onClick={cancel}>
        {error ? 'Aloita alusta' : 'Peruuta'}
      </button>
    </div>
  );
}

function KeyName({ value, change }: { readonly value: string; readonly change: (name: string) => void }) {
  return (
    <label>
      Avaimen nimi
      <input
        required
        autoComplete="off"
        maxLength={40}
        placeholder="Esim. 1Password"
        value={value}
        onChange={(event) => {
          change(event.currentTarget.value);
        }}
      />
    </label>
  );
}

export function Recovery() {
  const [name, setName] = useState('');
  const [code, setCode] = useState('');
  const [challenge, setChallenge] = useState<Challenge>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  async function begin() {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      const request = unwrap(await api.recoverPasskey({ code: code.trim(), name: name.trim() }));
      if (request.step !== 'register') throw new Error('Invalid registration');
      setChallenge(request);
    } catch (reason) {
      setError(passkeyMessage(reason));
    } finally {
      setCode('');
      setBusy(false);
    }
  }
  return (
    <section className="access">
      <h1>Ota pääsyavain käyttöön</h1>
      <p>Tarvitset ylläpitokomennon antaman palautuskoodin. Se on voimassa 15 minuuttia.</p>
      <p className="reset-warning">
        Kun vahvistat uuden avaimen, aiemmat avaimet poistuvat ja kaikki laitteet kirjataan ulos.
      </p>
      {challenge ? (
        <Enrollment
          recovery
          challenge={challenge}
          cancel={() => {
            setChallenge(undefined);
          }}
          added={() => {
            setChallenge(undefined);
          }}
        />
      ) : (
        <form
          className="login-form"
          onSubmit={(event) => {
            event.preventDefault();
            void begin();
          }}
        >
          <KeyName value={name} change={setName} />
          <label>
            Palautuskoodi
            <input
              required
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={code}
              onChange={(event) => {
                setCode(event.currentTarget.value);
              }}
            />
          </label>
          {error ? (
            <p className="notice notice-error" role="alert">
              {error}
            </p>
          ) : null}
          <button disabled={busy || !name.trim() || !code.trim()} type="submit">
            Jatka
          </button>
        </form>
      )}
      <a className="back-link" href="/login">
        Palaa kirjautumiseen
      </a>
    </section>
  );
}

export function Security() {
  const navigate = useNavigate();
  const client = useQueryClient();
  const keys = useQuery({
    queryKey: ['security'],
    queryFn: async ({ signal }) => unwrap(await api.getSecurity({ signal })),
    staleTime: 0,
    retry: false,
  });
  const [name, setName] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [challenge, setChallenge] = useState<Challenge>();
  const [removing, setRemoving] = useState<string>();
  const [message, setMessage] = useState('');

  function signedOut() {
    client.clear();
    window.location.replace('/login');
  }

  async function manage(body: Manage) {
    if (busy) return;
    setBusy(true);
    setMessage('');
    setError('');
    try {
      const verify = unwrap(await api.managePasskey(body));
      if (verify.step !== 'authenticate' || verify.number !== null) throw new Error('Invalid authorization');
      const result = await assertPasskey(verify);
      if (body.action === 'remove' && result.outcome === 'revoked') signedOut();
      else if (body.action === 'add' && result.outcome === 'create') setChallenge(result.challenge);
      else throw new Error('Unconfirmed operation');
    } catch (reason) {
      setError(passkeyMessage(reason));
    } finally {
      setBusy(false);
    }
  }

  async function all() {
    if (busy) return;
    setBusy(true);
    await performLogout({
      logout: async () => api.logoutEverywhere(),
      queryClient: client,
      navigate: async (target) => navigate(target),
      everywhere: true,
    });
  }

  function added() {
    setName('');
    setChallenge(undefined);
    setMessage('Pääsyavain lisätty.');
    void keys.refetch();
  }

  return (
    <section className="page security">
      <h1>Turvallisuus</h1>
      <div className="security-panel">
        <h2>Pääsyavaimet</h2>
        {keys.isPending ? (
          <p role="status">Haetaan avaimia…</p>
        ) : keys.isError ? (
          <p role="alert">Avaimia ei voitu hakea.</p>
        ) : !keys.data.enabled ? (
          <p>Pääsyavaimia ei ole vielä otettu käyttöön.</p>
        ) : keys.data.keys.length === 0 ? (
          <p>
            <a href="/palautus">Ota ensimmäinen pääsyavain käyttöön</a>
          </p>
        ) : (
          <>
            <ul>
              {keys.data.keys.map((key) => (
                <li key={key.id}>
                  <strong>{key.name}</strong>
                  {keys.data.keys.length > 1 &&
                    !challenge &&
                    (removing === key.id ? (
                      <div>
                        <p>Poisto kirjaa kaikki laitteet ulos.</p>
                        <button
                          disabled={busy}
                          onClick={() => {
                            void manage({ action: 'remove', id: key.id });
                          }}
                        >
                          Vahvista poisto
                        </button>
                        <button
                          className="text-button"
                          disabled={busy}
                          onClick={() => {
                            setRemoving(undefined);
                          }}
                        >
                          Peruuta
                        </button>
                      </div>
                    ) : (
                      <button
                        disabled={busy}
                        className="text-button"
                        aria-label={'Poista ' + key.name}
                        onClick={() => {
                          setRemoving(key.id);
                        }}
                      >
                        Poista
                      </button>
                    ))}
                </li>
              ))}
            </ul>
            {keys.data.keys.length === 1 ? <p>Voit poistaa avaimen, kun olet lisännyt toisen.</p> : null}
            {challenge ? (
              <Enrollment
                recovery={false}
                challenge={challenge}
                cancel={() => {
                  setChallenge(undefined);
                }}
                added={added}
              />
            ) : (
              <form
                className="login-form"
                onSubmit={(event) => {
                  event.preventDefault();
                  void manage({ action: 'add', name: name.trim() });
                }}
              >
                <KeyName value={name} change={setName} />
                <button type="submit" disabled={busy || !name.trim()}>
                  Lisää pääsyavain
                </button>
              </form>
            )}
          </>
        )}
        {message ? <p role="status">{message}</p> : null}
      </div>
      <div className="security-panel">
        <h2>Istunnot</h2>
        <p>Kirjautuminen säilyy enintään 90 päivää. Jos et käytä palvelua 30 päivään, kirjaudu uudelleen.</p>
        <div className="session-actions">
          <LogoutButton />
          <button
            className="subtle-action"
            disabled={busy}
            onClick={() => {
              void all();
            }}
          >
            Kirjaudu ulos kaikilta laitteilta
          </button>
        </div>
      </div>
      {error ? (
        <p className="notice notice-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  );
}
